//! Base matemática da geração procedural de árvores (calibração do
//! levementesalgado: geração procedural, não inventário florestal).
//!
//! Fluxo: clima da célula -> aptidão -> estabelecimento -> diâmetro ->
//! altura -> raio de copa -> base do tronco -> bifurcação -> raio do pai.
//!
//! O modelo de malha (troncos, galhos, filotaxia) vem em cima destes números.

/// Resposta à temperatura (°C): sobe de T_min a T_opt e cai até T_max.
pub fn f_temp(t: f32, t_min: f32, t_opt: f32, t_max: f32) -> f32 {
    if t <= t_min || t >= t_max {
        return 0.0;
    }
    let a = (t - t_min) / (t_opt - t_min);
    let b = (t_max - t) / (t_max - t_opt);
    a * b.powf((t_max - t_opt) / (t_opt - t_min))
}

/// Resposta à água (0..1): seca demais limita, saturação demais asfixia.
pub fn f_water(w: f32, w0: f32, w1: f32, w_sat: f32, p_anox: f32) -> f32 {
    smoothstep(w0, w1, w) * (1.0 - p_anox * smoothstep(w_sat, 1.0, w))
}

/// Estabelecimento: clima × luz disponível.
pub fn establishment(temp: f32, water: f32, light: f32, l_min: f32) -> f32 {
    temp * water * ((light - l_min) / (1.0 - l_min)).max(0.0)
}

/// Diâmetro ao longo do tempo efetivo: D(t) = D_max · (1 − e^(−r·E·t))^m.
pub fn diameter(d_max: f32, r: f32, e: f32, t: f32, m: f32) -> f32 {
    d_max * (1.0 - (-r * e * t).exp()).powf(m)
}

/// Altura a partir do diâmetro: H = H_max · (1 − e^(−a·D^b)).
pub fn height(h_max: f32, a: f32, d: f32, b: f32) -> f32 {
    h_max * (1.0 - (-a * d.powf(b)).exp())
}

/// Raio de copa: R_c = c · D^d · (1,15 − 0,35 · viz).
pub fn crown_radius(c: f32, d: f32, d_diam: f32, viz: f32) -> f32 {
    c * d_diam.powf(d) * (1.15 - 0.35 * viz)
}

/// Altura da primeira perna (base da copa), limitada entre 8% e 78% de H.
pub fn base_height(h: f32, beta0: f32, beta_s: f32, light: f32) -> f32 {
    h * (beta0 + beta_s * (1.0 - light)).clamp(0.08, 0.78)
}

/// Probabilidade de bifurcar no k-ésimo nível.
pub fn fork_prob(delta: f32, k: u32) -> f32 {
    (1.0 - delta + 0.12 * k as f32).clamp(0.05, 0.95)
}

/// Conservação de área (da Vinci): r_pai^α = Σ r_filho^α.
pub fn parent_radius(children: &[f32], alpha: f32) -> f32 {
    children.iter().map(|r| r.powf(alpha)).sum::<f32>().powf(1.0 / alpha)
}

/// Peso sucessional: aptidão climática × proximidade do estágio da espécie.
pub fn weight(temp: f32, water: f32, stage: f32, mu: f32) -> f32 {
    temp * water * (-((stage - mu) * (stage - mu)) / (2.0 * 0.22 * 0.22)).exp()
}

/// Estágio sucessional médio de cada nível.
pub fn mu(level: &str) -> f32 {
    match level {
        "Pioneira" => 0.15,
        "Secundária" => 0.50,
        _ => 0.85,
    }
}

/// Um arquétipo de árvore com seus parâmetros climáticos e alométricos.
pub struct Archetype {
    pub id: &'static str,
    pub biome: &'static str,
    pub level: &'static str,
    pub reference: &'static str,
    /// T_min, T_opt, T_max (°C)
    pub t: [f32; 3],
    /// W_0, W_1, W_sat, p_anox
    pub w: [f32; 4],
    pub l_min: f32,
    pub d_max: f32,
    pub h_max: f32,
    /// taxa de crescimento inicial
    pub r: f32,
    /// expoente do diâmetro
    pub m: f32,
    /// forma da altura
    pub a: f32,
    pub b: f32,
    /// copa
    pub c: f32,
    pub d: f32,
    /// β_0 / β_s (base da copa)
    pub beta: [f32; 2],
    /// δ / α (bifurcação e da Vinci)
    pub delta: f32,
    pub alpha: f32,
    /// tortuosidade em graus
    pub tort: f32,
    pub phyllotaxis: &'static str,
}

