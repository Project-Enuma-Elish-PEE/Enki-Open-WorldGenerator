//! Províncias de relevo: sítios sorteados, IDW e a forma de cada relevo.

use super::tuning::tun;
use super::Params;
use super::noise::{smoothstep, Fbm, Noise};
use super::util::Rng;

// ---------------------------------------------------------------- províncias
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Relief {
    Montanha,
    Planalto,
    Planicie,
    Morro,
    Bacia,
    Litoral,
}

struct Site {
    x: f32,
    z: f32,
    kind: Relief,
    ca: f32,
    sa: f32,
    phase: f32,
}

/// amplitude máxima do relevo de montanha (m): usada para decidir quando um
/// cume é alto o bastante para NÃO ser suavizado na fronteira
const MOUNT_MAX_H: f32 = 1900.0;

/// Probabilidades dos relevos (roleta): morros e planícies ocupam bem mais
/// área na natureza do que montanhas e bacias.
const RELIEF_W: [(Relief, f32); 6] = [
    (Relief::Montanha, 0.13),
    (Relief::Planalto, 0.12),
    (Relief::Planicie, 0.28),
    (Relief::Morro, 0.27),
    (Relief::Bacia, 0.08),
    (Relief::Litoral, 0.12),
];

fn draw_relief(rng: &mut Rng) -> Relief {
    let total: f32 = RELIEF_W.iter().map(|&(_, w)| w).sum();
    let mut r = rng.f32() * total;
    for &(kind, w) in RELIEF_W.iter() {
        r -= w;
        if r <= 0.0 {
            return kind;
        }
    }
    Relief::Morro
}

/// Distribuição de relevos: sítios em grade com jitter, tipo sorteado por
/// amostragem ponderada (roleta) com as probabilidades acima.
pub(crate) struct Provinces {
    sites: Vec<Site>,
    spacing: f32,
    cols: usize,
}

impl Provinces {
    pub(crate) fn new(p: &Params) -> Self {
        let cols = 14usize;
        let spacing = p.world / cols as f32;
        let mut rng = Rng::new(p.seed ^ 0x51ed_270b);

        let total = cols * cols;
        let bag: Vec<Relief> = (0..total).map(|_| draw_relief(&mut rng)).collect();

        let mut sites = Vec::with_capacity(total);
        for gz in 0..cols {
            for gx in 0..cols {
                // ordem das chamadas ao rng preservada (mesmas províncias de antes)
                let x = (gx as f32 + 0.15 + 0.70 * rng.f32()) * spacing;
                let z = (gz as f32 + 0.15 + 0.70 * rng.f32()) * spacing;
                let angle = rng.f32() * std::f32::consts::TAU;
                let phase = rng.f32();
                sites.push(Site {
                    x,
                    z,
                    kind: bag[gz * cols + gx],
                    ca: angle.cos(),
                    sa: angle.sin(),
                    phase,
                });
            }
        }
        Self { sites, spacing, cols }
    }

