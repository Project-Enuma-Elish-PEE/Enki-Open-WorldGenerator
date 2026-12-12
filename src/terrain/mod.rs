//! Geração do mundo: continente -> províncias de relevo (com domain warp) ->
//! dunas -> erosão hidráulica por partículas + talude -> lagos (priority flood)
//! -> rios por acúmulo de fluxo -> clima (com gradiente de altitude) -> biomas.
//!
//! `generate` orquestra os módulos; os laços pesados ficam em `erosion`,
//! `hydrology`, `relief` e nos backends (CPU/SIMD/GPU) de `backends`.
//!
//! O resultado é determinístico: a mesma seed gera o mesmo mundo, com qualquer
//! nº de threads e em qualquer backend.

mod biomes;
mod climate;
pub mod tuning;
mod erosion;
mod hydrology;
pub mod noise;
mod relief;
pub mod scatter;
mod shape;
mod tectonics;
mod util;
pub mod backends;

use biomes::biome_color;
use climate::{climate_fields, orographic_humidity};
use tuning::{tun, f2};
use erosion::{erode, nonlinear_diffuse, stream_power, thermal_erode};
use hydrology::{carve_rivers, connect_water, dinf_accumulation, find_lakes, priority_flood};
use noise::{clamp01, smoothstep, Fbm, Noise};
use relief::{oct, Provinces};
pub use shape::Shape;
use tectonics::{build_tectonics, fault_effect, make_faults};
use util::{par_rows, progress};

/// Parâmetros de geração do mundo.
#[derive(Clone, Copy)]
pub struct Params {
    /// Seed do mundo.
    pub seed: u32,
    /// Lado da grade em células.
    pub n: usize,
    /// tamanho lateral do mundo em metros
    pub world: f32,
    /// nível do mar (metros)
    pub sea: f32,
    /// Gotas de erosão hidráulica (0 = automático).
    pub droplets: u32,
    /// multiplicador de densidade de rios (1 = padrão; >1 = mais rios)
    pub river: f32,
    /// desvio de temperatura em °C (positivo = mundo mais quente)
    pub temp: f32,
    /// forma do mundo (disco, quadrado, retângulo, elipse, polígono)
    pub shape: Shape,
    /// proporção largura/altura (retângulo, elipse, polígono)
    pub aspect: f32,
    /// lados do polígono (3..12)
    pub sides: u32,
    /// arredondamento do polígono (0 = cantos vivos, 1 = círculo)
    pub round: f32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            seed: 7,
            n: 1500,
            world: 28_960.0,
            sea: 0.0,
            droplets: 280_000,
            river: 1.0,
            temp: 0.0,
            shape: Shape::Disk,
            aspect: 1.0,
            sides: 6,
            round: 0.0,
        }
    }
}

/// Mundo gerado: grade `n×n` de campos por célula.
#[allow(dead_code)] // campos extras ficam disponíveis para render/IA
pub struct World {
    /// Lado da grade em células.
    pub n: usize,
    /// Tamanho lateral do mundo em metros.
    pub world: f32,
    /// Nível do mar em metros.
    pub sea: f32,
    /// Altura do terreno por célula (m).
    pub height: Vec<f32>,
    /// nível da superfície de água por célula (mar, rio ou lago)
    pub water: Vec<f32>,
    /// 0..1, intensidade de rio (usado em cor e escavação)
    pub river: Vec<f32>,
    /// temperatura 0..1, já descontada a altitude
    pub temp: Vec<f32>,
    /// umidade 0..1
    pub humid: Vec<f32>,
    /// cor RGB por célula (para os mapas)
    pub color: Vec<[u8; 3]>,
    /// 1 = dentro da forma do mundo, 0 = fora (recortado: sem terreno)
    pub mask: Vec<u8>,
}

impl World {
    /// Índice linear da célula `(i, j)`.
    #[inline]
    pub fn idx(&self, i: usize, j: usize) -> usize {
        j * self.n + i
    }

    /// Tamanho da célula em metros.
    #[inline]
    pub fn cell_size(&self) -> f32 {
        self.world / (self.n as f32 - 1.0)
    }

    /// coordenada de mundo (metros) do vértice i,j
    #[inline]
    pub fn pos(&self, i: usize, j: usize) -> (f32, f32) {
        (i as f32 * self.cell_size(), j as f32 * self.cell_size())
    }