#[allow(clippy::too_many_arguments)]
const fn ar(
    id: &'static str,
    biome: &'static str,
    level: &'static str,
    reference: &'static str,
    t: [f32; 3],
    w: [f32; 4],
    l_min: f32,
    d_max: f32,
    h_max: f32,
    r: f32,
    m: f32,
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    beta: [f32; 2],
    delta: f32,
    alpha: f32,
    tort: f32,
    phyllotaxis: &'static str,
) -> Archetype {
    Archetype {
        id, biome, level, reference, t, w, l_min, d_max, h_max,
        r, m, a, b, c, d, beta, delta, alpha, tort, phyllotaxis,
    }
}

/// Os 21 arquétipos calibrados (3 por grupo de bioma × estágio sucessional).
pub static ARCHETYPES: &[Archetype] = &[
    ar("tr_pio", "Tropical úmido", "Pioneira", "Embaúba", [14.0, 27.0, 38.0], [0.35, 0.60, 0.88, 0.45], 0.55, 0.45, 22.0, 0.095, 1.15, 2.10, 0.80, 6.2, 0.65, [0.42, 0.28], 0.65, 1.95, 4.0, "espiral"),
    ar("tr_sec", "Tropical úmido", "Secundária", "Ingá", [12.0, 26.0, 37.0], [0.35, 0.62, 0.92, 0.25], 0.28, 0.75, 28.0, 0.045, 1.35, 1.65, 0.78, 7.4, 0.70, [0.28, 0.32], 0.30, 2.05, 6.0, "alterna"),
    ar("tr_cli", "Tropical úmido", "Clímax", "Jequitibá", [11.0, 25.0, 36.0], [0.38, 0.65, 0.86, 0.40], 0.10, 1.80, 48.0, 0.018, 1.60, 1.25, 0.82, 8.2, 0.72, [0.36, 0.34], 0.45, 2.15, 4.0, "espiral"),
    ar("sv_pio", "Savana / Cerrado", "Pioneira", "Lobeira", [10.0, 26.0, 40.0], [0.15, 0.38, 0.72, 0.80], 0.60, 0.22, 6.0, 0.085, 1.10, 2.40, 0.72, 5.0, 0.62, [0.20, 0.18], 0.25, 1.90, 11.0, "alterna"),
    ar("sv_sec", "Savana / Cerrado", "Secundária", "Pequi", [10.0, 25.0, 39.0], [0.14, 0.35, 0.70, 0.85], 0.38, 0.65, 14.0, 0.032, 1.35, 1.50, 0.70, 6.6, 0.68, [0.18, 0.20], 0.18, 2.10, 14.0, "oposta"),
    ar("sv_cli", "Savana / Cerrado", "Clímax", "Ipê-amarelo", [8.0, 24.0, 38.0], [0.16, 0.40, 0.74, 0.75], 0.25, 0.85, 20.0, 0.024, 1.45, 1.55, 0.74, 6.8, 0.68, [0.22, 0.24], 0.28, 2.05, 10.0, "oposta"),
    ar("sa_pio", "Semiárido", "Pioneira", "Jurema", [12.0, 29.0, 43.0], [0.06, 0.24, 0.62, 0.90], 0.65, 0.28, 8.0, 0.075, 1.15, 2.00, 0.70, 6.0, 0.64, [0.16, 0.16], 0.20, 1.90, 13.0, "alterna"),
    ar("sa_sec", "Semiárido", "Secundária", "Angico", [11.0, 28.0, 41.0], [0.10, 0.30, 0.68, 0.82], 0.40, 0.60, 15.0, 0.034, 1.35, 1.60, 0.74, 6.4, 0.66, [0.24, 0.22], 0.30, 2.05, 9.0, "alterna"),
    ar("sa_cli", "Semiárido", "Clímax", "Umbuzeiro", [12.0, 28.0, 42.0], [0.05, 0.22, 0.60, 0.92], 0.35, 0.90, 11.0, 0.016, 1.50, 1.10, 0.65, 8.4, 0.72, [0.14, 0.14], 0.15, 2.20, 15.0, "alterna"),
    ar("rb_pio", "Ribeirinho quente", "Pioneira", "Salgueiro", [2.0, 21.0, 35.0], [0.50, 0.78, 0.98, 0.05], 0.50, 0.65, 20.0, 0.080, 1.20, 1.80, 0.76, 6.5, 0.66, [0.20, 0.26], 0.35, 1.95, 8.0, "alterna"),
    ar("rb_sec", "Ribeirinho quente", "Secundária", "Choupo", [4.0, 23.0, 37.0], [0.42, 0.70, 0.95, 0.15], 0.38, 0.80, 26.0, 0.052, 1.30, 1.65, 0.80, 5.2, 0.62, [0.28, 0.30], 0.58, 2.00, 5.0, "alterna"),
    ar("rb_cli", "Ribeirinho quente", "Clímax", "Tamareira", [8.0, 28.0, 44.0], [0.22, 0.55, 0.94, 0.20], 0.45, 0.55, 24.0, 0.030, 1.05, 2.20, 0.90, 5.8, 0.45, [0.72, 0.06], 0.98, 2.00, 3.0, "coroa"),
    ar("md_pio", "Mediterrâneo", "Pioneira", "Pinheiro-de-alepo", [2.0, 20.0, 37.0], [0.12, 0.34, 0.72, 0.78], 0.58, 0.60, 20.0, 0.055, 1.25, 1.70, 0.76, 5.4, 0.64, [0.28, 0.26], 0.68, 1.95, 7.0, "verticilo"),
    ar("md_sec", "Mediterrâneo", "Secundária", "Oliveira", [3.0, 21.0, 38.0], [0.10, 0.32, 0.70, 0.82], 0.42, 0.85, 12.0, 0.020, 1.45, 1.20, 0.68, 6.2, 0.66, [0.16, 0.16], 0.18, 2.15, 14.0, "oposta"),
    ar("md_cli", "Mediterrâneo", "Clímax", "Azinheira", [0.0, 19.0, 36.0], [0.14, 0.38, 0.74, 0.75], 0.22, 1.10, 22.0, 0.017, 1.55, 1.25, 0.74, 6.8, 0.70, [0.20, 0.25], 0.22, 2.15, 9.0, "alterna"),
    ar("tm_pio", "Temperado úmido", "Pioneira", "Bétula", [-4.0, 17.0, 30.0], [0.25, 0.50, 0.86, 0.45], 0.55, 0.50, 24.0, 0.078, 1.20, 2.15, 0.82, 4.6, 0.60, [0.24, 0.30], 0.55, 1.95, 5.0, "alterna"),
    ar("tm_sec", "Temperado úmido", "Secundária", "Carvalho", [-2.0, 19.0, 33.0], [0.22, 0.48, 0.84, 0.55], 0.30, 1.35, 34.0, 0.022, 1.55, 1.25, 0.78, 6.8, 0.70, [0.22, 0.32], 0.22, 2.15, 7.0, "alterna"),
    ar("tm_cli", "Temperado úmido", "Clímax", "Faia", [-3.0, 16.0, 29.0], [0.30, 0.55, 0.84, 0.60], 0.06, 1.25, 38.0, 0.019, 1.60, 1.35, 0.80, 6.4, 0.68, [0.26, 0.36], 0.32, 2.05, 5.0, "alterna"),
    ar("bo_pio", "Boreal / montanha", "Pioneira", "Álamo", [-8.0, 15.0, 29.0], [0.24, 0.48, 0.86, 0.45], 0.58, 0.55, 26.0, 0.072, 1.20, 2.05, 0.82, 4.4, 0.58, [0.28, 0.32], 0.60, 1.95, 4.0, "alterna"),
    ar("bo_sec", "Boreal / montanha", "Secundária", "Pinheiro-silvestre", [-10.0, 14.0, 28.0], [0.18, 0.42, 0.80, 0.65], 0.35, 0.75, 30.0, 0.034, 1.40, 1.65, 0.80, 4.2, 0.56, [0.34, 0.30], 0.74, 1.95, 5.0, "verticilo"),
    ar("bo_cli", "Boreal / montanha", "Clímax", "Abeto", [-12.0, 12.0, 26.0], [0.26, 0.52, 0.88, 0.35], 0.14, 0.90, 36.0, 0.020, 1.55, 1.55, 0.84, 3.6, 0.52, [0.14, 0.26], 0.92, 1.95, 2.0, "verticilo"),
];

