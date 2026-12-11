//! Distribuição determinística de vegetação e animais pelo mundo.
//!
//! Nada aqui pergunta "qual é o bioma?": cada espécie só declara o que precisa
//! (faixas de temperatura, umidade, altitude, inclinação máxima e densidade
//! base) e a "aptidão" de uma célula para ela é o produto dessas tolerâncias.
//! O bioma é consequência.
//!
//! Em cima disso:
//! - um fBm de baixa frequência vira máscara de densidade (floresta fechada nas
//!   manchas altas, clareiras nas baixas), em vez de sorteio uniforme;
//! - Poisson disk: dois props do mesmo tipo nunca nascem mais perto que a
//!   distância mínima, então nada fica grudado;
//! - nada nasce no mar, em rio/lago ou em célula d'água.
//!
//! Tudo é função da seed e do mundo: mesma seed, mesmo resultado. Nada é
//! armazenado no `.bin`; o servidor recalcula por área quando precisa.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::noise::{Fbm, Noise};
use super::tuning::tun;
use super::util::hash01;
use super::{Params, World};

/// Um objeto posicionado no mundo (árvore, pedra, animal...).
#[derive(Clone, Copy, Debug)]
pub struct Prop {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// índice em `SPECIES`
    pub species: u16,
    pub scale: f32,
    /// rotação em torno de Y, em radianos
    pub rot: f32,
}

/// Tipo do prop: muda a densidade, o espaçamento mínimo e a cor do marcador.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Tree,
    Bush,
    Rock,
    Grass,
    Animal,
}

/// Uma espécie e o que ela precisa para crescer.
pub struct Species {
    pub name: &'static str,
    pub kind: Kind,
    /// faixa ideal de temperatura local (0..1)
    pub t: (f32, f32),
    /// faixa ideal de umidade (0..1)
    pub h: (f32, f32),
    /// faixa de altitude acima do mar (m)
    pub alt: (f32, f32),
    /// inclinação máxima (m/m)
    pub slope: f32,
    /// só nas margens de rio/lago
    pub wet: bool,
    /// densidade base relativa dentro do tipo
    pub weight: f32,
    /// altura média real da espécie (m): o modelo é escalado por ela
    pub real_h: f32,
}

#[allow(clippy::too_many_arguments)]
const fn sp(
    name: &'static str,
    kind: Kind,
    t: (f32, f32),
    h: (f32, f32),
    alt: (f32, f32),
    slope: f32,
    wet: bool,
    weight: f32,
    real_h: f32,
) -> Species {
    Species { name, kind, t, h, alt, slope, wet, weight, real_h }
}

