//! Distribuição determinística de vegetação e animais pelo mundo.
//!
//! Cada célula amostrada (a cada `stride` células) decide, por hash,
//! se recebe um prop. A espécie sai de uma roleta ponderada por:
//! - preferência de temperatura e umidade (as mesmas do bioma, já com altitude);
//! - altitude máxima e inclinação máxima;
//! - proximidade de água (para espécies de margem);
//! - agrupamento em manchas (fBm de baixa frequência), que dá bosques em vez
//!   de árvores uniformemente espalhadas.
//!
//! Tudo é função da seed e do mundo: mesma seed, mesmo resultado, em qualquer
//! backend. Nada é armazenado no `.bin`; os props podem ser recalculados por
//! chunk quando o servidor precisar.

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

/// Tipo do prop: muda a densidade e o espaçamento.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Tree,
    Bush,
    Rock,
    Grass,
    Animal,
}

/// Uma espécie jogável, com os nomes dos modelos do pacote de assets.
pub struct Species {
    pub name: &'static str,
    pub kind: Kind,
    /// faixa ideal de temperatura local (0..1)
    pub t: (f32, f32),
    /// faixa ideal de umidade (0..1)
    pub h: (f32, f32),
    /// altitude máxima (m); acima disso só a curva de transição
    pub alt: f32,
    /// inclinação máxima (m/m)
    pub slope: f32,
    /// só nas margens de rio/lago
    pub wet: bool,
    /// peso relativo dentro do tipo
    pub weight: f32,
}

const fn sp(
    name: &'static str,
    kind: Kind,
    t: (f32, f32),
    h: (f32, f32),
    alt: f32,
    slope: f32,
    wet: bool,
    weight: f32,
) -> Species {
    Species { name, kind, t, h, alt, slope, wet, weight }
}

/// Catálogo de espécies: nomes iguais aos modelos de `assets/nature/`.
pub static SPECIES: &[Species] = &[
    // ---- árvores
    sp("PineTree_Snow", Kind::Tree, (0.00, 0.28), (0.30, 1.00), 2600.0, 1.8, false, 1.4),
    sp("BirchTree_Snow", Kind::Tree, (0.00, 0.30), (0.30, 0.90), 2400.0, 1.6, false, 0.9),
    sp("BirchTree", Kind::Tree, (0.26, 0.55), (0.30, 0.78), 1900.0, 1.5, false, 1.1),
    sp("BirchTree_Autumn", Kind::Tree, (0.34, 0.58), (0.28, 0.65), 1600.0, 1.4, false, 0.5),
    sp("CommonTree", Kind::Tree, (0.36, 0.66), (0.38, 0.80), 1800.0, 1.4, false, 1.2),
    sp("PalmTree", Kind::Tree, (0.70, 1.00), (0.52, 1.00), 900.0, 1.0, false, 1.3),
    sp("Willow", Kind::Tree, (0.32, 0.80), (0.48, 1.00), 1400.0, 0.8, true, 1.2),
    // ---- arbustos e vegetação rasteira
    sp("Bush", Kind::Bush, (0.28, 0.95), (0.30, 0.95), 2600.0, 1.8, false, 0.8),
    sp("Bush_Snow", Kind::Bush, (0.00, 0.30), (0.25, 0.90), 2600.0, 1.6, false, 0.7),
    sp("BushBerries", Kind::Bush, (0.34, 0.78), (0.38, 0.92), 2000.0, 1.4, false, 0.5),
    sp("Plant", Kind::Bush, (0.72, 1.00), (0.55, 1.00), 1200.0, 1.2, false, 0.8),
    sp("Cactus", Kind::Bush, (0.65, 1.00), (0.00, 0.40), 1400.0, 1.2, false, 1.2),
    sp("Lilypad", Kind::Grass, (0.45, 1.00), (0.50, 1.00), 1200.0, 0.2, true, 0.6),
    // ---- gramíneas e flores
    sp("Grass", Kind::Grass, (0.18, 0.95), (0.20, 0.85), 3000.0, 2.0, false, 0.9),
    sp("Flowers", Kind::Grass, (0.28, 0.82), (0.32, 0.85), 2200.0, 1.8, false, 0.6),
    sp("Wheat", Kind::Grass, (0.32, 0.70), (0.22, 0.58), 900.0, 0.8, false, 0.3),
    sp("Corn", Kind::Grass, (0.48, 0.82), (0.32, 0.70), 900.0, 0.8, false, 0.2),
    // ---- pedras e troncos
    sp("Rock", Kind::Rock, (0.00, 1.00), (0.00, 1.00), 4200.0, 3.0, false, 0.5),
    sp("Rock_Moss", Kind::Rock, (0.28, 0.92), (0.35, 1.00), 3200.0, 2.6, false, 0.4),
    sp("TreeStump", Kind::Rock, (0.30, 0.72), (0.35, 0.85), 1800.0, 1.2, false, 0.2),
    // ---- animais (densidade própria, bem menor)
    sp("Husky", Kind::Animal, (0.00, 0.28), (0.20, 0.85), 2600.0, 1.5, false, 0.6),
    sp("Wolf", Kind::Animal, (0.00, 0.38), (0.28, 0.92), 2600.0, 1.8, false, 0.5),
    sp("Fox", Kind::Animal, (0.18, 0.60), (0.12, 0.62), 2200.0, 1.4, false, 0.6),
    sp("Stag", Kind::Animal, (0.28, 0.66), (0.35, 0.92), 2200.0, 1.6, false, 0.6),
    sp("Deer", Kind::Animal, (0.28, 0.68), (0.32, 0.88), 2200.0, 1.6, false, 0.6),
    sp("ShibaInu", Kind::Animal, (0.34, 0.72), (0.28, 0.82), 1800.0, 1.2, false, 0.3),
    sp("Horse", Kind::Animal, (0.42, 0.82), (0.18, 0.62), 1600.0, 1.0, false, 0.5),
    sp("Bull", Kind::Animal, (0.42, 0.82), (0.22, 0.68), 1600.0, 1.0, false, 0.4),
    sp("Cow", Kind::Animal, (0.42, 0.82), (0.26, 0.72), 1600.0, 1.0, false, 0.4),
    sp("Donkey", Kind::Animal, (0.50, 0.92), (0.04, 0.38), 1600.0, 1.2, false, 0.4),
    sp("Alpaca", Kind::Animal, (0.10, 0.45), (0.18, 0.60), 3600.0, 2.4, false, 0.3),
];

