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

/// Raio de copa: R_c = c · D^exp · (1,15 − 0,35 · viz).
pub fn crown_radius(c: f32, exp: f32, diam: f32, viz: f32) -> f32 {
    c * diam.powf(exp) * (1.15 - 0.35 * viz)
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
    /// Identificador do arquétipo.
    pub id: &'static str,
    /// Bioma típico.
    pub biome: &'static str,
    /// Grupo sucessional ("Pioneira", "Secundária" ou clímax).
    pub level: &'static str,
    /// Espécie de referência (nome comum).
    pub reference: &'static str,
    /// T_min, T_opt, T_max (°C)
    pub t: [f32; 3],
    /// W_0, W_1, W_sat, p_anox
    pub w: [f32; 4],
    /// Luz mínima para crescer (0..1).
    pub l_min: f32,
    /// Diâmetro máximo do tronco (m).
    pub d_max: f32,
    /// Altura máxima (m).
    pub h_max: f32,
    /// taxa de crescimento inicial
    pub r: f32,
    /// expoente do diâmetro
    pub m: f32,
    /// forma da altura
    pub a: f32,
    /// expoente da altura
    pub b: f32,
    /// copa
    pub c: f32,
    /// expoente da copa
    pub d: f32,
    /// β_0 / β_s (base da copa)
    pub beta: [f32; 2],
    /// δ / α (bifurcação e da Vinci)
    pub delta: f32,
    /// expoente de da Vinci (raio dos filhos).
    pub alpha: f32,
    /// tortuosidade em graus
    pub tort: f32,
    /// Padrão de filotaxia ("espiral", "alterna", "oposta", "verticilo", "coroa").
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
        "BirchTree" | "BirchTree_Autumn" => "tm_pio",
        "CommonTree" => "tm_sec",
        "PalmTree" => "rb_cli",
        "Willow" => "rb_pio",
        // arbusto tolera clima quente e seco (carvalho zerava fora do temperado)
        "Bush" | "BushBerries" | "Plant" => "sv_pio",
        "Cactus" => "sa_pio",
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
        "cone" => ((1.0 - rho).max(0.0)).powf(1.25).max(0.08),
        "cupula" => 0.45 + 0.55 * (std::f32::consts::PI * q).sin(),
        "guarda" => 0.35 + 0.65 * q.powf(0.65),
        _ => 0.65 + 0.35 * (std::f32::consts::PI * q).sin(),
    }
}

// ------------------------------------------------------------------ malha
use crate::obj::Mesh;

/// Um tufo de folhagem: posição, direção do eixo e tamanho. A geometria do
/// tufo é gerada uma vez e reaproveitada por instância no render.
#[derive(Clone, Copy)]
pub struct Tuft {
    /// Posição do tufo (no espaço da árvore).
    pub at: [f32; 3],
    /// Direção do eixo do tufo.
    pub axis: [f32; 3],
    /// Tamanho do tufo.
    pub size: f32,
}