    /// Altura do terreno na célula `(i, j)`.
    #[inline]
    pub fn height_at(&self, i: usize, j: usize) -> f32 {
        self.height[self.idx(i, j)]
    }

    /// altura do chão em coordenada de mundo (metros), interpolação bilinear
    pub fn ground_at(&self, x: f32, z: f32) -> f32 {
        let cs = self.cell_size();
        let max = (self.n - 1) as f32;
        let fx = (x / cs).clamp(0.0, max);
        let fz = (z / cs).clamp(0.0, max);
        let (i0, j0) = (fx.floor() as usize, fz.floor() as usize);
        let (i1, j1) = ((i0 + 1).min(self.n - 1), (j0 + 1).min(self.n - 1));
        let (u, v) = (fx - i0 as f32, fz - j0 as f32);
        let a = self.height_at(i0, j0) * (1.0 - u) + self.height_at(i1, j0) * u;
        let b = self.height_at(i0, j1) * (1.0 - u) + self.height_at(i1, j1) * u;
        a * (1.0 - v) + b * v
    }

    /// nível da superfície d'água na célula mais próxima (== chão quando seco)
    pub fn water_at(&self, x: f32, z: f32) -> f32 {
        let cs = self.cell_size();
        let max = self.n - 1;
        let i = ((x / cs).round().max(0.0) as usize).min(max);
        let j = ((z / cs).round().max(0.0) as usize).min(max);
        self.water[self.idx(i, j)]
    }

    #[inline]
    fn grad(&self, i: usize, j: usize) -> (f32, f32) {
        let n = self.n;
        let i0 = i.saturating_sub(1);
        let i1 = (i + 1).min(n - 1);
        let j0 = j.saturating_sub(1);
        let j1 = (j + 1).min(n - 1);
        let cs = self.cell_size();
        let dx = (self.height_at(i1, j) - self.height_at(i0, j)) / ((i1 - i0) as f32 * cs);
        let dz = (self.height_at(i, j1) - self.height_at(i, j0)) / ((j1 - j0) as f32 * cs);
        (dx, dz)
    }

    /// inclinação local (0 = plano), em metros por metro
    pub fn slope(&self, i: usize, j: usize) -> f32 {
        let (dx, dz) = self.grad(i, j);
        (dx * dx + dz * dz).sqrt()
    }

    /// Normal da superfície na célula `(i, j)`.
    pub fn normal(&self, i: usize, j: usize) -> [f32; 3] {
        let (dx, dz) = self.grad(i, j);
        let inv = 1.0 / (dx * dx + 1.0 + dz * dz).sqrt();
        [-dx * inv, inv, -dz * inv]
    }
}