/// Nome do modelo de uma espécie.
pub fn species_name(id: u16) -> &'static str {
    SPECIES.get(id as usize).map_or("?", |s| s.name)
}

/// Tipo de uma espécie (cor do marcador no mapa, etc.).
pub fn species_kind(id: u16) -> Kind {
    SPECIES.get(id as usize).map_or(Kind::Grass, |s| s.kind)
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

/// Distribui props pelo mundo. `stride` = células entre amostras (2 = uma
/// amostra a cada 2 células).
pub fn scatter(w: &World, p: &Params) -> Vec<Prop> {
    let stride = tun().scatter_stride.max(1);
    let grove_scale = tun().scatter_grove.max(1.0);
    let noise = Noise::new(p.seed ^ 0x9a5c_31f7);
    let grove_f = Fbm { octaves: 3, lacunarity: 2.0, gain: 0.6 };
    let cs = w.cell_size() * stride as f32;
    let seed = p.seed.wrapping_mul(0x9e37_79b1);
    let mut out = Vec::new();
    let mut j = 0usize;
    while j < w.n {
        let mut i = 0usize;
        while i < w.n {
            let k = j * w.n + i;
            // fora da forma, no mar ou dentro de rio/lago: nada nasce
            if w.mask[k] == 0
                || w.height[k] <= w.sea + 1.0
                || w.water[k] > w.height[k] + 0.05
                || w.river[k] > 0.02
            {
                i += stride;
                continue;
            }
            let h = w.height[k];
            let slope = w.slope(i, j);
            let (x, z) = w.pos(i, j);
            // manchas de vegetação: bosques em vez de distribuição uniforme
            let grove = 0.5 + 0.5 * noise.fbm(x / grove_scale + 11.0, z / grove_scale + 7.0, grove_f);
            let wet = near_water(w, i, j);
            let t = w.temp[k];
            let hm = w.humid[k];

            // vegetação: mais densa no úmido (selva), rala no seco
            let veg = tun().scatter_veg * grove * (0.45 + 1.15 * hm) * slope_mask(slope, 2.2);
            let r = hash01(k as u32 ^ seed);
            if r < veg {
                if let Some(id) = pick(t, hm, h, slope, wet, false, k, seed) {
                    out.push(place(x, z, h, cs, id, k, seed));
                }
            }
            // animais: raros e presos a chão utilizável
            let ani = tun().scatter_animal * slope_mask(slope, 0.9) * (0.4 + 0.8 * grove);
            let ra = hash01(k as u32 ^ seed ^ 0x85eb_ca6b);
            if ra < ani {
                if let Some(id) = pick(t, hm, h, slope, wet, true, k, seed) {
                    out.push(place(x, z, h, cs, id, k, seed));
                }
            }
            i += stride;
        }
        j += stride;
    }
    out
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

/// Curva de tolerância a inclinação: 1 no plano, 0 acima de `max`.
fn slope_mask(slope: f32, max: f32) -> f32 {
    if max <= 0.0 {
        return 0.0;
    }
    let t = (slope / max).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// Peso de uma faixa (lo..hi) com transição suave fora dela.
fn band(v: f32, lo: f32, hi: f32) -> f32 {
    let e = 0.14;
    let a = ((v - (lo - e)) / e).clamp(0.0, 1.0);
    let b = (((hi + e) - v) / e).clamp(0.0, 1.0);
    (a * a * (3.0 - 2.0 * a)) * (b * b * (3.0 - 2.0 * b))
}

/// Roleta determinística entre as espécies de uma categoria.
fn pick(t: f32, h: f32, alt: f32, slope: f32, wet: bool, animal: bool, k: usize, seed: u32) -> Option<u16> {
    let mut total = 0.0f32;
    let mut weights = [0.0f32; 64];
    for (id, s) in SPECIES.iter().enumerate() {
        if (s.kind == Kind::Animal) != animal {
            continue;
        }
        if s.wet && !wet {
            continue;
        }
        if slope > s.slope || alt > s.alt + 400.0 {
            continue;
        }
        let wgt = s.weight
            * band(t, s.t.0, s.t.1)
            * band(h, s.h.0, s.h.1)
            * slope_mask(slope, s.slope)
            * (1.0 - ((alt / (s.alt + 200.0)) - 1.0).max(0.0).min(1.0));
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

/// Tem água (rio/lago/mar) em algum vizinho?
fn near_water(w: &World, i: usize, j: usize) -> bool {
    let n = w.n;
    for dj in -1i32..=1 {
        for di in -1i32..=1 {
            let (ii, jj) = (i as i32 + di, j as i32 + dj);
            if ii < 0 || jj < 0 || ii >= n as i32 || jj >= n as i32 {
                continue;
            }
            let k = jj as usize * n + ii as usize;
            if w.water[k] > w.height[k] + 0.05 {
                return true;
            }
        }
    }
    false
}