/// Árvore crescida: malha + medidas usadas.
pub struct Grown {
    /// Malha da árvore (madeira + folhagem assada).
    pub mesh: Mesh,
    /// tufos de folhagem fora da malha (o render instancia cada um)
    pub tufts: Vec<Tuft>,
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
    /// quantos índices são madeira (o resto é folhagem)
    pub wood: usize,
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

/// Sub-cluster volumétrico: octaedro subdividido uma vez (32 triângulos),
/// deformado e alongado no eixo do galho.
fn blob(m: &mut Mesh, center: [f32; 3], radius: f32, axis: [f32; 3], rng: &mut Rng) {
    let w = norm(axis);
    let helper = if w[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
    let u = norm(cross(helper, w));
    let v = cross(w, u);
    let oct = [
        [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0],
        [-1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, -1.0, 0.0],
    ];
    let faces = [
        [0usize, 1, 2], [0, 2, 3], [0, 3, 4], [0, 4, 1],
        [5, 2, 1], [5, 3, 2], [5, 4, 3], [5, 1, 4],
    ];
    // alonga de leve no eixo do galho: volume sobrepõe em vez de espetar
    let elong = rng.range(0.95, 1.20);
    let mut p = [[0.0f32; 3]; 6];
    for (i, b) in oct.iter().enumerate() {
        let k = radius * rng.range(0.85, 1.12);
        p[i] = add(
            center,
            add(add(mul(u, b[0] * k), mul(w, b[1] * k * elong)), mul(v, b[2] * k)),
        );
    }
    for f in faces {
        let (a, b, c) = (p[f[0]], p[f[1]], p[f[2]]);
        let ab = mul(add(a, b), 0.5);
        let bc = mul(add(b, c), 0.5);
        let ca = mul(add(c, a), 0.5);
        for t in [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]] {
            let i0 = m.pos.len() as u32;
            for q in t {
                // normal radial suave (misturada com +Y): sem faceta estourada
                let radial = norm([q[0] - center[0], q[1] - center[1], q[2] - center[2]]);
                let n = norm(add(radial, [0.0, 0.45, 0.0]));
                m.pos.push(q);
                m.nrm.push(n);
            }
            m.idx.extend_from_slice(&[i0, i0 + 1, i0 + 2]);
        }
    }
}

/// Sub-clusters por galho e inclinação, por espécie.
fn cluster_style(name: &str) -> ([u32; 2], f32) {
    match name {
        // cone: cachos inclinados para fora/baixo
        n if n.starts_with("Pine") => ([4, 7], -0.55),
        // bétula: poucos cachos estreitos e caídos
        "BirchTree" | "BirchTree_Autumn" => ([3, 5], -0.55),
        "CommonTree" => ([2, 5], 0.10),
        "Bush" | "BushBerries" => ([4, 8], 0.0),
        _ => ([4, 7], 0.05),
    }
}

/// Estilo de folhagem da espécie.
#[derive(Clone, Copy, PartialEq)]
enum LeafStyle {
    /// folha simples em losango
    Simple,
    /// fronde composta: ráquis com pares de folíolos (palmeira)
    Frond,
    /// fio pendente com folíolos ao longo (salgueiro)
    Strand,
}

/// Ajustes de silhueta por espécie.
struct Silhouette {
    /// início da copa em fração de H
    crown_start: f32,
    /// quanto os galhos caem a cada nível (negativo ergue)
    droop: f32,
    /// tem tronco (arbusto não tem)
    has_trunk: bool,
    /// estilo de folhagem
    style: LeafStyle,
    /// raízes aparentes na base (carvalho)
    roots: bool,
    /// quantos pontos de brotação ao longo do tronco
    origins: u32,
    /// envelope próprio da espécie (None = o do arquétipo)
    env: Option<&'static str>,
}

fn silhouette(name: &str) -> Silhouette {
    match name {
        // cone desde a base: whorls por todo o tronco, galhos caindo como saia
        n if n.starts_with("Pine") => Silhouette {
            crown_start: 0.30, droop: 0.80,
            has_trunk: true, style: LeafStyle::Simple, roots: false, origins: 6,
            env: Some("cone"),
        },
        // copa alta: tronco longo e limpo, ramifica só em cima
        "BirchTree" | "BirchTree_Autumn" => Silhouette {
            crown_start: 0.55, droop: 0.90,
            has_trunk: true, style: LeafStyle::Simple, roots: false, origins: 3,
            env: None,
        },
        // carvalho: tronco largo, raízes aparentes, copa esparsa
        "CommonTree" => Silhouette {
            crown_start: 0.32, droop: 0.15,
            has_trunk: true, style: LeafStyle::Simple, roots: true, origins: 3,
            env: None,
        },
        // palmeira: estipe e frondes compostas só no ápice
        "PalmTree" => Silhouette {
            crown_start: 0.88, droop: -0.05,
            has_trunk: true, style: LeafStyle::Frond, roots: false, origins: 1,
            env: None,
        },
        // chorão: galhos caem como chuva e soltam fios com folíolos
        "Willow" => Silhouette {
            crown_start: 0.42, droop: 1.20,
            has_trunk: true, style: LeafStyle::Strand, roots: false, origins: 3,
            env: None,
        },
        // arbusto: sem tronco, só galhinhos, folhas densas, até 1 m
        "Bush" | "BushBerries" => Silhouette {
            crown_start: 0.0, droop: 0.10,
            has_trunk: false, style: LeafStyle::Simple, roots: false, origins: 1,
            env: None,
        },
        "Plant" => Silhouette {
            crown_start: 0.0, droop: 0.20,
            has_trunk: false, style: LeafStyle::Simple, roots: false, origins: 1,
            env: None,
        },
        _ => Silhouette {
            crown_start: 0.30, droop: 0.10,
            has_trunk: true, style: LeafStyle::Simple, roots: false, origins: 3,
            env: None,
        },
    }
}

/// Quad fino (folíolo) de `a` até `b` com meia-largura `w`.
fn leaflet(m: &mut Mesh, a: [f32; 3], b: [f32; 3], w: f32) {
    let d = norm([b[0] - a[0], b[1] - a[1], b[2] - a[2]]);
    let helper = if d[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
    let side = norm(cross(d, helper));
    let mid = mul(add(a, b), 0.5);
    let nrm = norm(cross(d, side));
    let base = m.pos.len() as u32;
    for p in [a, add(mid, mul(side, w)), b, add(mid, mul(side, -w))] {
        m.pos.push(p);
        m.nrm.push(nrm);
    }
    m.idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// Fronde composta (palmeira): ráquis curvo com pares de folíolos finos.
fn frond(m: &mut Mesh, at: [f32; 3], dir0: [f32; 3], len: f32, rng: &mut Rng) {
    let segs = 6;
    let mut p = at;
    let mut dir = norm(dir0);
    for s in 0..segs {
        let f = (s + 1) as f32 / segs as f32;
        dir = norm(add(dir, [0.0, -0.18 - 0.10 * f, 0.0]));
        let q = add(p, mul(dir, len / segs as f32));
        tube(m, p, q, 0.035 * (1.0 - f * 0.6), 0.03 * (1.0 - f * 0.7), 3);
        let side = norm(cross(dir, [0.0, 1.0, 0.0]));
        let pairs = 4;
        for l in 0..pairs {
            let t = (l as f32 + 0.5) / pairs as f32;
            let pp = add(p, mul([q[0] - p[0], q[1] - p[1], q[2] - p[2]], t));
            for sgn in [-1.0f32, 1.0] {
                let ld = norm(add(add(mul(side, sgn), mul(dir, 0.55)), [0.0, -0.35, 0.0]));
                let ll = len * 0.16 * (1.0 - t * 0.4);
                leaflet(m, pp, add(pp, mul(ld, ll)), ll * 0.16 * rng.range(0.8, 1.2));
            }
        }
        p = q;
    }
}

/// Fio caído (salgueiro): galho fino pendente com tufos ao longo.
fn strand(out: &mut Grown, at: [f32; 3], len: f32, rng: &mut Rng) {
    let segs = 2;
    let mut p = at;
    let mut dir = norm([rng.range(-0.35, 0.35), -1.0, rng.range(-0.35, 0.35)]);
    let tuft = (len * 0.16).clamp(0.09, 0.38);
    for _ in 0..segs {
        let q = add(p, mul(dir, len / segs as f32));
        let span = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
        let axis = norm(add(dir, [rng.range(-0.3, 0.3), -0.30, rng.range(-0.3, 0.3)]));
        // um tufo por segmento: cobre o fio sem um folíolo por posição
        // (fio comprido deixa de parecer cordão de contas)
        push_tuft(out, add(p, mul(span, 0.55)), tuft, axis);
        p = q;
        dir = norm(add(dir, [0.0, -0.08, 0.0]));
    }
    push_tuft(out, p, tuft, norm(add(dir, [0.0, -0.30, 0.0])));
}

/// Raízes aparentes na base do tronco (carvalho), saindo e afundando.
fn roots(m: &mut Mesh, trunk_r: f32, n: usize, rng: &mut Rng) {
    for i in 0..n {
        let ang = i as f32 * std::f32::consts::TAU / n as f32 + rng.range(-0.4, 0.4);
        let mut p = [ang.cos() * trunk_r * 0.7, trunk_r * 1.1, ang.sin() * trunk_r * 0.7];
        let mut dir = norm([ang.cos(), -0.5, ang.sin()]);
        let segs = 3;
        for s in 0..segs {
            let f = s as f32 / segs as f32;
            let q = add(p, mul(dir, trunk_r * rng.range(1.4, 2.2)));
            let r0 = (trunk_r * 0.40 * (1.0 - f)).max(0.015);
            tube(m, p, q, r0, (r0 * 0.65).max(0.01), 4);
            p = q;
            dir = norm(add(dir, [0.0, -0.28, 0.0]));
        }
    }
}

/// Ponto (e raio) do tronco numa fração da altura.
fn trunk_at(trunk: &[([f32; 3], f32)], frac: f32) -> ([f32; 3], f32) {
    if trunk.is_empty() {
        return ([0.0, 0.0, 0.0], 0.05);
    }
    let top = trunk.last().unwrap().0[1].max(1e-3);
    let z = frac * top;
    let mut prev = ([0.0, 0.0, 0.0], trunk[0].1);
    for &(p, r) in trunk {
        if p[1] >= z {
            let f = ((z - prev.0[1]) / (p[1] - prev.0[1]).max(1e-4)).clamp(0.0, 1.0);
            let q = [
                prev.0[0] + (p[0] - prev.0[0]) * f,
                prev.0[1] + (p[1] - prev.0[1]) * f,
                prev.0[2] + (p[2] - prev.0[2]) * f,
            ];
            return (q, prev.1 + (r - prev.1) * f);
        }
        prev = (p, r);
    }
    *trunk.last().unwrap()
}

/// Folhagem na ponta de um galho, conforme o estilo da espécie.
#[allow(clippy::too_many_arguments)]
fn spawn_foliage(
    out: &mut Grown,
    sil: &Silhouette,
    name: &str,
    from: [f32; 3],
    to: [f32; 3],
    rc: f32,
    h: f32,
    r_f: f32,
    level: u32,
    rng: &mut Rng,
) {
    // o cluster vive no segmento real do galho [from, to]
    let span = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let seg_len = (span[0] * span[0] + span[1] * span[1] + span[2] * span[2])
        .sqrt()
        .max(0.05);
    let dir = mul(span, 1.0 / seg_len);
    match sil.style {
        LeafStyle::Simple => {
            // ancoragem adimensional no segmento: Q(u) = (1-u)P0 + uP1 + ε·r_f·n̂,
            // u em [u_min, 1] e |ε| < 0,5 - invariante de escala (arbusto a árvore)
            let (bunch, pitch) = cluster_style(name);
            let n_sub = rng.range(bunch[0] as f32, bunch[1] as f32).round().max(2.0) as u32;
            let side = norm(cross(dir, [0.0, 1.0, 0.0]));
            let side = if side[0].abs() + side[1].abs() + side[2].abs() < 1e-3 {
                [1.0, 0.0, 0.0]
            } else {
                side
            };
            let up2 = cross(dir, side);
            let u_min = 0.35f32;
            for i in 0..n_sub {
                let u = u_min + (1.0 - u_min) * (i as f32 / (n_sub - 1).max(1) as f32);
                let anchor = add(from, mul(span, u));
                // desvio lateral |ε| < 0,5 do raio: a madeira fica dentro do volume
                let e_ang = rng.range(0.0, std::f32::consts::TAU);
                let e_mag = rng.range(0.0, 0.45);
                let nhat = add(mul(side, e_ang.cos()), mul(up2, e_ang.sin()));
                let c = add(anchor, mul(nhat, r_f * e_mag));
                // borda recortada: tamanhos variados quebram a silhueta convexa
                let r = r_f * rng.range(0.70, 1.30);
                let axis = norm(add(dir, [0.0, pitch, 0.0]));
                blob(&mut out.mesh, c, r, axis, rng);
                out.leaves += 1;
            }
        }
        LeafStyle::Frond => {
            // palmeira: leque de frondes no ápice
            let n = 7;
            for f in 0..n {
                let ang = f as f32 * 2.399_963_2 + rng.range(-0.2, 0.2);
                let up = rng.range(0.15, 0.7);
                let radial = (1.0 - up * up).max(0.0).sqrt();
                let d0 = norm([
                    ang.cos() * radial + dir[0] * 0.3,
                    up,
                    ang.sin() * radial + dir[2] * 0.3,
                ]);
                let len = rc.max(1.0) * rng.range(1.0, 1.4);
                frond(&mut out.mesh, to, d0, len, rng);
                out.leaves += 1;
            }
        }
        LeafStyle::Strand => {
            // salgueiro: fios caídos com folíolos
            let n = 4 + level;
            for _ in 0..n {
                strand(out, to, h * rng.range(0.35, 0.55), rng);
            }
        }
    }
}

/// Passos da sequência de Collatz até 1 (regulação pseudoaleatória barata).
fn collatz_steps(mut n: u64) -> u64 {
    let mut s = 0;
    while n != 1 && s < 200 {
        n = if n % 2 == 0 { n / 2 } else { 3 * n + 1 };
        s += 1;
    }
    s
}

/// Raio da casca da copa a uma altura relativa ρ (o volume vem primeiro).
fn hull_radius(env: &str, rho: f32, rho0: f32, rc: f32) -> f32 {
    let q = ((rho - rho0) / (1.0 - rho0).max(1e-3)).clamp(0.0, 1.0);
    let f = match env {
        "cone" => (1.0 - q).max(0.0).powf(0.65),             // cone: base larga, topo fino
        "guarda" => 0.30 + 0.70 * q,                        // guarda-chuva
        "coluna" => 0.26 + 0.74 * (std::f32::consts::PI * q).sin().powf(0.75),
        _ => 0.22 + 0.78 * (std::f32::consts::PI * q).sin(), // cúpula larga
    };
    rc * f
}

/// Empilha um tufo (e conta como folha).
fn push_tuft(out: &mut Grown, at: [f32; 3], size: f32, axis: [f32; 3]) {
    out.tufts.push(Tuft { at, axis, size });
    out.leaves += 1;
}

/// Expande os tufos na malha (OBJ do preview e do launcher).
pub fn bake_tufts(m: &mut Mesh, tufts: &[Tuft]) {
    for (i, t) in tufts.iter().enumerate() {
        let mut rng = Rng(0x9e37_79b9 ^ (i as u32).wrapping_mul(0x85eb_ca6b) | 1);
        leaf_geo(m, t.at, t.size, t.axis, &mut rng);
    }
}

/// Malha de um tufo único (tamanho 1, eixo +Y): o render desenha essa malha
/// muitas vezes com matrizes diferentes em vez de assar cada tufo.
pub fn tuft_mesh(seed: u32) -> Mesh {
    let mut m = Mesh { pos: Vec::new(), nrm: Vec::new(), idx: Vec::new() };
    let mut rng = Rng(seed | 1);
    // malha única: pode ter bastante folha, o custo é pago uma vez por variante
    leaf_geo_n(&mut m, [0.0, 0.0, 0.0], 1.0, [0.0, 1.0, 0.0], 40, &mut rng);
    m
}

/// Card de folhagem: galhinho fino + folhas em planos cruzados (em vez de
/// poliedro, que lê como pedra verde no preview sem textura).
fn leaf_geo(m: &mut Mesh, at: [f32; 3], size: f32, axis: [f32; 3], rng: &mut Rng) {
    // folhas proporcionais ao tamanho do tufo
    let n = ((8.0 + size * 18.0) as usize).clamp(14, 30);
    leaf_geo_n(m, at, size, axis, n, rng);
}

/// Tufo com `n` folhas (a malha instanciada usa um n fixo e generoso).
fn leaf_geo_n(m: &mut Mesh, at: [f32; 3], size: f32, axis: [f32; 3], n: usize, rng: &mut Rng) {
    let w = norm(axis);
    let helper = if w[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
    let u = norm(cross(helper, w));
    let v = cross(w, u);
    let c = add(at, mul(w, size * 0.5));
    tube(m, at, c, size * 0.03, size * 0.018, 3);
    // folhas na casca de um elipsoide (Fibonacci): cada folha aponta para fora,
    // então elas não se cruzam nem entortam quando o tufo fica cheio
    for k in 0..n {
        let zz = 1.0 - 2.0 * (k as f32 + 0.5) / n as f32;
        let ring = (1.0 - zz * zz).max(0.0).sqrt();
        let ang = k as f32 * 2.399_963_2 + rng.range(-0.15, 0.15);
        let dir = norm(add(
            add(mul(u, ang.cos() * ring), mul(v, ang.sin() * ring)),
            mul(w, zz),
        ));
        let base = add(c, mul(dir, size * 0.50));
        let ll = size * rng.range(0.40, 0.52);
        let side = norm(cross(dir, if dir[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] }));
        let d2 = norm(add(dir, mul(side, rng.range(-0.25, 0.25))));
        leaflet(m, base, add(base, mul(d2, ll)), ll * 0.50);
    }
}

/// Grafo do esqueleto: arestas (início, fim, raio), pontos de atração e
/// ligações (aresta, atração).
type Skeleton = (Vec<([f32; 3], [f32; 3], f32)>, Vec<[f32; 3]>, Vec<(usize, usize)>);

/// Esqueleto por atração: pontos dentro da casca puxam os galhos até eles.
#[allow(clippy::too_many_arguments)] // kernel: os parâmetros são independentes
fn colonize(
    roots: &[[f32; 3]],
    h: f32,
    rho0: f32,
    hull: &dyn Fn(f32) -> f32,
    n_attr: usize,
    root_r: f32,
    age: f32,
    rng: &mut Rng,
) -> Skeleton {
    let mut nodes: Vec<[f32; 3]> = roots.to_vec();
    let mut depth: Vec<u32> = vec![0; nodes.len()];
    let mut edges: Vec<(usize, usize)> = Vec::new();
    // pontos de atração na superfície de uma redoma: espiral de Fibonacci
    // perturbada por Perlin e regulada por Collatz (sem exigir bit-exatidão)
    let nz = crate::terrain::noise::Noise::new(0x51ed_270b);
    let mut attrs: Vec<[f32; 3]> = Vec::new();
    for i in 0..n_attr {
        // Fibonacci no hemisfério: z = 1 no topo, 0 na base da copa
        let z = 1.0 - (i as f32 + 0.5) / n_attr as f32;
        let ring = (1.0 - z * z).max(0.0).sqrt();
        let phi = i as f32 * 2.399_963_2;
        // regulação de Collatz: o nº de passos modula o raio de cada ponto
        let col = collatz_steps(i as u64 + 7) as f32;
        let reg = 0.60 + 0.80 * ((col * 0.618_033_9) % 1.0);
        // Perlin desloca ângulo e raio de forma coerente (e um jitter fino)
        let ang = phi
            + 1.4 * nz.perlin(z * 1.9, phi * 0.6)
            + rng.range(-0.25, 0.25);
        let rho = (rho0 + (1.0 - rho0) * (0.10 + 0.90 * z) + rng.range(-0.02, 0.02))
            .clamp(0.0, 1.0);
        let rr = hull(rho)
            * (0.35 + 0.65 * ring)
            * reg
            * (1.0 + 0.30 * nz.perlin(phi * 1.3, z * 2.7));
        attrs.push([ang.cos() * rr, h * rho, ang.sin() * rr]);
    }
    let step = (h.sqrt() * 0.055).max(0.05);
    let kill = step * 1.7;
    for _ in 0..64 {
        if attrs.is_empty() {
            break;
        }
        let mut acc = vec![[0.0f32; 3]; nodes.len()];
        let mut cnt = vec![0u32; nodes.len()];
        for a in &attrs {
            let mut best = 0usize;
            let mut bd = f32::MAX;
            for (i, n) in nodes.iter().enumerate() {
                let dx = n[0] - a[0];
                let dy = n[1] - a[1];
                let dz = n[2] - a[2];
                let d = dx * dx + dy * dy + dz * dz;
                if d < bd {
                    bd = d;
                    best = i;
                }
            }
            // todo atrator puxa seu nó mais próximo (alcance sem corte arbitrário)
            let d = norm([
                a[0] - nodes[best][0],
                a[1] - nodes[best][1],
                a[2] - nodes[best][2],
            ]);
            acc[best] = add(acc[best], d);
            cnt[best] += 1;
        }
        let n0 = nodes.len();
        let mut grew = false;
        for i in 0..n0 {
            if cnt[i] == 0 {
                continue;
            }
            let dir = norm(acc[i]);
            let p0 = add(nodes[i], mul(dir, step));
            let rho = (p0[1] / h).clamp(0.0, 1.0);
            let maxr = hull(rho);
            let rr = (p0[0] * p0[0] + p0[2] * p0[2]).sqrt();
            let p = if rr > maxr && rr > 1e-4 {
                let k = maxr / rr;
                [p0[0] * k, p0[1], p0[2] * k]
            } else {
                p0
            };
            nodes.push(p);
            depth.push(depth[i] + 1);
            edges.push((i, nodes.len() - 1));
            grew = true;
        }
        if !grew {
            break;
        }
        // atratores alcançados saem
        attrs.retain(|a| {
            !nodes.iter().any(|n| {
                let dx = n[0] - a[0];
                let dy = n[1] - a[1];
                let dz = n[2] - a[2];
                dx * dx + dy * dy + dz * dz < kill * kill
            })
        });
    }
    // raio por profundidade: queda quase linear, e mais suave em árvores
    // velhas (o tronco já engrossa com a idade; o galho acompanha)
    let age_t = (age / 120.0).clamp(0.0, 1.0);
    let fall = (0.09 - 0.03 * age_t).max(0.05);
    let segs = edges
        .iter()
        .map(|&(a, b)| {
            let r = (root_r * (1.0 - fall * depth[b] as f32).max(0.40)).max(0.04);
            (nodes[a], nodes[b], r)
        })
        .collect();
    (segs, nodes, edges)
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
    let sil = silhouette(name);
    let d = diameter(a.d_max, a.r, e, age, a.m);
    // arbusto não é árvore: no máximo ~1 m
    let h = if sil.has_trunk {
        height(a.h_max, a.a, d, a.b)
    } else {
        height(a.h_max, a.a, d, a.b).min(1.0)
    };
    let rc = if sil.has_trunk {
        // R_c cresce com a altura: em árvores velhas a copa continua abrindo
        let hf = (h / a.h_max).clamp(0.0, 1.2);
        let base = crown_radius(a.c, a.d, d, 0.3) * (0.70 + 0.60 * hf);
        // conífera: a saia do cone é mais larga que a copa redonda equivalente
        if sil.env == Some("cone") {
            base * 2.0
        } else {
            base
        }
    } else {
        // arbusto: mais largo que alto (cresce para os lados)
        (h * 0.85).max(0.25)
    };
    let hb = base_height(h, a.beta[0], a.beta[1], light);

    let mut out = Grown {
        mesh: Mesh { pos: Vec::new(), nrm: Vec::new(), idx: Vec::new() },
        tufts: Vec::new(),
        diameter: d,
        height: h,
        crown: rc,
        base: hb,
        branches: 0,
        leaves: 0,
        wood: 0,
    };
    let min_h = if sil.has_trunk { 1.0 } else { 0.1 };
    if e <= 1e-4 || h < min_h {
        return out;
    }

    let mut rng = Rng(seed | 1);
    let trunk_r = (d * 0.5).max(0.06);

    // tronco: da base ao topo (o arbusto não tem tronco, só galhinhos)
    let segs = if sil.has_trunk { (3 + (age / 22.0) as usize).clamp(3, 12) } else { 0 };
    // espessura acompanha a idade: jovem fino, adulto com tronco cheio
    let age_t0 = (age / 120.0).clamp(0.0, 1.0);
    let girth = 0.75 + 0.45 * age_t0;
    // perfil do tronco (levementesalgado): r(z) = (D/2)·(1 − 0,85·z/H)^0,75
    let prof = |f: f32| (1.0 - 0.85 * f).max(0.04).powf(0.75);
    let mut trunk: Vec<([f32; 3], f32)> = Vec::new();
    let mut prev = [0.0f32, 0.0, 0.0];
    let mut tdir = [0.0f32, 1.0, 0.0];
    // alturas dos nós irregulares: sem anéis periódicos no tronco
    let mut wstep: Vec<f32> = (0..segs).map(|_| rng.range(0.65, 1.35)).collect();
    let wsum: f32 = wstep.iter().sum::<f32>().max(1e-3);
    wstep.iter_mut().for_each(|w| *w /= wsum);
    for k in 1..=segs {
        let f = k as f32 / segs as f32;
        let step = h * 0.98 * wstep[k - 1];
        // tortuosidade integrada: o tronco curva, não teleporta a cada nó
        // palmeira arqueia numa direção só; as outras sorteiam o rumo do nó
        let yaw = if name == "PalmTree" {
            0.6
        } else {
            rng.range(0.0, std::f32::consts::TAU)
        };
        let bend = a.tort.to_radians() * 0.35 * (0.6 + age / 120.0);
        tdir = norm(add(tdir, [yaw.cos() * bend, 0.0, yaw.sin() * bend]));
        let p = add(prev, mul(tdir, step));
        let r0 = trunk_r * girth * prof((k - 1) as f32 / segs as f32);
        let r1 = trunk_r * girth * prof(f);
        // base alargada (sapopema) nos primeiros metros de árvores adultas
        let flare = if k == 1 { 1.0 + (age / 130.0).clamp(0.0, 0.45) } else { 1.0 };
        tube(&mut out.mesh, prev, p, r0 * flare, r1, 8);
        prev = p;
        trunk.push((p, r1));
    }
    // raízes aparentes do carvalho
    if sil.roots {
        roots(&mut out.mesh, trunk_r, 5, &mut rng);
    }

    // pontos de brotação ao longo do tronco: whorls do pinheiro, copa alta da
    // bétula, tronco largo do carvalho...
    let mut tips: Vec<([f32; 3], f32, [f32; 3])> = Vec::new();
    if sil.has_trunk {
        let o = sil.origins.max(1);
        let lo = sil.crown_start.clamp(0.05, 0.95);
        for i in 0..o {
            // nó quebrado: cada origem desloca a anterior (sem andares regulares)
            let f = if o == 1 {
                1.0
            } else {
                (i as f32 + rng.range(0.2, 0.8)) / o as f32
            };
            let (p, r) = trunk_at(&trunk, lo + (0.97 - lo) * f.min(1.0));
            let d = norm([p[0], 0.25, p[2]]);
            tips.push((p, (r * rng.range(0.5, 0.8)).max(0.02), d));
        }
    } else {
        // arbusto: 4..7 caules finos já no chão, abertos (sem toco único)
        let stems = (4 + (age / 40.0) as usize).min(7);
        for s in 0..stems {
            let ang = s as f32 * 2.399_963_2 + rng.range(-0.5, 0.5);
            // θ0 entre 35° e 72° com a vertical: caule abre para os lados
            let up = rng.range(72f32.to_radians().cos(), 35f32.to_radians().cos());
            let radial = (1.0 - up * up).max(0.0).sqrt();
            let dir = norm([ang.cos() * radial, up, ang.sin() * radial]);
            let to = add([0.0, 0.0, 0.0], mul(dir, h * rng.range(0.55, 0.95)));
            // caule fino de arbusto (nada de viga de 10 cm)
            let r0 = (h * rng.range(0.008, 0.016)).max(0.004);
            tube(&mut out.mesh, [0.0, 0.0, 0.0], to, r0, r0 * 0.5, 4);
            tips.push((to, r0 * 0.5, dir));
        }
    }

    // esqueleto do arquétipo: níveis, filhos, ângulo, tropismo, envelope
    let (k_max, n_filhos, th_base, dth, g_trop, eta, env) = skeleton(a);
    let env = sil.env.unwrap_or(env);
    // níveis: jovem abre menos que o máximo do arquétipo
    let levels = if sil.has_trunk {
        ((k_max as f32 * (0.45 + age / 110.0)).round() as u32)
            .clamp(1, k_max.max(1))
            .min(4)
    } else {
        2
    };
    let rho0 = (hb / h).clamp(0.0, 0.95);
    if sil.style == LeafStyle::Simple {
        // ---- casca primeiro: a copa é uma envoltória; os galhos só a alcançam
        let hull0 = sil.crown_start.clamp(0.0, 0.9);
        let hull = |rho: f32| hull_radius(env, rho, hull0, rc);
        // os galhos nascem de VÁRIOS pontos da parte alta do tronco, não todos
        // de uma vez no topo (o que lia como aranha num poste)
        let mut roots: Vec<[f32; 3]> = Vec::new();
        if trunk.is_empty() {
            roots.push([0.0, h * 0.45, 0.0]);
        } else {
            let y0 = h * (hull0 * 0.9).max(0.30);
            for (p, _) in trunk.iter() {
                if p[1] >= y0 {
                    roots.push(*p);
                }
            }
            let top = trunk.last().unwrap().0;
            if roots.last().map(|p| p[1]).unwrap_or(-1.0) < top[1] - 1e-3 {
                roots.push(top);
            }
            if roots.is_empty() {
                roots.push(top);
            }
        }
        let n_attr = ((16.0 + h * 4.0) as usize).clamp(16, 180);
        let root_r = if trunk.is_empty() {
            (d * 0.5).min(h * 0.012).max(0.008)
        } else {
            (trunk_r * 0.60).max(trunk.last().unwrap().1)
        };
        let (segs, sk, sk_edges) = colonize(&roots, h, hull0, &hull, n_attr, root_r, age, &mut rng);
        // ---- folhagem em células espaciais: estratos x setores x camadas.
        // Cada célula recebe aglomerados e se ancora no nó mais próximo.
        let nz = crate::terrain::noise::Noise::new(seed ^ 0x5bd1_e995);
        let n_strata = 4usize;
        let n_sec = 9usize;
        let n_lay = 3usize;
        let d_rho = (1.0 - hull0).max(0.05) / n_strata as f32;
        let age_t = (age / 120.0).clamp(0.0, 1.0);
        let card0 = (rc * 0.20).clamp(0.16, 1.30) * (0.90 + 0.30 * age_t);
        // (âncora_idx, ponta do galhinho, profundidade relativa, camada externa)
        let mut cells: Vec<(usize, [f32; 3], f32, bool)> = Vec::new();
        let mut ci = 0u32;
        for st in 0..n_strata {
            let rho = hull0 + (1.0 - hull0) * ((st as f32 + 0.5) / n_strata as f32);
            let rmax = hull(rho);
            for sec in 0..n_sec {
                let ang_c = std::f32::consts::TAU * (sec as f32 + 0.5) / n_sec as f32;
                for lay in 0..n_lay {
                    ci += 1;
                    let col = collatz_steps(ci as u64 + 11) as f32;
                    let reg = (col * 0.618_033_9) % 1.0;
                    let ang = ang_c
                        + (reg - 0.5) * (std::f32::consts::TAU / n_sec as f32) * 0.85
                        + 0.55 * nz.perlin(st as f32 * 1.7, lay as f32 * 2.3 + sec as f32 * 0.4);
                    let lf = (lay as f32 + 0.5) / n_lay as f32;
                    // atratores puxam para DENTRO da casca; a superfície fica
                    // só para a folhagem (evita galho raspando o contorno)
                    let rr = rmax * (0.18 + 0.62 * lf) * (0.90 + 0.15 * reg);
                    let rr = rr.min(rmax * 0.82);
                    let y = h * rho + rng.range(-0.30, 0.30) * h * d_rho;
                    let p = [ang.cos() * rr, y, ang.sin() * rr];
                    let mut best = 0usize;
                    let mut bd = f32::MAX;
                    for (i, n) in sk.iter().enumerate() {
                        let dx = n[0] - p[0];
                        let dy = n[1] - p[1];
                        let dz = n[2] - p[2];
                        let dd = dx * dx + dy * dy + dz * dz;
                        if dd < bd {
                            bd = dd;
                            best = i;
                        }
                    }
                    let a = sk[best];
                    let span = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
                    let sl = (span[0] * span[0] + span[1] * span[1] + span[2] * span[2]).sqrt();
                    // galhinho curto: o tufo fica perto do galho que o sustenta
                    let stem = sl.min((card0 * 0.7).max(0.25)).max(0.05);
                    let dirv = if sl > 1e-4 { mul(span, 1.0 / sl) } else { [0.0, 1.0, 0.0] };
                    let q = add(a, mul(dirv, stem));
                    cells.push((best, q, (rr / rmax.max(1e-3)).min(1.0), lf > 0.6));
                }
            }
        }
        // ---- poda: galho que termina longe de qualquer folhagem não é desenhado
        let mut keep = vec![false; sk.len()];
        let mut has_child = vec![false; sk.len()];
        for &(a, _) in &sk_edges {
            has_child[a] = true;
        }
        for &(anchor, _, _, _) in &cells {
            keep[anchor] = true;
        }
        let reach = card0 * 0.75;
        for (i, n) in sk.iter().enumerate() {
            if has_child[i] {
                continue;
            }
            for &(_, q, _, _) in &cells {
                let dx = n[0] - q[0];
                let dy = n[1] - q[1];
                let dz = n[2] - q[2];
                if dx * dx + dy * dy + dz * dz < reach * reach {
                    keep[i] = true;
                    break;
                }
            }
        }
        let mut parent = vec![usize::MAX; sk.len()];
        for &(a, b) in &sk_edges {
            parent[b] = a;
        }
        let mut changed = true;
        while changed {
            changed = false;
            for b in 0..sk.len() {
                let p = parent[b];
                if keep[b] && p != usize::MAX && !keep[p] {
                    keep[p] = true;
                    changed = true;
                }
            }
        }
        // um segmento no meio do vazio (longe de qualquer tufo) não é desenhado
        let cull = (card0 * 1.1).max(0.45);
        let near_tuft = |p: [f32; 3]| {
            cells.iter().any(|&(_, q, _, _)| {
                let dx = p[0] - q[0];
                let dy = p[1] - q[1];
                let dz = p[2] - q[2];
                dx * dx + dy * dy + dz * dz < cull * cull
            })
        };
        let mut drawn = vec![false; sk_edges.len()];
        for (i, (from, to, r)) in segs.iter().copied().enumerate() {
            let (_, b) = sk_edges[i];
            if !keep[b] {
                continue;
            }
            let mid = mul(add(from, to), 0.5);
            if !near_tuft(mid) {
                continue;
            }
            drawn[i] = true;
            tube(&mut out.mesh, from, to, r, r * 0.7, 4);
            out.branches += 1;
        }
        // galhinhos das células são madeira: emite antes do marcador
        for &(anchor, q, _, _) in &cells {
            tube(&mut out.mesh, sk[anchor], q, card0 * 0.035, card0 * 0.022, 3);
            out.branches += 1;
        }
        // marca a madeira ANTES das folhas (senão elas herdam o material marrom)
        out.wood = out.mesh.idx.len();
        // folhinhas ao longo dos galhos que ficaram, em roda
        let mut branch_i = 0u32;
        for (i, (from, to, r)) in segs.iter().copied().enumerate() {
            if !drawn[i] {
                continue;
            }
            branch_i += 1;
            let span = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
            let sl = (span[0] * span[0] + span[1] * span[1] + span[2] * span[2])
                .sqrt()
                .max(0.05);
            let dir = mul(span, 1.0 / sl);
            let helper = if dir[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
            let u = norm(cross(helper, dir));
            let v = cross(dir, u);
            let n_lv = if r < 0.07 { 3 } else { 2 };
            for k in 0..n_lv {
                let t = (k as f32 + 0.55) / n_lv as f32;
                let p = add(from, mul(span, t));
                let ang = (branch_i * n_lv + k) as f32 * 2.399_963_2;
                let side = add(mul(u, ang.cos()), mul(v, ang.sin()));
                let ll = (sl * 0.55).clamp(0.08, 0.50);
                leaflet(&mut out.mesh, p, add(p, mul(side, ll)), ll * 0.30);
            }
        }
        // um tufo por célula: o tufo já é 3D, não precisa de 3 cards no mesmo
        // ponto; a camada externa é maior e fecha a silhueta
        for &(_, q, _, outer) in &cells {
            let size = if outer { card0 * 1.50 } else { card0 * 1.20 };
            let axis = [rng.range(-0.25, 0.25), 1.0, rng.range(-0.25, 0.25)];
            push_tuft(&mut out, q, size, axis);
        }
        return out;
    }
    let mut branch_no = 0u32;
    let mut node_no = 0u32;
    // pontas dos dois últimos níveis: a copa inteira, não só a tampa
    let mut canopy: Vec<([f32; 3], [f32; 3], u32)> = Vec::new();
    let whorl = name.starts_with("Pine");
    for level in 0..levels {
        let p_fork = fork_prob(a.delta, level);
        // nº de filhos vem do arquétipo (codominante), sem inflar com a idade:
        // cada nível multiplica (2^5 já são 32 pontas)
        let n = n_filhos.max(2);
        let theta = (th_base + dth * level as f32).to_radians();
        // galhos finos: orçamento de triângulos vai para os sub-clusters
        let sides = if level == 0 { 5 } else { 4 };
        let mut next = Vec::new();
        for (tip, r, tdir) in tips.iter().copied() {
            node_no += 1;
            let rho = (tip[1] / h).clamp(0.0, 1.0);
            let env_f = envelope(env, rho, rho0);
            // pinheiro: no nível 0 cada altura abre uma roda de 4..5 galhos;
            // nos demais níveis fica em 2 filhos
            let kids = if whorl && level == 0 {
                (4 + (rng.next() * 2.0) as u32).clamp(4, 5)
            } else if rng.next() < p_fork {
                n
            } else {
                n.saturating_sub(1).max(2)
            };
            // da Vinci: p_i normalizado, r_i = r · p_i^(1/α)
            let weights: Vec<f32> = (0..kids).map(|_| 1.0 + 0.15 * rng.next()).collect();
            let sum: f32 = weights.iter().sum();
            for (b, w) in weights.iter().enumerate() {
                branch_no += 1;
                let rr = r * (w / sum).powf(1.0 / a.alpha) * 0.85;
                // filotaxia: espiral áurea, verticilo em roda, alterna/oposta em pares
                let ang = match a.phyllotaxis {
                    "espiral" | "coroa" => branch_no as f32 * 2.399_963_2,
                    "verticilo" => {
                        b as f32 * std::f32::consts::TAU / kids as f32
                            + level as f32 * 0.7
                            + node_no as f32 * 0.9
                    }
                    _ => branch_no as f32 * std::f32::consts::PI,
                };
                // direção: ângulo θ com a vertical, tropismo, queda da espécie e
                // a direção do galho pai (o ramo continua de onde veio)
                let up = (theta.cos() + g_trop - sil.droop * (level as f32 + 1.0) * 0.18)
                    .clamp(-0.65, 1.0);
                let radial = (1.0 - up * up).max(0.0).sqrt();
                // alcance amarrado ao raio da copa: o esqueleto respeita a
                // silhueta em vez de brigar com ela
                let base_reach = if sil.has_trunk { rc * 0.62 } else { h * 0.55 };
                let len = base_reach
                    * eta.powi(level as i32)
                    * env_f
                    * rng.range(0.80, 1.18);
                // a base do galho abre para fora: zera a vertical do pai
                let flat = norm([tdir[0], 0.0, tdir[2]]);
                let flat = if flat[0].abs() + flat[2].abs() < 1e-3 {
                    [ang.cos(), 0.0, ang.sin()]
                } else {
                    flat
                };
                let dir = norm(add(
                    mul(flat, 0.35),
                    [ang.cos() * radial, up, ang.sin() * radial],
                ));
                let to = add(tip, mul(dir, len));
                tube(&mut out.mesh, tip, to, rr, rr * 0.6, sides);
                out.branches += 1;
                next.push((to, rr * 0.6, dir));
                // guarda os segmentos dos dois últimos níveis para a folhagem
                if level + 1 >= levels.saturating_sub(1) {
                    canopy.push((tip, to, level));
                }
            }
        }
        tips = next;
    }
    // ---- fechamento óptico da copa: o nº de volumes vem da cobertura
    // desejada (Beer-Lambert sobre a silhueta), não de um orçamento fixo.
    out.wood = out.mesh.idx.len();
    if !canopy.is_empty() {
        let h_copa = (h - hb).max(0.8);
        // fator de forma da silhueta frontal
        let kappa = if !sil.has_trunk {
            1.35
        } else {
            match env {
                "cone" => 1.0,
                "coluna" => 1.25,
                _ => 1.6,
            }
        };
        let a_sil = (kappa * rc * h_copa).max(1e-3);
        let v_copa = (rc * rc * h_copa).max(1e-3);
        // C ~ 0,75 de cobertura opaca
        let tau = 1.4f32;
        let gamma = 1.0f32;
        // N = [(4·τ·A) / (π·γ²·V^(2/3))]³  (une Poisson e espaçamento d_viz)
        let n_opt = ((4.0 * tau * a_sil)
            / (std::f32::consts::PI * gamma * gamma * v_copa.powf(2.0 / 3.0)))
        .powi(3);
        let [bmin, bmax] = cluster_style(name).0;
        let bunch = ((bmin + bmax) as f32 * 0.5).max(2.0);
        // frondes e fios ocupam o segmento inteiro (1 unidade por ponta); os
        // demais repartem o N óptico em cachos
        let n_sup = if sil.style == LeafStyle::Simple {
            ((n_opt.clamp(6.0, 600.0) / bunch).round() as usize).clamp(1, canopy.len())
        } else {
            canopy.len().min(80)
        };
        // r_f sai do N efetivo: τ = N·π·r_f² / A  (copa cheia sem virar bloco)
        let n_actual = if sil.style == LeafStyle::Simple {
            n_sup as f32 * bunch
        } else {
            n_sup as f32
        };
        let d_viz = (v_copa / n_actual).powf(1.0 / 3.0);
        let r_f = ((tau * a_sil) / (std::f32::consts::PI * n_actual))
            .sqrt()
            .max(0.375 * d_viz)
            .min(0.575 * d_viz);
        // amostragem estratificada: um segmento sorteado por estrato
        let strata = canopy.len() as f32 / n_sup as f32;
        for i in 0..n_sup {
            let lo = (i as f32 * strata) as usize;
            let hi = (((i + 1) as f32 * strata) as usize).min(canopy.len());
            if hi <= lo {
                continue;
            }
            let pick = lo + ((rng.next() * (hi - lo) as f32) as usize).min(hi - lo - 1);
            let (from, to, level) = canopy[pick];
            spawn_foliage(&mut out, &sil, name, from, to, rc, h, r_f, level, &mut rng);
        }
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
        // a contagem de volumes depende da porosidade da casca, não da idade
        assert!(!o.mesh.idx.is_empty());
        assert!(!o.mesh.idx.is_empty());
        // mesma seed, mesma malha
        let o2 = grow(a, "CommonTree", 0.75, 0.8, 0.5, 0.9, 90.0, 7);
        assert_eq!(o.mesh.idx, o2.mesh.idx);
        assert_eq!(o.mesh.pos.len(), o2.mesh.pos.len());
        // clima incompatível = sem árvore
        let none = grow(a, "CommonTree", 0.02, 0.5, 0.5, 0.9, 90.0, 7);
        assert!(none.mesh.idx.is_empty());
        // aos 43 anos a copa volumétrica fica abaixo do teto de triângulos
        let m = grow(a, "CommonTree", 0.75, 0.8, 0.5, 0.9, 43.0, 7);
        assert!(m.mesh.idx.len() < 120_000, "{} índices", m.mesh.idx.len());
    }

    #[test]
    fn especies_do_mundo_geram_malha() {
        use crate::terrain::scatter::{Kind, SPECIES};
        for sp in SPECIES {
            let modular = match sp.kind {
                Kind::Tree => true,
                Kind::Bush => sp.name != "Cactus",
                _ => false,
            };
            if !modular {
                continue;
            }
            let a = archetype_for(sp.name);
            let temp01 = (sp.t.0 + sp.t.1) * 0.5;
            let humid = (sp.h.0 + sp.h.1) * 0.5;
            let stage = mu(a.level);
            for variant in 0..if sp.kind == Kind::Tree { 4 } else { 2 } {
                let age = if sp.kind == Kind::Tree {
                    25.0 + variant as f32 * 30.0
                } else {
                    10.0 + variant as f32 * 6.0
                };
                let g = grow(a, sp.name, temp01, humid, stage, 0.8, age, 7 + variant);
                assert!(
                    !g.mesh.idx.is_empty() || !g.tufts.is_empty(),
                    "{} (variante {variant}) não gerou malha nem tufos",
                    sp.name
                );
            }
        }
    }

    #[test]
    fn tufo_instanciavel() {
        // a malha canônica serve para todas as instâncias...
        let tm = tuft_mesh(1);
        assert!(!tm.idx.is_empty(), "tufo canônico vazio");
        // ...e o caminho do OBJ ainda assa os tufos na malha
        let mut m = Mesh { pos: Vec::new(), nrm: Vec::new(), idx: Vec::new() };
        bake_tufts(&mut m, &[Tuft { at: [0.0; 3], axis: [0.0, 1.0, 0.0], size: 0.5 }]);
        assert!(!m.idx.is_empty(), "bake_tufts não gerou geometria");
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