/// Catálogo de espécies: nomes iguais aos modelos de `assets/nature/` e
/// `real_h` = altura média da espécie de verdade (m).
pub static SPECIES: &[Species] = &[
    // ---- árvores
    sp("PineTree_Snow", Kind::Tree, (0.00, 0.30), (0.35, 0.90), (800.0, 3200.0), 1.4, false, 1.2, 22.0),
    sp("BirchTree_Snow", Kind::Tree, (0.00, 0.28), (0.30, 0.85), (600.0, 2600.0), 1.2, false, 0.8, 14.0),
    sp("BirchTree", Kind::Tree, (0.28, 0.58), (0.35, 0.80), (0.0, 1800.0), 1.2, false, 1.0, 18.0),
    sp("BirchTree_Autumn", Kind::Tree, (0.30, 0.55), (0.25, 0.60), (0.0, 1500.0), 1.2, false, 0.4, 16.0),
    sp("CommonTree", Kind::Tree, (0.36, 0.66), (0.38, 0.80), (0.0, 1700.0), 1.1, false, 1.1, 15.0),
    sp("PalmTree", Kind::Tree, (0.70, 1.00), (0.55, 1.00), (0.0, 700.0), 0.9, false, 1.2, 12.0),
    sp("Willow", Kind::Tree, (0.30, 0.85), (0.50, 1.00), (0.0, 1300.0), 0.7, true, 1.0, 12.0),
    // ---- arbustos e vegetação rasteira
    sp("Bush", Kind::Bush, (0.25, 0.95), (0.30, 0.95), (0.0, 2600.0), 1.6, false, 0.6, 1.5),
    sp("Bush_Snow", Kind::Bush, (0.00, 0.28), (0.25, 0.85), (600.0, 2800.0), 1.4, false, 0.5, 1.2),
    sp("BushBerries", Kind::Bush, (0.32, 0.75), (0.40, 0.90), (0.0, 1900.0), 1.2, false, 0.4, 1.2),
    sp("Plant", Kind::Bush, (0.70, 1.00), (0.60, 1.00), (0.0, 1100.0), 1.0, false, 0.6, 0.8),
    sp("Cactus", Kind::Bush, (0.62, 1.00), (0.00, 0.35), (0.0, 900.0), 0.9, false, 0.8, 2.5),
    sp("Lilypad", Kind::Grass, (0.45, 1.00), (0.60, 1.00), (0.0, 1000.0), 0.1, true, 0.4, 0.1),
    // ---- gramíneas e flores
    sp("Grass", Kind::Grass, (0.15, 0.95), (0.20, 0.85), (0.0, 3000.0), 1.8, false, 0.8, 0.4),
    sp("Flowers", Kind::Grass, (0.25, 0.85), (0.30, 0.85), (0.0, 2200.0), 1.5, false, 0.5, 0.4),
    sp("Wheat", Kind::Grass, (0.30, 0.70), (0.22, 0.55), (0.0, 900.0), 0.7, false, 0.3, 1.0),
    sp("Corn", Kind::Grass, (0.48, 0.82), (0.32, 0.70), (0.0, 900.0), 0.7, false, 0.2, 2.0),
    // ---- pedras e troncos
    sp("Rock", Kind::Rock, (0.00, 1.00), (0.00, 1.00), (0.0, 4200.0), 3.0, false, 0.5, 1.5),
    sp("Rock_Moss", Kind::Rock, (0.25, 0.92), (0.35, 1.00), (0.0, 3200.0), 2.6, false, 0.4, 1.0),
    sp("TreeStump", Kind::Rock, (0.30, 0.72), (0.35, 0.85), (0.0, 1800.0), 1.0, false, 0.15, 0.8),
    // ---- animais
    sp("Husky", Kind::Animal, (0.00, 0.26), (0.25, 0.85), (400.0, 2800.0), 1.4, false, 0.5, 0.6),
    sp("Wolf", Kind::Animal, (0.00, 0.36), (0.30, 0.92), (300.0, 2600.0), 1.6, false, 0.15, 0.8),
    sp("Fox", Kind::Animal, (0.16, 0.58), (0.15, 0.60), (0.0, 2200.0), 1.2, false, 0.4, 0.4),
    sp("Stag", Kind::Animal, (0.26, 0.64), (0.35, 0.92), (0.0, 2200.0), 1.4, false, 0.5, 1.5),
    sp("Deer", Kind::Animal, (0.26, 0.66), (0.30, 0.88), (0.0, 2200.0), 1.4, false, 0.6, 1.2),
    sp("ShibaInu", Kind::Animal, (0.34, 0.72), (0.28, 0.82), (0.0, 1800.0), 1.0, false, 0.3, 0.4),
    sp("Horse", Kind::Animal, (0.40, 0.82), (0.18, 0.62), (0.0, 1600.0), 0.8, false, 0.4, 1.6),
    sp("Bull", Kind::Animal, (0.40, 0.82), (0.22, 0.68), (0.0, 1600.0), 0.8, false, 0.3, 1.5),
    sp("Cow", Kind::Animal, (0.40, 0.82), (0.26, 0.72), (0.0, 1600.0), 0.8, false, 0.3, 1.4),
    sp("Donkey", Kind::Animal, (0.50, 0.92), (0.04, 0.38), (0.0, 1600.0), 1.0, false, 0.3, 1.3),
    sp("Alpaca", Kind::Animal, (0.10, 0.45), (0.18, 0.60), (1200.0, 3800.0), 2.0, false, 0.25, 1.2),
];