/// Gera um mundo completo a partir dos parâmetros (determinístico por seed).
#[allow(unused_assignments)]
pub fn generate(p: &Params) -> World {
    let n = p.n;
    let nn = n * n;
    let world = p.world;
    let sea = p.sea;
    let noise = Noise::new(p.seed);
    let backend = backends::select();
    backends::announce();
    let prov = Provinces::new(p);
    let inv = 1.0 / (n as f32 - 1.0);
    let cell = world * inv;
    let res = cell * tun().detail_cells; // menor comprimento de onda de relevo (m)
    let erode_on = std::env::var_os("NO_ERODE").is_none();
    let dbg_time = std::env::var_os("DBG_TIME").is_some();
    let mut t_mark = std::time::Instant::now();
    macro_rules! mark {
        ($name:expr) => {
            if dbg_time {
                let now = std::time::Instant::now();
                eprintln!("[time] {:<14} {:>7.0} ms", $name, now.duration_since(t_mark).as_secs_f64() * 1000.0);
                t_mark = now;
            }
        };
    }
    let tect = build_tectonics(p, &prov, &noise);
    let faults = make_faults(p.seed, world);

    // ---- 1. relevo base + clima base (paralelo) ----
    // cada célula: [altura, temperatura ao nível do mar, umidade]
    mark!("setup");
    progress(0.08, "clima base");
    let (clim_t, clim_h, clim_dn) = climate_fields(p, world, n, backend);
    let mut base = vec![[0.0f32; 4]; nn];
    par_rows(&mut base, n, |j, row| {
        let fy = j as f32 * inv;
        let y = fy * world;
        let lat = (1.0 - (fy - 0.5).abs() * 1.25).clamp(0.0, 1.0);
        for (i, out) in row.iter_mut().enumerate() {
            let k = j * n + i;
            let fx = i as f32 * inv;
            let x = fx * world;

            // clima base de baixa frequência (GPU verificada, senão CPU paralelo)
            let t = clim_t[k];
            let tp = clamp01(t * 0.62 + lat * 0.42 + p.temp / tun().t_span_c);
            let hm = clim_h[k];
            let desert = clamp01(smoothstep(0.56, 0.70, tp) * (1.0 - smoothstep(0.28, 0.42, hm)));

            // máscara de continente: disco quase perfeito, costa levemente irregular
            let dn = clim_dn[k];
            let land = smoothstep(tun().coast_out, tun().coast_in, dn);
            // anel costeiro de terra firme
            let rim_floor = tun().rim_min * smoothstep(0.78, 0.92, dn);

            // fora do disco: planície baixa e seca (nada de oceano)
            // fora do disco não há geração de relevo: terra chapada
            let mut h = if land < 1.0 { tun().outside_h * (1.0 - land) } else { 0.0 };
            if land > 0.0 {
                // 1. falhas: step + domain warp severo perto do traço
                let (fstep, fwx, fwz) = fault_effect(&faults, &noise, x, y, cell);
                // flexura litostérica + soerguimento (campo macro)
                let macro_h = tect.sample(x, y, world).max(-70.0);
                // domain warp: quebra o aspecto de "células" da grade de províncias
                let wx = (x + 1100.0 * noise.fbm(x / 7000.0 + 31.0, y / 7000.0 + 17.0, f2()) + fwx)
                    .clamp(0.0, world - 0.01);
                let wz = (y + 1100.0 * noise.fbm(x / 7000.0 + 53.0, y / 7000.0 + 71.0, f2()) + fwz)
                    .clamp(0.0, world - 0.01);
                h += (prov.height(wx, wz, &noise, res).max(rim_floor) + fstep + macro_h) * land;

                // dunas onde é deserto baixo: cristas alongadas (~220 m entre cristas).
                // Antes a rede em z tinha ~4 m, abaixo da célula: virava ruído de 1 célula
                // com 18 m de amplitude (a maior fonte de granulação nos desertos).
                let dm = desert * land;
                if dm > 0.01 && h < 220.0 {
                    let ux = x / 220.0 + y / 900.0;
                    let uy = y / 600.0;
                    let dune = noise.unit(ux, uy, Fbm { octaves: oct(220.0, 2.0, 3, res), lacunarity: 2.0, gain: tun().h_gain_detail });
                    h += dune * 16.0 * dm;
                }
            }
            *out = [h, tp, hm, land];
        }
    });
    let mut height: Vec<f32> = base.iter().map(|b| b[0]).collect();
    let temp0: Vec<f32> = base.iter().map(|b| b[1]).collect();
    let mut humid: Vec<f32> = base.iter().map(|b| b[2]).collect();
    let landm: Vec<f32> = base.iter().map(|b| b[3]).collect(); // 1 = disco, 0 = fora
    drop(base);

    // ---- 2/3. drenagem inicial: precisamos de A para o Stream Power Law ----
    mark!("base+clima");
    progress(0.22, "relevo base");
    let flood0 = priority_flood(&height, n, sea);
    let acc0 = dinf_accumulation(
        &height, &flood0.filled, &flood0.parent, &flood0.order, n, cell, tun().dinf_p,
    );

    mark!("flood0+acc0");
    progress(0.28, "drenagem");
    // ---- 2. o cinzel: Stream Power Law -> difusão não-linear -> partículas ----
    if erode_on {
        stream_power(&mut height, &acc0, n, cell);
        mark!("  stream_power");
        progress(0.32, "stream power");
        nonlinear_diffuse(&mut height, n, cell, backend);
        mark!("  diffuse");
        progress(0.36, "difusão");
        erode(&mut height, n, p.droplets, p.seed, sea, cell);
        mark!("  droplets");
        progress(0.72, "gotas");
        thermal_erode(&mut height, n, 30, cell * 0.38, 0.45);
        mark!("  thermal");
        progress(0.76, "talude");
    }
    mark!("erosao");
    // as bordas não são geradas: o exterior do disco fica plano, sem erosão
    for k in 0..nn {
        if landm[k] < 0.01 {
            height[k] = tun().outside_h;
        }
    }
    drop(acc0);
    drop(flood0);

    // ---- 3. drenagem final, já sobre o relevo erodido ----
    mark!("bordas");
    let flood = priority_flood(&height, n, sea);
    let filled = &flood.filled;

    // ---- 4. lagos: bacias fechadas, medidas ANTES de escavar os rios ----
    // (assim um canal de rio nunca é confundido com um lago)
    let lake = find_lakes(&mut height, filled, n, cell, sea, &noise);

    mark!("flood+lacos");
    progress(0.82, "lagos");
    // ---- 5. rios por acúmulo de fluxo (D-Infinity + Manning + Hack) ----
    let acc = dinf_accumulation(
        &height, &flood.filled, &flood.parent, &flood.order, n, cell, tun().dinf_p,
    );
    let mut river = carve_rivers(&mut height, &flood, &lake, &landm, &acc, n, cell, sea, p.river, &noise, backend);
    // ---- 5b. lagos e rios próximos viram uma rede de água contínua ----
    connect_water(&mut height, &lake, &mut river, n, cell, world, sea);
    drop(acc);
    drop(flood); // 12 B/célula que não servem mais

    mark!("rios+ligacao");
    progress(0.92, "rios");
    // ---- 6. água final ----
    let mut water = vec![sea; nn];
    for k in 0..nn {
        let r = river[k];
        // a lâmina d'água do rio fica um pouco acima do leito escavado
        let rip = if r > 0.02 { height[k] + 0.8 + 2.5 * r } else { sea };
        water[k] = lake[k].max(rip);
    }
    drop(lake);

    mark!("agua");
    progress(0.95, "água");
    // ---- 7. clima: gradiente adiabático + insolação (aspecto) ----
    let lapse = tun().lapse_c_m / tun().t_span_c;
    let sun = {
        let v = [-0.55f32, 0.68, 0.48];
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    };
    // gradiente amostrado num raio de 4 células (~ regional): o aspecto vira
    // mancha grande em vez de listras de 1 célula, o que também estabiliza
    // os biomas encosta acima/abaixo
    const ASPECT_R: usize = 4;
    let mut temp = vec![0.0f32; nn];
    backend.insolation(&height, &temp0, &mut temp, n, cell, sea, sun, lapse, ASPECT_R);

    // ---- 4. sombra de chuva: advecção de vapor + precipitação orográfica ----
    // reaproveita temp0 como buffer de vapor q (já não é necessário)
    let mut q = temp0;
    for k in 0..nn {
        q[k] = clamp01(humid[k] * 0.55 + (1.0 - landm[k]) * 0.45);
    }
    orographic_humidity(&height, &mut humid, &mut q, n, cell);
    drop(q);

    mark!("clima+umidade");
    progress(0.98, "clima");
    // ---- 8. biomas / cor final (paralelo) ----
    // fora da forma o mundo é recortado: sem terreno, sem cor
    let mask: Vec<u8> = landm.iter().map(|&l| (l > 0.5) as u8).collect();
    let w = World { n, world, sea, height, water, river, temp, humid, color: Vec::new(), mask };
    let mut color = vec![[0u8; 3]; nn];
    mark!("temp+umid");
    par_rows(&mut color, n, |j, row| {
        for (i, c) in row.iter_mut().enumerate() {
            let k = j * n + i;
            *c = if w.mask[k] == 0 {
                [0, 0, 0]
            } else {
                biome_color(&w, i, j, w.temp[k], w.humid[k], landm[k])
            };
        }
    });
    mark!("biomas");
    progress(1.0, "biomas");
    World { color, ..w }
}

/// Ponto inicial: célula seca, plana e dentro da forma, perto do centro.
pub fn find_spawn(w: &World) -> (f32, f32) {
    let c = w.world * 0.5;
    let cs = w.cell_size();
    let max_r = w.world * 0.45;
    let mut r = 0.0f32;
    while r <= max_r {
        let steps = if r == 0.0 { 1 } else { ((r / (cs * 3.0)).ceil() as usize * 6).max(8) };
        for s in 0..steps {
            let a = s as f32 / steps as f32 * std::f32::consts::TAU;
            let (x, z) = (c + r * a.cos(), c + r * a.sin());
            let i = ((x / cs).round() as usize).min(w.n - 1);
            let j = ((z / cs).round() as usize).min(w.n - 1);
            let k = w.idx(i, j);
            let h = w.height[k];
            if w.mask[k] == 1 && h > w.sea + 3.0 && h < 250.0 && w.water[k] <= h + 0.05 && w.river[k] < 0.02 && w.slope(i, j) < 0.25 {
                return (x, z);
            }
        }
        r += cs * 6.0;
    }
    (c, c)
}