/// Arquétipo correspondente a um modelo de espécie do Enki (por semelhança).
pub fn archetype_for(name: &str) -> &'static Archetype {
    let id = match name {
        n if n.contains("Pine") => "bo_sec",
        n if n.contains("Snow") => "bo_pio",
        "BirchTree" | "BirchTree_Autumn" => "tm_pio",
        "CommonTree" => "tm_sec",
        "PalmTree" => "rb_cli",
        "Willow" => "rb_pio",
        _ => "tm_sec",
    };
    ARCHETYPES.iter().find(|a| a.id == id).unwrap_or(&ARCHETYPES[16])
}

/// Converte a temperatura normalizada do mundo (0..1) para °C aproximados
/// (faixa de calibração dos arquétipos: -12..44 °C).
pub fn temp_c(temp01: f32) -> f32 {
    -12.0 + 56.0 * temp01.clamp(0.0, 1.0)
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Esqueleto de ramificação por arquétipo:
/// (K_max, n_filhos, θ_base°, Δθ°, g_trop, η, envelope).
fn skeleton(a: &Archetype) -> (u32, u32, f32, f32, f32, f32, &'static str) {
    match a.id {
        "tr_pio" => (3, 2, 48.0, 6.0, 0.04, 0.58, "guarda"),
        "tr_sec" => (4, 2, 44.0, 8.0, 0.03, 0.62, "cupula"),
        "tr_cli" => (5, 3, 42.0, 7.0, 0.05, 0.64, "guarda"),
        "sv_pio" => (3, 2, 52.0, 10.0, 0.02, 0.60, "cupula"),
        "sv_sec" => (4, 2, 56.0, 10.0, -0.01, 0.65, "cupula"),
        "sv_cli" => (4, 2, 50.0, 9.0, 0.02, 0.64, "guarda"),
        "sa_pio" => (4, 2, 54.0, 10.0, 0.01, 0.62, "guarda"),
        "sa_sec" => (4, 2, 48.0, 8.0, 0.02, 0.60, "cupula"),
        "sa_cli" => (5, 3, 62.0, 9.0, -0.02, 0.68, "guarda"),
        "rb_pio" => (4, 2, 40.0, 8.0, -0.08, 0.60, "cupula"),
        "rb_sec" => (4, 2, 28.0, 6.0, 0.08, 0.56, "coluna"),
        "rb_cli" => (0, 0, 55.0, 0.0, -0.12, 0.00, "guarda"),
        "md_pio" => (3, 2, 50.0, 6.0, 0.03, 0.58, "guarda"),
        "md_sec" => (4, 2, 58.0, 10.0, 0.00, 0.64, "cupula"),
        "md_cli" => (5, 2, 50.0, 8.0, 0.02, 0.64, "cupula"),
        "tm_pio" => (4, 2, 38.0, 7.0, -0.04, 0.56, "coluna"),
        "tm_sec" => (5, 3, 52.0, 8.0, 0.02, 0.64, "cupula"),
        "tm_cli" => (5, 2, 46.0, 7.0, 0.03, 0.62, "cupula"),
        "bo_pio" => (4, 2, 36.0, 6.0, 0.05, 0.56, "coluna"),
        "bo_sec" => (3, 2, 56.0, 5.0, 0.02, 0.54, "guarda"),
        _ => (3, 2, 68.0, 4.0, -0.06, 0.50, "cone"), // bo_cli
    }
}

/// Envelope de comprimento do ramo ao longo da altura relativa ρ.
fn envelope(kind: &str, rho: f32, rho0: f32) -> f32 {
    let q = ((rho - rho0) / (1.0 - rho0).max(1e-3)).clamp(0.0, 1.0);
    match kind {
        "cone" => (1.0 - 0.78 * rho).max(0.15),
        "cupula" => 0.45 + 0.55 * (std::f32::consts::PI * q).sin(),
        "guarda" => 0.35 + 0.65 * q.powf(0.65),
        _ => 0.65 + 0.35 * (std::f32::consts::PI * q).sin(),
    }
}

// ------------------------------------------------------------------ malha
use crate::obj::Mesh;

/// Árvore crescida: malha + medidas usadas.
pub struct Grown {
    pub mesh: Mesh,
    /// diâmetro do tronco (m)
    pub diameter: f32,
    /// altura (m)
    pub height: f32,
    /// raio de copa (m)
    pub crown: f32,
    /// altura da base da copa (m)
    pub base: f32,
    /// quantos segmentos de galho entraram
    pub branches: u32,
    /// quantas folhas entraram
    pub leaves: u32,
}

/// RNG determinístico pequeno (xorshift), mesmo estilo do resto do projeto.
struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x >> 8) as f32 / 16_777_216.0
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-6);
    [a[0] / l, a[1] / l, a[2] / l]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// Tubo (tronco/galho): anel de `sides` vértices em cada ponta.