/// Nome do modelo de uma espécie.
pub fn species_name(id: u16) -> &'static str {
    SPECIES.get(id as usize).map_or("?", |s| s.name)
}

/// Tipo de uma espécie (cor do marcador no mapa, etc.).
pub fn species_kind(id: u16) -> Kind {
    SPECIES.get(id as usize).map_or(Kind::Grass, |s| s.kind)
}

/// Altura média real da espécie (m).
pub fn species_height(id: u16) -> f32 {
    SPECIES.get(id as usize).map_or(9.0, |s| s.real_h)
}

// ------------------------------------------------------------------ modelos
/// Raiz dos assets de natureza (sobrescreva com ENKI_ASSETS se quiser).
fn assets_root() -> PathBuf {
    PathBuf::from(std::env::var("ENKI_ASSETS").unwrap_or_else(|_| "assets/nature".into()))
}

/// Nome base de um arquivo: sem extensão e sem o sufixo numérico de variante
/// ("PineTree_Snow_2" -> "PineTree_Snow"; "Horse_White" fica "Horse_White").
fn base_name(stem: &str) -> &str {
    match stem.rsplit_once('_') {
        Some((b, d)) if !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()) => b,
        _ => stem,
    }
}

fn ext_rank(ext: &str) -> u8 {
    match ext {
        "gltf" | "glb" => 3,
        "fbx" => 2,
        "obj" => 1,
        _ => 0,
    }
}

fn walk(dir: &Path, out: &mut HashMap<String, Vec<(u8, PathBuf)>>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
            continue;
        }
        let ext = p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase());
        let Some(ext) = ext else { continue };
        let rank = ext_rank(&ext);
        if rank == 0 {
            continue;
        }
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        out.entry(base_name(stem).to_string()).or_default().push((rank, p));
    }
}

fn models() -> &'static HashMap<String, Vec<PathBuf>> {
    static M: OnceLock<HashMap<String, Vec<PathBuf>>> = OnceLock::new();
    M.get_or_init(|| {
        let mut raw: HashMap<String, Vec<(u8, PathBuf)>> = HashMap::new();
        walk(&assets_root(), &mut raw);
        raw.into_iter()
            .map(|(k, mut v)| {
                // melhor formato primeiro (glTF > FBX > OBJ)
                v.sort_by(|a, b| b.0.cmp(&a.0));
                (k, v.into_iter().map(|(_, p)| p).collect())
            })
            .collect()
    })
}

/// Caminho do modelo de uma espécie (glTF > FBX > OBJ), se os assets existirem.
pub fn model_for(name: &str) -> Option<PathBuf> {
    models().get(name).and_then(|v| v.first().cloned())
}

/// Modelo em OBJ (o formato que o render embutido lê), se existir.
pub fn model_obj(name: &str) -> Option<PathBuf> {
    models().get(name)?.iter().find(|p| {
        p.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("obj")).unwrap_or(false)
    }).cloned()
}

// ------------------------------------------------------------------ aptidão
/// Peso de uma faixa (lo..hi) com transição suave de largura `e` fora dela.
fn band(v: f32, lo: f32, hi: f32, e: f32) -> f32 {
    let a = ((v - (lo - e)) / e).clamp(0.0, 1.0);
    let b = (((hi + e) - v) / e).clamp(0.0, 1.0);
    (a * a * (3.0 - 2.0 * a)) * (b * b * (3.0 - 2.0 * b))
}