    /// altura do relevo (sem máscara de oceano) misturando os 3 sítios mais
    /// próximos com pesos suaves. Sem alocação no caminho quente.
    pub(crate) fn height(&self, x: f32, z: f32, noise: &Noise, res: f32) -> f32 {
        let sp = self.spacing;
        let cols = self.cols as i32;
        let gx = (x / sp).floor() as i32;
        let gz = (z / sp).floor() as i32;

        let mut best = [(0.0f32, usize::MAX); 3];
        for dz in -1..=1 {
            for dx in -1..=1 {
                let (sx, sz) = (gx + dx, gz + dz);
                if sx < 0 || sz < 0 || sx >= cols || sz >= cols {
                    continue;
                }
                let idx = sz as usize * self.cols + sx as usize;
                let s = &self.sites[idx];
                let (ddx, ddz) = (s.x - x, s.z - z);
                let t = (ddx * ddx + ddz * ddz).sqrt() + 0.16 * sp;
                // IDW com expoente maior: a influência cai mais rápido com a
                // distância, então a montanha não engole morros vizinhos
                let w = t.powi(-5);
                if w > best[2].0 {
                    best[2] = (w, idx);
                    if best[2].0 > best[1].0 {
                        best.swap(1, 2);
                    }
                    if best[1].0 > best[0].0 {
                        best.swap(0, 1);
                    }
                }
            }
        }

        let max_w = best[0].0.max(f32::MIN_POSITIVE);
        let (mut sum, mut h) = (0.0f32, 0.0f32);
        let mut ws = [0.0f32; 3];
        let mut hs = [0.0f32; 3];
        let mut mtn = [false; 3];
        let mut cnt = 0usize;
        for &(w, i) in best.iter() {
            if i == usize::MAX {
                break;
            }
            let w = w / max_w;
            if w < 0.06 {
                break;
            }
            let s = &self.sites[i];
            let hh = relief_height(s.kind, s, x, z, noise, res);
            ws[cnt] = w;
            hs[cnt] = hh;
            mtn[cnt] = matches!(s.kind, Relief::Montanha);
            cnt += 1;
            h += w * hh;
            sum += w;
        }
        let h = h / sum.max(1e-9);

        // Vazamento entre níveis: perto da fronteira de duas províncias a
        // altura é puxada para uma média mais suave (IDW de expoente baixo),
        // então os patamares se conectam numa rampa em vez de degrau. O miolo
        // de cada província (onde o sítio dominante manda) fica intacto, e as
        // montanhas acima de metade da amplitude máxima conservam o cume.
        if cnt < 2 {
            return h;
        }
        let (mut soft, mut ssum) = (0.0f32, 0.0f32);
        for k in 0..cnt {
            let w = ws[k].powf(0.4); // equivale a t^-2 em vez de t^-5
            soft += w * hs[k];
            ssum += w;
        }
        let border = (1.0 - ws[0] / sum.max(1e-9)) * 1.6;
        let alpine = if mtn[0] { smoothstep(0.45, 0.55, hs[0] / MOUNT_MAX_H) } else { 0.0 };
        let t = (border * (1.0 - alpine)).clamp(0.0, 0.85);
        h * (1.0 - t) + (soft / ssum.max(1e-9)) * t
    }
}

/// Número de oitavas de um fBm cuja 1ª oitava tem espaçamento de rede `scale` (m):
/// descarta as oitavas com comprimento de onda menor que `res` (m).
#[inline]
pub(crate) fn oct(scale: f32, lac: f32, max: u32, res: f32) -> u32 {
    if scale <= res {
        return 1;
    }
    (((scale / res).ln() / lac.ln()).floor() as u32 + 1).clamp(1, max)
}

#[inline]
fn fb(scale: f32, max: u32, res: f32) -> Fbm {
    Fbm { octaves: oct(scale, 2.0, max, res), lacunarity: 2.0, gain: tun().h_gain_base }
}

/// achata base e topo (curva em S): substitui a potência "agulha" por um
/// platô suave no cume, sem corte duro.
fn peak_sigmoid(v: f32, k: f32) -> f32 {
    let s = 1.0 / (1.0 + (-k * (v - 0.5)).exp());
    let s0 = 1.0 / (1.0 + (k * 0.5).exp());
    let s1 = 1.0 / (1.0 + (-k * 0.5).exp());
    ((s - s0) / (s1 - s0)).clamp(0.0, 1.0)
}