#[allow(clippy::too_many_arguments)]
fn tube(m: &mut Mesh, from: [f32; 3], to: [f32; 3], r0: f32, r1: f32, sides: usize) {
    let axis = norm([to[0] - from[0], to[1] - from[1], to[2] - from[2]]);
    let helper = if axis[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
    let u = norm(cross(axis, helper));
    let v = cross(axis, u);
    let base = m.pos.len() as u32;
    for (c, r) in [(from, r0), (to, r1)] {
        for k in 0..sides {
            let a = k as f32 / sides as f32 * std::f32::consts::TAU;
            let dir = add(mul(u, a.cos()), mul(v, a.sin()));
            m.pos.push(add(c, mul(dir, r)));
            m.nrm.push(norm(add(dir, mul(axis, -0.2))));
        }
    }
    let sd = sides as u32;
    for k in 0..sd {
        let k1 = (k + 1) % sd;
        m.idx.extend_from_slice(&[base + k, base + sd + k, base + k1, base + k1, base + sd + k, base + sd + k1]);
    }
}

/// Folha simples: losango de duas faces viradas para cima e para baixo.
fn leaf(m: &mut Mesh, at: [f32; 3], size: f32, ang: f32) {
    let dir = [ang.cos(), 0.35, ang.sin()];
    let u = norm(cross(dir, [0.0, 1.0, 0.0]));
    let v = norm(cross(dir, u));
    let base = m.pos.len() as u32;
    for (du, dv) in [(0.0f32, -1.0f32), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)] {
        m.pos.push(add(at, add(mul(u, du * size), mul(v, dv * size * 0.45))));
        m.nrm.push([0.0, 1.0, 0.0]);
    }
    m.idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// Ajustes de silhueta por espécie: (início da copa em fração de H, queda dos
/// galhos, multiplicador de folhas, tem tronco).
fn silhouette(name: &str) -> (f32, f32, f32, bool) {
    match name {
        // cone desde a base, galhos caindo como saia
        n if n.starts_with("Pine") => (0.10, 0.50, 1.2, true),
        // copa alta: tronco longo e limpo até em cima
        "BirchTree" | "BirchTree_Autumn" => (0.62, 0.05, 1.0, true),
        // carvalho: copa larga e esparsa, tronco grosso
        "CommonTree" => (0.32, 0.15, 0.55, true),
        // palmeira: folhagem só no ápice
        "PalmTree" => (0.88, -0.05, 1.4, true),
        // chorão: galhos caindo como chuva
        "Willow" => (0.42, 0.60, 1.3, true),
        // arbusto: sem tronco, só galhinhos e folhas densas
        "Bush" | "Bush_Snow" | "BushBerries" => (0.0, 0.10, 1.6, false),
        "Plant" => (0.0, 0.20, 1.2, false),
        _ => (0.30, 0.10, 1.0, true),
    }
}

/// Gera a árvore de um arquétipo para um clima e uma idade (anos efetivos).
/// A idade escala diâmetro, altura, nº de níveis, galhos e folhas.
#[allow(clippy::too_many_arguments)]
pub fn grow(
    a: &Archetype,
    name: &str,
    temp01: f32,
    humid: f32,
    stage: f32,
    light: f32,
    age: f32,
    seed: u32,
) -> Grown {
    let t = temp_c(temp01);
    let ft = f_temp(t, a.t[0], a.t[1], a.t[2]);
    let fw = f_water(humid, a.w[0], a.w[1], a.w[2], a.w[3]);
    // aptidão relativa: o estágio da espécie pesa no estabelecimento
    let e = establishment(ft, fw, light, a.l_min) * weight(ft, fw, stage, mu(a.level)).max(0.0);
    let (crown_start, droop, leaf_mult, has_trunk) = silhouette(name);
    let d = diameter(a.d_max, a.r, e, age, a.m);
    // arbusto não é árvore: no máximo ~1 m
    let h = if has_trunk { height(a.h_max, a.a, d, a.b) } else { height(a.h_max, a.a, d, a.b).min(1.0) };
    let rc = crown_radius(a.c, a.d, d, 0.3);
    let hb = base_height(h, a.beta[0], a.beta[1], light);

    let mut out = Grown {
        mesh: Mesh { pos: Vec::new(), nrm: Vec::new(), idx: Vec::new() },
        diameter: d,
        height: h,
        crown: rc,
        base: hb,
        branches: 0,
        leaves: 0,
    };
    if e <= 1e-4 || h < 1.0 {
        return out;
    }

    let mut rng = Rng(seed | 1);
    // tronco principal: da base até o início da copa
    let trunk_r = (d * 0.5).max(0.06);
    // entrenó primário: mais segmentos, mais afilamento e sapopema com a idade
    let segs = (3 + (age / 22.0) as usize).clamp(3, 12);
    let taper = (0.30 + 0.020 * age).clamp(0.30, 0.72);
    let mut prev = [0.0f32, 0.0, 0.0];
    let segs = if has_trunk { segs } else { 1 };
    let trunk_top = hb.max(h * crown_start);
    for k in 1..=segs {
        let f = k as f32 / segs as f32;
        let tort = a.tort.to_radians() * rng.range(-1.0, 1.0) * (0.6 + age / 120.0);
        let p = [tort.cos() * f * 0.8, trunk_top * f, tort.sin() * f * 0.8];
        let r0 = trunk_r * (1.0 - taper * (k - 1) as f32 / segs as f32);
        let r1 = trunk_r * (1.0 - taper * f);
        // base alargada (sapopema) nos primeiros metros de árvores adultas
        let flare = if k == 1 { 1.0 + (age / 130.0).clamp(0.0, 0.45) } else { 1.0 };
        tube(&mut out.mesh, prev, p, r0 * flare, r1, 6);
        prev = p;
    }

    // esqueleto do arquétipo: níveis, filhos, ângulo, tropismo, envelope
    let (k_max, n_filhos, th_base, dth, g_trop, eta, env) = skeleton(a);
    // níveis: jovem abre menos que o máximo do arquétipo
    let levels = ((k_max as f32 * (0.45 + age / 110.0)).round() as u32).clamp(1, k_max.max(1));
    let rho0 = (hb / h).clamp(0.0, 0.95);
    let mut tips = vec![(prev, trunk_r * 0.7)];
    for level in 0..levels {
        let p_fork = fork_prob(a.delta, level);
        // nº de filhos vem do arquétipo (codominante) e cresce um pouco com a idade
        let n = (n_filhos.max(2) + (age > 40.0) as u32 + (age > 90.0) as u32).clamp(2, 5);
        let theta = (th_base + dth * level as f32).to_radians();
        let rho = (tips.iter().map(|(t, _)| t[1]).sum::<f32>() / tips.len().max(1) as f32 / h).clamp(0.0, 1.0);
        let env_f = envelope(env, rho, rho0);
        let mut next = Vec::new();
        for (tip, r) in tips.iter().copied() {
            let radii: Vec<f32> = (0..n).map(|_| r * rng.range(0.55, 0.8)).collect();
            let parent = parent_radius(&radii, a.alpha);
            let _ = parent;
            for (b, rr) in radii.iter().enumerate() {
                // filotaxia: ângulo áureo na espiral, alternado nos outros arranjos
                let ang = match a.phyllotaxis {
                    "espiral" | "coroa" => (level * n + b as u32) as f32 * 2.399_963_2,
                    "verticilo" => b as f32 * std::f32::consts::TAU / n as f32,
                    _ => (level + b as u32) as f32 * std::f32::consts::PI,
                };
                // direção: ângulo θ com a vertical, tropismo puxando para cima
                let up = (theta.cos() + g_trop - droop * (level as f32 + 1.0) * 0.18).clamp(0.10, 1.0);
                let radial = (1.0 - up * up).max(0.0).sqrt();
                let len = h * 0.20
                    * eta.powi(level as i32)
                    * env_f
                    * rng.range(0.75, 1.2);
                let dir = norm([ang.cos() * radial, up, ang.sin() * radial]);
                let to = add(tip, mul(dir, len));
                tube(&mut out.mesh, tip, to, *rr, *rr * 0.6, 5);
                out.branches += 1;
                next.push((to, rr * 0.6));
                // folhas nas pontas: mais com idade e copa
                let n_leaves = (((rc * age * 0.12).clamp(0.0, 14.0)) * leaf_mult) as u32 + 1;
                for _ in 0..n_leaves {
                    let off = [rng.range(-0.3, 0.3) * rc, rng.range(0.0, 0.5), rng.range(-0.3, 0.3) * rc];
                    leaf(&mut out.mesh, add(to, off), 0.25 + 0.02 * age, rng.range(0.0, std::f32::consts::TAU));
                    out.leaves += 1;
                }
            }
        }
        tips = next;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curvas_saem_como_esperado() {
        // f_T: 1 no ótimo, 0 fora da faixa
        let (tmin, topt, tmax) = (14.0, 27.0, 38.0);
        assert!((f_temp(topt, tmin, topt, tmax) - 1.0).abs() < 1e-5);
        assert_eq!(f_temp(10.0, tmin, topt, tmax), 0.0);
        assert_eq!(f_temp(40.0, tmin, topt, tmax), 0.0);
        assert!(f_temp(20.0, tmin, topt, tmax) > 0.5);
        // f_W: cresce com a água e cai na saturação
        let w = f_water(0.7, 0.35, 0.60, 0.88, 0.45);
        assert!(w > 0.5 && w <= 1.0);
        assert_eq!(f_water(0.1, 0.35, 0.60, 0.88, 0.45), 0.0);
        // diâmetro e altura crescem com o tempo
        let d1 = diameter(1.8, 0.018, 1.0, 10.0, 1.6);
        let d2 = diameter(1.8, 0.018, 1.0, 100.0, 1.6);
        assert!(d2 > d1);
        assert!(height(48.0, 1.25, d2, 0.82) > height(48.0, 1.25, d1, 0.82));
        // da Vinci: raio do pai >= raio de um filho
        let r = parent_radius(&[0.3, 0.3, 0.3], 2.0);
        assert!(r >= 0.3);
    }

    #[test]
    fn arvore_cresce_com_idade_e_é_determinística() {
        let a = &ARCHETYPES[1]; // tr_sec
        let y = grow(a, "CommonTree", 0.75, 0.8, 0.5, 0.9, 8.0, 7);
        let o = grow(a, "CommonTree", 0.75, 0.8, 0.5, 0.9, 90.0, 7);
        // mais velha = mais alta, mais galhos e mais folhas
        assert!(o.height > y.height, "{} vs {}", o.height, y.height);
        assert!(o.branches > y.branches);
        assert!(o.leaves > y.leaves);
        assert!(!o.mesh.idx.is_empty());
        // mesma seed, mesma malha
        let o2 = grow(a, "CommonTree", 0.75, 0.8, 0.5, 0.9, 90.0, 7);
        assert_eq!(o.mesh.idx, o2.mesh.idx);
        assert_eq!(o.mesh.pos.len(), o2.mesh.pos.len());
        // clima incompatível = sem árvore
        let none = grow(a, "CommonTree", 0.02, 0.5, 0.5, 0.9, 90.0, 7);
        assert!(none.mesh.idx.is_empty());
    }

    #[test]
    fn arquétipos_cobrem_clima() {
        assert_eq!(ARCHETYPES.len(), 21);
        // clima tropical: os tropicais pesam mais que os boreais
        let t = f_temp(26.0, 12.0, 26.0, 37.0);
        let w = f_water(0.7, 0.35, 0.62, 0.92, 0.25);
        let tr = weight(t, w, 0.5, mu("Secundária"));
        let bo = weight(f_temp(26.0, -10.0, 14.0, 28.0), w, 0.5, mu("Secundária"));
        assert!(tr > bo);
        // e no clima frio, o contrário
        let wc = f_water(0.6, 0.18, 0.42, 0.80, 0.65);
        assert!(weight(f_temp(10.0, -10.0, 14.0, 28.0), wc, 0.5, mu("Secundária"))
            > weight(f_temp(10.0, 12.0, 26.0, 37.0), wc, 0.5, mu("Secundária")));
        // todos os arquétipos têm faixas válidas
        for a in ARCHETYPES {
            assert!(a.t[0] < a.t[1] && a.t[1] < a.t[2], "{}", a.id);
            assert!(a.w[0] < a.w[1] && a.w[1] < a.w[2], "{}", a.id);
        }
    }
}