/// Curva de tolerância a inclinação: 1 no plano, 0 acima de `max`.
fn slope_mask(slope: f32, max: f32) -> f32 {
    if max <= 0.0 {
        return 0.0;
    }
    let t = (slope / max).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// Linha das árvores (m acima do mar): acima disso nenhuma árvore nasce.
const TIMBERLINE: f32 = 3400.0;

/// Aptidão (0..1) de uma célula para uma espécie. `dist_agua` em metros.
fn suitability(s: &Species, t: f32, h: f32, alt: f32, slope: f32, dist_agua: f32) -> f32 {
    if s.kind == Kind::Tree && alt > TIMBERLINE {
        return 0.0;
    }
    // inclinação: ideal até 55% do máximo, morre suavemente até o máximo
    let p_slope = 1.0 - smoothstep(s.slope * 0.55, s.slope, slope);
    // água: espécie de margem só perto; as outras têm um leve pico perto do rio
    let p_agua = if s.wet {
        1.0 - smoothstep(5.0, 20.0, dist_agua)
    } else {
        1.0 + 0.30 * (-(dist_agua * dist_agua) / (2.0 * 90.0 * 90.0)).exp()
    };
    band(t, s.t.0, s.t.1, 0.12)
        * band(h, s.h.0, s.h.1, 0.12)
        * band(alt, s.alt.0, s.alt.1, 350.0)
        * p_slope
        * p_agua
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Transformada de distância 1D exata (Felzenszwalb-Huttenlocher): envelope
/// inferior de parábolas, O(n). `f` entra com 0 nas fontes e INF no resto e
/// sai com a distância ao quadrado.
fn edt_1d(f: &mut [f32]) {
    const INF: f32 = 1.0e18;
    let n = f.len();
    if n == 0 {
        return;
    }
    let mut d = vec![0.0f32; n];
    let mut v = vec![0usize; n];
    let mut z = vec![0.0f32; n + 1];
    let mut k = 0usize;
    v[0] = 0;
    z[0] = -INF;
    z[1] = INF;
    for q in 1..n {
        let q2 = (q * q) as f32;
        let mut s = (f[q] + q2 - (f[v[k]] + (v[k] * v[k]) as f32)) / (2.0 * q as f32 - 2.0 * v[k] as f32);
        while s <= z[k] {
            k -= 1;
            s = (f[q] + q2 - (f[v[k]] + (v[k] * v[k]) as f32)) / (2.0 * q as f32 - 2.0 * v[k] as f32);
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = INF;
    }
    k = 0;
    for q in 0..n {
        while z[k + 1] < q as f32 {
            k += 1;
        }
        let dq = q as f32 - v[k] as f32;
        d[q] = dq * dq + f[v[k]];
    }
    f.copy_from_slice(&d);
}

/// Distância (m) até a água mais próxima (mar, rio ou lago): EDT exata 2D
/// (linhas e depois colunas), paralela por linhas/colunas.
fn water_distance(w: &World) -> Vec<f32> {
    let n = w.n;
    let nn = n * n;
    let mut d = vec![1.0e18f32; nn];
    for k in 0..nn {
        if w.height[k] <= w.sea + 0.5 || w.water[k] > w.height[k] + 0.05 || w.river[k] > 0.02 {
            d[k] = 0.0;
        }
    }
    // passada nas linhas
    std::thread::scope(|s| {
        for row in d.chunks_mut(n) {
            s.spawn(move || edt_1d(row));
        }
    });
    // passada nas colunas (coleta, transforma, devolve) em paralelo
    let d = std::sync::Mutex::new(d);
    std::thread::scope(|s| {
        for i in 0..n {
            let d = &d;
            s.spawn(move || {
                let mut col = vec![0.0f32; n];
                {
                    let g = d.lock().unwrap();
                    for (j, c) in col.iter_mut().enumerate() {
                        *c = g[j * n + i];
                    }
                }
                edt_1d(&mut col);
                let mut g = d.lock().unwrap();
                for (j, c) in col.iter().enumerate() {
                    g[j * n + i] = *c;
                }
            });
        }
    });
    let mut d = d.into_inner().unwrap();
    let cs = w.cell_size();
    for v in d.iter_mut() {
        *v = v.sqrt() * cs;
    }
    d
}

/// Distância mínima (m) entre dois props do mesmo tipo (Poisson disk).
fn min_dist(kind: Kind) -> f32 {
    match kind {
        Kind::Tree => 3.0,
        Kind::Bush => 1.5,
        Kind::Grass => 1.0,
        Kind::Rock => 3.0,
        // animais precisam de território; a vegetação já é espaçada pela
        // grade de amostragem + espiral de Fibonacci
        Kind::Animal => 25.0,
    }
}

/// Grade espacial do Poisson disk: aceita um prop só se não houver outro do
/// mesmo tipo perto demais. A ordem de chegada é determinística.
struct Spacing {
    cell: f32,
    gw: usize,
    grid: Vec<Vec<(f32, f32, Kind)>>,
}

impl Spacing {
    fn new(world: f32) -> Self {
        let cell = 24.0;
        let gw = (world / cell).ceil() as usize + 2;
        Self { cell, gw, grid: vec![Vec::new(); gw * gw] }
    }

    #[inline]
    fn slot(&self, x: f32, z: f32) -> usize {
        let gx = ((x / self.cell).floor() as i32).clamp(0, self.gw as i32 - 1) as usize;
        let gz = ((z / self.cell).floor() as i32).clamp(0, self.gw as i32 - 1) as usize;
        gz * self.gw + gx
    }

    /// `fit` (0..1) = aptidão × máscara de densidade: onde é alto o raio
    /// encolhe (floresta fechada), onde é baixo cresce (campo aberto).
    fn ok(&mut self, x: f32, z: f32, kind: Kind, fit: f32, radius: f32) -> bool {
        let d = min_dist(kind) * radius * (1.55 - 1.05 * fit.clamp(0.0, 1.0));
        let r = (d / self.cell).ceil() as i32;
        let gx = ((x / self.cell).floor() as i32).clamp(0, self.gw as i32 - 1);
        let gz = ((z / self.cell).floor() as i32).clamp(0, self.gw as i32 - 1);
        for dz in -r..=r {
            let zz = gz + dz;
            if zz < 0 || zz >= self.gw as i32 {
                continue;
            }
            for dx in -r..=r {
                let xx = gx + dx;
                if xx < 0 || xx >= self.gw as i32 {
                    continue;
                }
                for &(px, pz, k) in &self.grid[zz as usize * self.gw + xx as usize] {
                    if k == kind && (px - x) * (px - x) + (pz - z) * (pz - z) < d * d {
                        return false;
                    }
                }
            }
        }
        let i = self.slot(x, z);
        self.grid[i].push((x, z, kind));
        true
    }
}

/// Um estrato da floresta: o dossel fecha a copa e o sub-bosque usa a sombra.
#[derive(Clone, Copy)]
struct Layer {
    /// só árvores de dossel (altura real >= 10 m)
    canopy: bool,
    /// multiplicador da densidade de vegetação
    dens: f32,
    /// multiplicador do raio do Poisson (maior = mais espaçado)
    radius: f32,
}

/// Distribui props pelo mundo em camadas: primeiro o dossel, depois o
/// sub-bosque/chão (que enxergam a sombra do dossel) e por fim os animais.
pub fn scatter(w: &World, p: &Params) -> Vec<Prop> {
    let stride = tun().scatter_stride.max(1);
    let grove_scale = tun().scatter_grove.max(1.0);
    let noise = Noise::new(p.seed ^ 0x9a5c_31f7);
    let grove_f = Fbm { octaves: 3, lacunarity: 2.0, gain: 0.6 };
    let cs = w.cell_size() * stride as f32;
    let seed = p.seed.wrapping_mul(0x9e37_79b1);
    let wdist = water_distance(w);

    // sombra do dossel numa grade grossa (64 m por célula)
    let gsz = (w.world / 64.0).ceil() as usize + 2;
    let mut shade = vec![0.0f32; gsz * gsz];

    let mut out: Vec<Prop> = Vec::new();
    let mut spacing = Spacing::new(w.world);
    let layers = [
        Layer { canopy: true, dens: 1.0, radius: 1.35 },
        Layer { canopy: false, dens: 1.0, radius: 1.0 },
    ];
    for layer in layers {
        let bands = candidate_bands(
            w, &wdist, &noise, grove_f, grove_scale, stride, cs, seed, layer, &shade, gsz,
        );
        for (q, fit) in bands {
            // a vegetação já é espaçada pela grade + Fibonacci; animais têm
            // território próprio
            if species_kind(q.species) == Kind::Animal
                && !spacing.ok(q.x, q.z, Kind::Animal, fit, 1.0)
            {
                continue;
            }
            out.push(q);
        }
        // depois do dossel, guarda a sombra das copas para o sub-bosque
        if layer.canopy {
            for q in &out {
                if species_kind(q.species) != Kind::Tree {
                    continue;
                }
                let gi = ((q.x / 64.0) as usize).min(gsz - 1);
                let gj = ((q.z / 64.0) as usize).min(gsz - 1);
                shade[gj * gsz + gi] = (shade[gj * gsz + gi] + 0.12).min(1.0);
            }
        }
    }
    out
}

/// Sombra amostrada (vizinho mais próximo) da grade grossa.
fn shade_at(shade: &[f32], gsz: usize, x: f32, z: f32, world: f32) -> f32 {
    let _ = world;
    let gi = ((x / 64.0) as usize).min(gsz - 1);
    let gj = ((z / 64.0) as usize).min(gsz - 1);
    shade[gj * gsz + gi]
}

/// Gera os candidatos de uma camada em paralelo por faixas de linhas,
/// mantendo a ordem global (resultado determinístico).
#[allow(clippy::too_many_arguments)]
fn candidate_bands(
    w: &World,
    wdist: &[f32],
    noise: &Noise,
    grove_f: Fbm,
    grove_scale: f32,
    stride: usize,
    cs: f32,
    seed: u32,
    layer: Layer,
    shade: &[f32],
    gsz: usize,
) -> Vec<(Prop, f32)> {
    let threads = std::thread::available_parallelism().map_or(1, |v| v.get()).clamp(1, 16);
    let rows = (((w.n + threads - 1) / threads).div_ceil(stride)) * stride;
    let bands: Vec<Vec<(Prop, f32)>> = std::thread::scope(|s| {
        let mut hs = Vec::new();
        let mut j0 = 0;
        while j0 < w.n {
            let j1 = (j0 + rows).min(w.n);
            hs.push(s.spawn(move || {
                let mut out = Vec::new();
                candidates(
                    w, wdist, noise, grove_f, grove_scale, stride, cs, seed, layer, shade, gsz,
                    j0, j1, &mut out,
                );
                out
            }));
            j0 = j1;
        }
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    bands.into_iter().flatten().collect()
}

/// Gera os candidatos de uma faixa de linhas (só leitura do mundo).
#[allow(clippy::too_many_arguments)]
fn candidates(
    w: &World,
    wdist: &[f32],
    noise: &Noise,
    grove_f: Fbm,
    grove_scale: f32,
    stride: usize,
    cs: f32,
    seed: u32,
    layer: Layer,
    shade: &[f32],
    gsz: usize,
    j0: usize,
    j1: usize,
    out: &mut Vec<(Prop, f32)>,
) {
    let mut j = j0;
    while j < j1 {
        let mut i = 0usize;
        while i < w.n {
            let k = j * w.n + i;
            if w.mask[k] == 0
                || w.height[k] <= w.sea + 1.0
                || w.water[k] > w.height[k] + 0.05
                || w.river[k] > 0.02
            {
                i += stride;
                continue;
            }
            let h = w.height[k];
            let alt = h - w.sea;
            let slope = w.slope(i, j);
            let (x, z) = w.pos(i, j);
            let raw = 0.5 + 0.5 * noise.fbm(x / grove_scale + 11.0, z / grove_scale + 7.0, grove_f);
            let grove = 0.22 + 0.78 * smoothstep(0.28, 0.72, raw);
            let dist_agua = wdist[k];
            let t = w.temp[k];
            let hm = w.humid[k];
            let relief = 0.5 + 0.5 * slope.clamp(0.0, 1.0);

            // dossel não sofre sombra; sub-bosque e chão gostam dela (uns mais,
            // outros menos), como numa sucessão ecológica
            let sh = if layer.canopy { 0.0 } else { shade_at(shade, gsz, x, z, w.world) };
            let light = if layer.canopy { 1.0 } else { 0.55 + 0.9 * sh };

            let veg = tun().scatter_veg * grove * (0.55 + 0.95 * hm)
                * slope_mask(slope, 2.2)
                * (1.7 * relief).exp()
                * layer.dens
                * light;
            let r = hash01(k as u32 ^ seed);
            let count = (veg.min(3.0) as usize) + ((veg - veg.floor()) > r) as usize;
            for m in 0..count {
                let km = (k as u32) ^ ((m as u32).wrapping_mul(0x9e37_79b1));
                if let Some(id) = pick(t, hm, alt, slope, dist_agua, false, layer.canopy, km as usize, seed) {
                    let ang = m as f32 * 2.399_963_2 + hash01(km ^ seed ^ 0x51ed_270b) * std::f32::consts::TAU;
                    let rad = if count > 1 {
                        ((m as f32 + 0.5) / count as f32).sqrt() * 0.5 * cs.min(10.0)
                    } else {
                        0.0
                    };
                    let (px, pz) = (x + ang.cos() * rad, z + ang.sin() * rad);
                    let ph = w.ground_at(px, pz);
                    let fit = grove * suitability(&SPECIES[id as usize], t, hm, alt, slope, dist_agua);
                    out.push((place(px, pz, ph, cs * 0.2, id, km as usize, seed), fit));
                }
            }
            // animais: só na camada de baixo, raros, presos a chão utilizável
            if !layer.canopy {
                let ani = tun().scatter_animal * slope_mask(slope, 0.9) * (0.4 + 0.8 * grove);
                let ra = hash01(k as u32 ^ seed ^ 0x85eb_ca6b);
                if ra < ani {
                    if let Some(id) = pick(t, hm, alt, slope, dist_agua, true, false, k, seed) {
                        let fit = grove * suitability(&SPECIES[id as usize], t, hm, alt, slope, dist_agua);
                        out.push((place(x, z, h, cs, id, k, seed), fit));
                    }
                }
            }
            i += stride;
        }
        j += stride;
    }
}

fn place(x: f32, z: f32, h: f32, cs: f32, id: u16, k: usize, seed: u32) -> Prop {
    let jx = hash01(k as u32 ^ seed.wrapping_mul(31) ^ 0x51ed_270b) - 0.5;
    let jz = hash01(k as u32 ^ seed.wrapping_mul(17) ^ 0x2f91_d4c3) - 0.5;
    Prop {
        x: x + jx * cs,
        y: h,
        z: z + jz * cs,
        species: id,
        scale: 0.7 + 0.7 * hash01(k as u32 ^ seed ^ 0xa5a5_1f1f),
        rot: std::f32::consts::TAU * hash01(k as u32 ^ seed ^ 0x1656_67b1),
    }
}

/// Roleta determinística por aptidão entre as espécies de uma categoria.
#[allow(clippy::too_many_arguments)]
fn pick(
    t: f32,
    h: f32,
    alt: f32,
    slope: f32,
    dist_agua: f32,
    animal: bool,
    canopy: bool,
    k: usize,
    seed: u32,
) -> Option<u16> {
    let mut total = 0.0f32;
    let mut weights = [0.0f32; 64];
    for (id, s) in SPECIES.iter().enumerate() {
        if (s.kind == Kind::Animal) != animal {
            continue;
        }
        // dossel = árvores altas; o resto vai para o sub-bosque/chão
        if !animal && ((s.real_h >= 10.0) != canopy) {
            continue;
        }
        let wgt = s.weight * suitability(s, t, h, alt, slope, dist_agua);
        weights[id] = wgt;
        total += wgt;
    }
    if total <= 1e-6 {
        return None;
    }
    let r = hash01(k as u32 ^ seed ^ 0xc2b2_ae3d) * total;
    let mut acc = 0.0;
    for (id, &wgt) in weights.iter().enumerate() {
        if wgt <= 0.0 {
            continue;
        }
        acc += wgt;
        if r <= acc {
            return Some(id as u16);
        }
    }
    None
}