fn relief_height(kind: Relief, s: &Site, x: f32, z: f32, noise: &Noise, res: f32) -> f32 {
    let dx = x - s.x;
    let dz = z - s.z;
    // coordenada local: cada província tem uma orientação própria
    let rx = dx * s.ca - dz * s.sa;
    let rz = dx * s.sa + dz * s.ca;
    let ph = s.phase * 37.0;

    match kind {
        Relief::Montanha => {
            // Assimetria de flanco: um ruído de baixa frequência (coerente por
            // maciço) escolhe o lado que vira rampa e o lado que vira penhasco.
            // A coordenada local do lado da rampa é esticada (a mesma feição
            // passa a ocupar mais metros) e a do penhasco é comprimida.
            let lean = noise.unit(
                rx / 11_000.0 + ph + 41.0,
                rz / 11_000.0 + 13.0,
                fb(11_000.0, 2, res),
            );
            let side = smoothstep(-1400.0, 1400.0, rx);
            let c_neg = 1.45 - 0.35 * lean; // lado negativo: comprimido (penhasco)
            let c_pos = 0.55 + 0.35 * lean; // lado positivo: esticado (rampa)
            let scale = c_neg + (c_pos - c_neg) * side;
            let rx2 = rx * scale;

            let (wx, wz) = noise.warp(rx2 / 1500.0 + ph, rz / 3400.0, 1.0, 0.65);
            // rede da 1ª oitava: 1500 / 2.3 = ~652 m; com cell=19 m isso dá 4 oitavas (antes 6, até 18 m)
            let r = noise.ridged(wx * 2.3, wz * 2.3, Fbm { octaves: oct(652.0, 2.05, 6, res), lacunarity: 2.05, gain: tun().h_gain_mtn });
            // máscara anisotrópica: estreita transversalmente, longa na direção
            // da cordilheira -> espinha contínua em vez de bolhas
            let belt = noise.unit(rx2 / 2400.0 + ph + 11.0, rz / 5600.0 + 7.0, fb(5600.0, 2, res));
            let range = smoothstep(0.48, 0.72, belt);
            // k do perfil: alto = paredão, baixo = topo mais domado
            let k = 4.0 + 7.0 * (1.0 - lean);
            180.0 + 1900.0 * peak_sigmoid(r, k) * range
                + 85.0 * noise.fbm(x / 2100.0 + ph, z / 2100.0, fb(2100.0, 3, res))
        }
        Relief::Planalto => {
            // topo alto e relativamente plano, com bordas suaves
            let dome = 1.0 - smoothstep(0.45, 1.15, (dx * dx + dz * dz).sqrt() / 2900.0);
            let top = 820.0 + 90.0 * noise.fbm(x / 5200.0 + ph, z / 5200.0, fb(5200.0, 3, res));
            let detail = 34.0 * noise.fbm(x / 1500.0 + ph, z / 1500.0, fb(1500.0, 3, res));
            200.0 + dome * (top + detail) + 22.0 * noise.fbm(x / 700.0, z / 700.0, fb(700.0, 2, res))
        }
        Relief::Planicie => {
            32.0 + 58.0 * noise.fbm(x / 1900.0 + ph, z / 1900.0, fb(1900.0, 3, res))
                + 11.0 * noise.fbm(x / 430.0, z / 430.0, fb(430.0, 2, res))
        }
        Relief::Morro => {
            // colinas arredondadas: Hurst menor que o das montanhas, mas com
            // as oitavas altas cortadas (poucas oitavas) para superfície lisa
            let hills = noise.fbm(
                x / 1200.0 + ph,
                z / 1200.0,
                Fbm { octaves: oct(1200.0, 2.0, 3, res), lacunarity: 2.0, gain: tun().h_gain_hill },
            );
            let broad = noise.fbm(x / 3200.0 + ph * 2.0, z / 3200.0, fb(3200.0, 2, res));
            90.0 + 210.0 * hills + 70.0 * broad
        }
        Relief::Bacia => {
            // depressão endorreica: tende a virar lago/lagoa após o flood
            -30.0 + 52.0 * noise.fbm(x / 2600.0 + ph, z / 2600.0, fb(2600.0, 3, res))
                + 8.0 * noise.fbm(x / 600.0, z / 600.0, fb(600.0, 2, res))
        }
        Relief::Litoral => {
            7.0 + 25.0 * noise.fbm(x / 1400.0 + ph, z / 1400.0, fb(1400.0, 3, res))
                + 5.0 * noise.fbm(x / 380.0, z / 380.0, fb(380.0, 2, res))
        }
    }
}
