//! Todos os ajustes do gerador em runtime, num lugar só.
//!
//! `Tuning::default()` tem os valores calibrados; o launcher (ou `--set
//! chave=valor`) sobrescreve qualquer campo. `specs()` descreve os parâmetros
//! para a interface, e `fingerprint()` entra na chave do cache, então mudar
//! qualquer valor invalida o cache sozinho.
//!
//! O acesso é global e estável: `tun().flex_d` etc. `replace` troca a
//! configuração em uso (o app Android aplica o editor e regera o mundo).

use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::OnceLock;

use super::noise::Fbm;

/// Um parâmetro ajustável, como o launcher o vê.
pub struct Spec {
    /// Chave usada em `--set chave=valor`.
    pub key: &'static str,
    /// Grupo na interface do launcher.
    pub group: &'static str,
    /// Tipo do valor (`f32`, `u32`, `usize`...).
    pub kind: &'static str,
}

/// Todos os parâmetros ajustáveis do gerador.
#[derive(Clone)]
pub struct Tuning {
    /// área mínima de drenagem para uma célula virar rio, como FRAÇÃO da área do
    /// mundo (0,0143 ≈ 12 km² num mundo de 29 km). Assim um mundo de 12 km tem a
    /// mesma densidade relativa de rios que um de 29 km — nada de limiar fixo
    /// calibrado para um tamanho só.
    pub river_min_frac: f32,
    /// só existe rio se a bacia a montante alcança pelo menos esta altitude (m):
    /// rios nascem nas partes altas e descem, planícies isoladas ficam sem rio
    pub river_src_h: f32,
    /// alcance da ligação lago→rio, como FRAÇÃO do lado do mundo: vale igual para
    /// mundos de 12 km e de 29 km (independe da resolução da grade)
    pub river_link_frac: f32,
    /// desnível máximo do divisor que aceitamos escavar para ligar um lago ao rio
    pub river_link_cut: f32,
    /// rigidez flexural D = E Te³ / (12 (1-ν²)) [N m]; com Δρ≈520 e g≈9.81 dá
    /// comprimento de flexura α = (4D/Δρg)^¼ ≈ 20 km
    pub flex_d: f32,
    /// Δρ entre manto e crosta [kg/m³]
    pub flex_drho: f32,
    /// Gravidade [m/s²].
    pub grav: f32,
    /// grade grossa onde a equação de Euler-Bernoulli é resolvida no domínio de Fourier
    pub flex_grid: usize,
    /// conversão da carga tectônica (m de relevo) para deflexão (m)
    pub flex_gain: f32,
    /// dz/dt = U(x,y) - k·z : decaimento k e número de passos
    pub uplift_k: f32,
    /// Passos do soerguimento tectônico.
    pub uplift_steps: u32,
    /// Ganho do soerguimento aplicado à flexura.
    pub uplift_gain: f32,
    /// falhas: deslocamento em degrau + ruído 1D e domain warp severo
    pub fault_count: usize,
    /// Meia-largura do degrau da falha (células).
    pub fault_w_cells: f32,
    /// Meia-largura da faixa de perturbação da falha (m).
    pub fault_band_m: f32,
    /// Amplitude do domain warp severo nas falhas (m).
    pub fault_warp_m: f32,
    /// Stream Power Law: E = K A^m S^n (A em km², S em m/m)
    pub spl_k: f32,
    /// Expoente da área no stream power (m).
    pub spl_m: f32,
    /// Expoente da inclinação no stream power (n).
    pub spl_n: f32,
    /// Iterações do stream power.
    pub spl_iters: u32,
    /// difusão não-linear: D = D0 + Ds·smoothstep(ângulo de repouso, ...)
    pub diff_iters: u32,
    /// capacidade de transporte C = max(-Δh, ε)·v·w·Kc
    pub kc: f32,
    /// Inclinação mínima nos denominadores (evita divisão por zero).
    pub eps_slope: f32,
    /// largura do pincel da erosão hidráulica (m)
    pub brush_m: f32,
    /// D-Infinity: peso wi = Si^p / ΣSj^p
    pub dinf_p: f32,
    /// Manning: v = R^(2/3) S^(1/2) / n
    pub manning_n: f32,
    /// fator de escala vertical (exagero de relevo) para a profundidade de Manning
    pub depth_scale: f32,
    /// largura W = W_COEFF · Q^0.5 (Q em m³/s)
    pub w_coeff: f32,
    /// pincel de escavação do rio: sigma em células = (largura/célula) × RIVER_BRUSH.
    /// Pincel largo = margens suaves (mais barra de areia, menos paredão).
    pub river_brush: f32,
    /// sigma mínimo em células (rios pequenos)
    pub river_brush_min: f32,
    /// chuva efetiva [mm/ano] usada no acúmulo
    pub rain_mm_yr: f32,
    /// Lei de Hack: L = HACK_C · A^HACK_H (A em km², L em km)
    pub hack_h: f32,
    /// Coeficiente da lei de Hack (comprimento do canal).
    pub hack_c: f32,
    /// gradiente adiabático 6,5 °C/km, expresso em temperatura normalizada (0..1)
    pub lapse_c_m: f32,
    /// Faixa de temperatura (°C) que mapeia para 0..1.
    pub t_span_c: f32,
    /// vento predominante (direção de onde vem a umidade) e balanço q = E - P
    pub wind_x: f32,
    /// Componente Z do vento predominante.
    pub wind_z: f32,
    /// Fator de precipitação orográfica.
    pub oro_p: f32,
    /// Fração de umidade evaporada a barlavento.
    pub oro_evap: f32,
    /// Conversão da precipitação em umidade local.
    pub oro_humid: f32,
    /// expoente de Hurst H: gain = lacunarity^-H
    /// H≈0.8 montanhas suaves, H=0.5 gaussiano, H<0.5 muito rugoso
    pub h_gain_base: f32,
    /// Ganho de Hurst das montanhas.
    pub h_gain_mtn: f32,
    /// Ganho de Hurst do domain warp.
    pub h_gain_warp: f32,
    /// Ganho de Hurst do detalhe fino.
    pub h_gain_detail: f32,
    /// Ganho de Hurst das colinas.
    pub h_gain_hill: f32,
    /// células entre amostras de natureza/animais
    pub scatter_stride: usize,
    /// densidade base de vegetação por amostra
    pub scatter_veg: f32,
    /// densidade base de animais por amostra
    pub scatter_animal: f32,
    /// escala (m) das manchas de vegetação
    pub scatter_grove: f32,
    /// multiplicador global do tamanho dos props (1 = altura real da espécie)
    pub scatter_size: f32,
    /// Escala do disco de continente.
    pub disc_scale: f32,
    /// Amplitude do ruído que deforma a costa.
    pub coast_wobble: f32,
    /// Distância normalizada onde o continente já está todo dentro (smoothstep).
    pub coast_in: f32,
    /// Distância normalizada da borda, onde começa a transição para fora.
    pub coast_out: f32,
    /// Altura mínima do aro perto da borda.
    pub rim_min: f32,
    /// Altura do terreno fora da forma do mundo.
    pub outside_h: f32,
    /// Altura abaixo da qual o terreno é planície (critério de lago).
    pub plain_h: f32,
    /// Altura acima da qual um lago conta como alpino.
    pub lake_alpine_h: f32,
    /// Fração de lagos de planície mantidos (os demais viram planície).
    pub lake_plain_keep: f32,
    /// menor comprimento de onda de relevo = DETAIL_CELLS células (Nyquist)
    pub detail_cells: f32,
    /// critérios de lago em m² (independem da resolução da grade)
    pub lake_min_m2: f32,
    /// profundidade máxima (m) para uma bacia virar lago em vez de planície
    pub lake_max_depth: f32,
    /// Área máxima de um lago alpino (m²).
    pub lake_max_alpine_m2: f32,
    /// Área máxima de um lago de planície (m²).
    pub lake_max_plain_m2: f32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            river_min_frac: 0.0143,
            river_src_h: 300.0,
            river_link_frac: 0.13,
            river_link_cut: 110.0,
            flex_d: 3.4e21,
            flex_drho: 520.0,
            grav: 9.81,
            flex_grid: 128,
            flex_gain: 0.045,
            uplift_k: 0.30,
            uplift_steps: 16,
            uplift_gain: 210.0,
            fault_count: 8,
            fault_w_cells: 1.8,
            fault_band_m: 3_600.0,
            fault_warp_m: 180.0,
            spl_k: 5.0,
            spl_m: 0.5,
            spl_n: 1.0,
            spl_iters: 6,
            diff_iters: 6,
            kc: 5.0,
            eps_slope: 0.004,
            brush_m: 70.0,
            dinf_p: 1.4,
            manning_n: 0.035,
            depth_scale: 56.0,
            w_coeff: 52.0,
            river_brush: 0.8,
            river_brush_min: 1.8,
            rain_mm_yr: 900.0,
            hack_h: 0.6,
            hack_c: 1.7,
            lapse_c_m: 0.0065,
            t_span_c: 40.0,
            wind_x: 0.86,
            wind_z: 0.51,
            oro_p: 1.6,
            oro_evap: 0.04,
            oro_humid: 0.55,
            h_gain_base: 0.637,
            h_gain_mtn: 0.574,
            h_gain_warp: 0.707,
            h_gain_detail: 0.732,
            h_gain_hill: 0.680,
            scatter_stride: 2,
            scatter_veg: 0.95,
            scatter_animal: 0.045,
            scatter_grove: 420.0,
            scatter_size: 1.0,
            disc_scale: 0.97,
            coast_wobble: 0.05,
            coast_in: 0.93,
            coast_out: 0.99,
            rim_min: 14.0,
            outside_h: 6.0,
            plain_h: 150.0,
            lake_alpine_h: 120.0,
            lake_plain_keep: 0.50,
            detail_cells: 3.0,
            lake_min_m2: 18_000.0,
            lake_max_depth: 70.0,
            lake_max_alpine_m2: 3_500_000.0,
            lake_max_plain_m2: 2_200_000.0,
        }
    }
}

impl Tuning {
    /// valor atual de um parâmetro, como texto
    pub fn get(&self, k: &str) -> Option<String> {
        Some(match k {
            "river_min_frac" => self.river_min_frac.to_string(),
            "river_src_h" => self.river_src_h.to_string(),
            "river_link_frac" => self.river_link_frac.to_string(),
            "river_link_cut" => self.river_link_cut.to_string(),
            "flex_d" => self.flex_d.to_string(),
            "flex_drho" => self.flex_drho.to_string(),
            "grav" => self.grav.to_string(),
            "flex_grid" => self.flex_grid.to_string(),
            "flex_gain" => self.flex_gain.to_string(),
            "uplift_k" => self.uplift_k.to_string(),
            "uplift_steps" => self.uplift_steps.to_string(),
            "uplift_gain" => self.uplift_gain.to_string(),
            "fault_count" => self.fault_count.to_string(),
            "fault_w_cells" => self.fault_w_cells.to_string(),
            "fault_band_m" => self.fault_band_m.to_string(),
            "fault_warp_m" => self.fault_warp_m.to_string(),
            "spl_k" => self.spl_k.to_string(),
            "spl_m" => self.spl_m.to_string(),
            "spl_n" => self.spl_n.to_string(),
            "spl_iters" => self.spl_iters.to_string(),
            "diff_iters" => self.diff_iters.to_string(),
            "kc" => self.kc.to_string(),
            "eps_slope" => self.eps_slope.to_string(),
            "brush_m" => self.brush_m.to_string(),
            "dinf_p" => self.dinf_p.to_string(),
            "manning_n" => self.manning_n.to_string(),
            "depth_scale" => self.depth_scale.to_string(),
            "w_coeff" => self.w_coeff.to_string(),
            "river_brush" => self.river_brush.to_string(),
            "river_brush_min" => self.river_brush_min.to_string(),
            "rain_mm_yr" => self.rain_mm_yr.to_string(),
            "hack_h" => self.hack_h.to_string(),
            "hack_c" => self.hack_c.to_string(),
            "lapse_c_m" => self.lapse_c_m.to_string(),
            "t_span_c" => self.t_span_c.to_string(),
            "wind_x" => self.wind_x.to_string(),
            "wind_z" => self.wind_z.to_string(),
            "oro_p" => self.oro_p.to_string(),
            "oro_evap" => self.oro_evap.to_string(),
            "oro_humid" => self.oro_humid.to_string(),
            "h_gain_base" => self.h_gain_base.to_string(),
            "h_gain_mtn" => self.h_gain_mtn.to_string(),
            "h_gain_warp" => self.h_gain_warp.to_string(),
            "h_gain_detail" => self.h_gain_detail.to_string(),
            "h_gain_hill" => self.h_gain_hill.to_string(),
            "scatter_stride" => self.scatter_stride.to_string(),
            "scatter_veg" => self.scatter_veg.to_string(),
            "scatter_animal" => self.scatter_animal.to_string(),
            "scatter_grove" => self.scatter_grove.to_string(),
            "scatter_size" => self.scatter_size.to_string(),
            "disc_scale" => self.disc_scale.to_string(),
            "coast_wobble" => self.coast_wobble.to_string(),
            "coast_in" => self.coast_in.to_string(),
            "coast_out" => self.coast_out.to_string(),
            "rim_min" => self.rim_min.to_string(),
            "outside_h" => self.outside_h.to_string(),
            "plain_h" => self.plain_h.to_string(),
            "lake_alpine_h" => self.lake_alpine_h.to_string(),
            "lake_plain_keep" => self.lake_plain_keep.to_string(),
            "detail_cells" => self.detail_cells.to_string(),
            "lake_min_m2" => self.lake_min_m2.to_string(),
            "lake_max_depth" => self.lake_max_depth.to_string(),
            "lake_max_alpine_m2" => self.lake_max_alpine_m2.to_string(),
            "lake_max_plain_m2" => self.lake_max_plain_m2.to_string(),
            _ => return None,
        })
    }

    /// aplica `chave=valor`; erro se a chave não existe ou o valor não converte
    pub fn set(&mut self, k: &str, v: &str) -> Result<(), String> {
        match k {
            "river_min_frac" => self.river_min_frac = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "river_src_h" => self.river_src_h = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "river_link_frac" => self.river_link_frac = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "river_link_cut" => self.river_link_cut = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "flex_d" => self.flex_d = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "flex_drho" => self.flex_drho = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "grav" => self.grav = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "flex_grid" => self.flex_grid = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "flex_gain" => self.flex_gain = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "uplift_k" => self.uplift_k = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "uplift_steps" => self.uplift_steps = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "uplift_gain" => self.uplift_gain = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "fault_count" => self.fault_count = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "fault_w_cells" => self.fault_w_cells = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "fault_band_m" => self.fault_band_m = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "fault_warp_m" => self.fault_warp_m = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "spl_k" => self.spl_k = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "spl_m" => self.spl_m = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "spl_n" => self.spl_n = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "spl_iters" => self.spl_iters = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "diff_iters" => self.diff_iters = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "kc" => self.kc = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "eps_slope" => self.eps_slope = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "brush_m" => self.brush_m = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "dinf_p" => self.dinf_p = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "manning_n" => self.manning_n = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "depth_scale" => self.depth_scale = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "w_coeff" => self.w_coeff = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "river_brush" => self.river_brush = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "river_brush_min" => self.river_brush_min = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "rain_mm_yr" => self.rain_mm_yr = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "hack_h" => self.hack_h = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "hack_c" => self.hack_c = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "lapse_c_m" => self.lapse_c_m = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "t_span_c" => self.t_span_c = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "wind_x" => self.wind_x = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "wind_z" => self.wind_z = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "oro_p" => self.oro_p = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "oro_evap" => self.oro_evap = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "oro_humid" => self.oro_humid = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "h_gain_base" => self.h_gain_base = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "h_gain_mtn" => self.h_gain_mtn = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "h_gain_warp" => self.h_gain_warp = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "h_gain_detail" => self.h_gain_detail = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "h_gain_hill" => self.h_gain_hill = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "scatter_stride" => self.scatter_stride = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "scatter_veg" => self.scatter_veg = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "scatter_animal" => self.scatter_animal = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "scatter_grove" => self.scatter_grove = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "scatter_size" => self.scatter_size = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "disc_scale" => self.disc_scale = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "coast_wobble" => self.coast_wobble = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "coast_in" => self.coast_in = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "coast_out" => self.coast_out = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "rim_min" => self.rim_min = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "outside_h" => self.outside_h = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "plain_h" => self.plain_h = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "lake_alpine_h" => self.lake_alpine_h = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "lake_plain_keep" => self.lake_plain_keep = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "detail_cells" => self.detail_cells = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "lake_min_m2" => self.lake_min_m2 = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "lake_max_depth" => self.lake_max_depth = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "lake_max_alpine_m2" => self.lake_max_alpine_m2 = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            "lake_max_plain_m2" => self.lake_max_plain_m2 = v.parse().map_err(|_| format!("{v} não é um número para {k}"))?,
            _ => return Err(format!("parâmetro desconhecido: {k}")),
        }
        Ok(())
    }

    /// impressão digital estável (entra na chave do cache)
    pub fn fingerprint(&self) -> u64 {
        fn fnv(mut h: u64, b: &[u8]) -> u64 {
            for &x in b {
                h ^= x as u64;
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
            h
        }
        let mut h = 0xcbf2_9ce4_8422_2325;
        h = fnv(h, &self.river_min_frac.to_bits().to_le_bytes());
        h = fnv(h, &self.river_src_h.to_bits().to_le_bytes());
        h = fnv(h, &self.river_link_frac.to_bits().to_le_bytes());
        h = fnv(h, &self.river_link_cut.to_bits().to_le_bytes());
        h = fnv(h, &self.flex_d.to_bits().to_le_bytes());
        h = fnv(h, &self.flex_drho.to_bits().to_le_bytes());
        h = fnv(h, &self.grav.to_bits().to_le_bytes());
        h = fnv(h, &(self.flex_grid as u64).to_le_bytes());
        h = fnv(h, &self.flex_gain.to_bits().to_le_bytes());
        h = fnv(h, &self.uplift_k.to_bits().to_le_bytes());
        h = fnv(h, &(self.uplift_steps as u64).to_le_bytes());
        h = fnv(h, &self.uplift_gain.to_bits().to_le_bytes());
        h = fnv(h, &(self.fault_count as u64).to_le_bytes());
        h = fnv(h, &self.fault_w_cells.to_bits().to_le_bytes());
        h = fnv(h, &self.fault_band_m.to_bits().to_le_bytes());
        h = fnv(h, &self.fault_warp_m.to_bits().to_le_bytes());
        h = fnv(h, &self.spl_k.to_bits().to_le_bytes());
        h = fnv(h, &self.spl_m.to_bits().to_le_bytes());
        h = fnv(h, &self.spl_n.to_bits().to_le_bytes());
        h = fnv(h, &(self.spl_iters as u64).to_le_bytes());
        h = fnv(h, &(self.diff_iters as u64).to_le_bytes());
        h = fnv(h, &self.kc.to_bits().to_le_bytes());
        h = fnv(h, &self.eps_slope.to_bits().to_le_bytes());
        h = fnv(h, &self.brush_m.to_bits().to_le_bytes());
        h = fnv(h, &self.dinf_p.to_bits().to_le_bytes());
        h = fnv(h, &self.manning_n.to_bits().to_le_bytes());
        h = fnv(h, &self.depth_scale.to_bits().to_le_bytes());
        h = fnv(h, &self.w_coeff.to_bits().to_le_bytes());
        h = fnv(h, &self.river_brush.to_bits().to_le_bytes());
        h = fnv(h, &self.river_brush_min.to_bits().to_le_bytes());
        h = fnv(h, &self.rain_mm_yr.to_bits().to_le_bytes());
        h = fnv(h, &self.hack_h.to_bits().to_le_bytes());
        h = fnv(h, &self.hack_c.to_bits().to_le_bytes());
        h = fnv(h, &self.lapse_c_m.to_bits().to_le_bytes());
        h = fnv(h, &self.t_span_c.to_bits().to_le_bytes());
        h = fnv(h, &self.wind_x.to_bits().to_le_bytes());
        h = fnv(h, &self.wind_z.to_bits().to_le_bytes());
        h = fnv(h, &self.oro_p.to_bits().to_le_bytes());
        h = fnv(h, &self.oro_evap.to_bits().to_le_bytes());
        h = fnv(h, &self.oro_humid.to_bits().to_le_bytes());
        h = fnv(h, &self.h_gain_base.to_bits().to_le_bytes());
        h = fnv(h, &self.h_gain_mtn.to_bits().to_le_bytes());
        h = fnv(h, &self.h_gain_warp.to_bits().to_le_bytes());
        h = fnv(h, &self.h_gain_detail.to_bits().to_le_bytes());
        h = fnv(h, &self.h_gain_hill.to_bits().to_le_bytes());
        h = fnv(h, &(self.scatter_stride as u64).to_le_bytes());
        h = fnv(h, &self.scatter_veg.to_bits().to_le_bytes());
        h = fnv(h, &self.scatter_animal.to_bits().to_le_bytes());
        h = fnv(h, &self.scatter_grove.to_bits().to_le_bytes());
        h = fnv(h, &self.scatter_size.to_bits().to_le_bytes());
        h = fnv(h, &self.disc_scale.to_bits().to_le_bytes());
        h = fnv(h, &self.coast_wobble.to_bits().to_le_bytes());
        h = fnv(h, &self.coast_in.to_bits().to_le_bytes());
        h = fnv(h, &self.coast_out.to_bits().to_le_bytes());
        h = fnv(h, &self.rim_min.to_bits().to_le_bytes());
        h = fnv(h, &self.outside_h.to_bits().to_le_bytes());
        h = fnv(h, &self.plain_h.to_bits().to_le_bytes());
        h = fnv(h, &self.lake_alpine_h.to_bits().to_le_bytes());
        h = fnv(h, &self.lake_plain_keep.to_bits().to_le_bytes());
        h = fnv(h, &self.detail_cells.to_bits().to_le_bytes());
        h = fnv(h, &self.lake_min_m2.to_bits().to_le_bytes());
        h = fnv(h, &self.lake_max_depth.to_bits().to_le_bytes());
        h = fnv(h, &self.lake_max_alpine_m2.to_bits().to_le_bytes());
        h = fnv(h, &self.lake_max_plain_m2.to_bits().to_le_bytes());
        h
    }
}

static SPECS: &[Spec] = &[
    Spec { key: "river_min_frac", group: "Geral", kind: "f32" },
    Spec { key: "river_src_h", group: "Geral", kind: "f32" },
    Spec { key: "river_link_frac", group: "Geral", kind: "f32" },
    Spec { key: "river_link_cut", group: "Geral", kind: "f32" },
    Spec { key: "flex_d", group: "Tectônica", kind: "f32" },
    Spec { key: "flex_drho", group: "Tectônica", kind: "f32" },
    Spec { key: "grav", group: "Tectônica", kind: "f32" },
    Spec { key: "flex_grid", group: "Tectônica", kind: "usize" },
    Spec { key: "flex_gain", group: "Tectônica", kind: "f32" },
    Spec { key: "uplift_k", group: "Tectônica", kind: "f32" },
    Spec { key: "uplift_steps", group: "Tectônica", kind: "u32" },
    Spec { key: "uplift_gain", group: "Tectônica", kind: "f32" },
    Spec { key: "fault_count", group: "Tectônica", kind: "usize" },
    Spec { key: "fault_w_cells", group: "Tectônica", kind: "f32" },
    Spec { key: "fault_band_m", group: "Tectônica", kind: "f32" },
    Spec { key: "fault_warp_m", group: "Tectônica", kind: "f32" },
    Spec { key: "spl_k", group: "Erosão", kind: "f32" },
    Spec { key: "spl_m", group: "Erosão", kind: "f32" },
    Spec { key: "spl_n", group: "Erosão", kind: "f32" },
    Spec { key: "spl_iters", group: "Erosão", kind: "u32" },
    Spec { key: "diff_iters", group: "Erosão", kind: "u32" },
    Spec { key: "kc", group: "Erosão", kind: "f32" },
    Spec { key: "eps_slope", group: "Erosão", kind: "f32" },
    Spec { key: "brush_m", group: "Erosão", kind: "f32" },
    Spec { key: "dinf_p", group: "Hidrologia", kind: "f32" },
    Spec { key: "manning_n", group: "Hidrologia", kind: "f32" },
    Spec { key: "depth_scale", group: "Hidrologia", kind: "f32" },
    Spec { key: "w_coeff", group: "Hidrologia", kind: "f32" },
    Spec { key: "river_brush", group: "Hidrologia", kind: "f32" },
    Spec { key: "river_brush_min", group: "Hidrologia", kind: "f32" },
    Spec { key: "rain_mm_yr", group: "Hidrologia", kind: "f32" },
    Spec { key: "hack_h", group: "Hidrologia", kind: "f32" },
    Spec { key: "hack_c", group: "Hidrologia", kind: "f32" },
    Spec { key: "lapse_c_m", group: "Clima", kind: "f32" },
    Spec { key: "t_span_c", group: "Clima", kind: "f32" },
    Spec { key: "wind_x", group: "Clima", kind: "f32" },
    Spec { key: "wind_z", group: "Clima", kind: "f32" },
    Spec { key: "oro_p", group: "Clima", kind: "f32" },
    Spec { key: "oro_evap", group: "Clima", kind: "f32" },
    Spec { key: "oro_humid", group: "Clima", kind: "f32" },
    Spec { key: "h_gain_base", group: "Relevo", kind: "f32" },
    Spec { key: "h_gain_mtn", group: "Relevo", kind: "f32" },
    Spec { key: "h_gain_warp", group: "Relevo", kind: "f32" },
    Spec { key: "h_gain_detail", group: "Relevo", kind: "f32" },
    Spec { key: "h_gain_hill", group: "Relevo", kind: "f32" },
    Spec { key: "scatter_stride", group: "Natureza", kind: "usize" },
    Spec { key: "scatter_veg", group: "Natureza", kind: "f32" },
    Spec { key: "scatter_animal", group: "Natureza", kind: "f32" },
    Spec { key: "scatter_grove", group: "Natureza", kind: "f32" },
    Spec { key: "scatter_size", group: "Natureza", kind: "f32" },
    Spec { key: "disc_scale", group: "Mundo", kind: "f32" },
    Spec { key: "coast_wobble", group: "Mundo", kind: "f32" },
    Spec { key: "coast_in", group: "Mundo", kind: "f32" },
    Spec { key: "coast_out", group: "Mundo", kind: "f32" },
    Spec { key: "rim_min", group: "Mundo", kind: "f32" },
    Spec { key: "outside_h", group: "Mundo", kind: "f32" },
    Spec { key: "plain_h", group: "Mundo", kind: "f32" },
    Spec { key: "lake_alpine_h", group: "Mundo", kind: "f32" },
    Spec { key: "lake_plain_keep", group: "Mundo", kind: "f32" },
    Spec { key: "detail_cells", group: "Mundo", kind: "f32" },
    Spec { key: "lake_min_m2", group: "Mundo", kind: "f32" },
    Spec { key: "lake_max_depth", group: "Mundo", kind: "f32" },
    Spec { key: "lake_max_alpine_m2", group: "Mundo", kind: "f32" },
    Spec { key: "lake_max_plain_m2", group: "Mundo", kind: "f32" },
];

/// todos os parâmetros, na ordem de declaração
pub fn specs() -> &'static [Spec] {
    SPECS
}

static CURRENT: OnceLock<AtomicPtr<Tuning>> = OnceLock::new();

/// O ponteiro atual; quem chama `tun()` pela primeira vez cria o padrão.
fn slot() -> &'static AtomicPtr<Tuning> {
    CURRENT.get_or_init(|| AtomicPtr::new(Box::into_raw(Box::new(Tuning::default()))))
}

/// configuração do processo (padrão se ninguém chamou `init`)
pub fn tun() -> &'static Tuning {
    // o valor apontado nunca é liberado (ver `replace`), então a referência
    // vale enquanto o processo viver
    unsafe { &*slot().load(Ordering::Acquire) }
}

/// aplica sobrescritas `chave=valor` no início do processo
pub fn init(overrides: &[(String, String)]) -> Result<(), String> {
    if overrides.is_empty() {
        return Ok(());
    }
    let mut t = Tuning::default();
    for (k, v) in overrides {
        t.set(k, v)?;
    }
    replace(t);
    Ok(())
}

/// troca a configuração em uso (o app Android aplica o editor e regera o mundo).
///
/// O valor anterior fica vivo para sempre: quem já está lendo `tun()` em
/// outra thread nunca vê memória liberada. A troca é rara (um botão), então o
/// vazamento é desprezível.
pub fn replace(t: Tuning) {
    let _old = slot().swap(Box::into_raw(Box::new(t)), Ordering::AcqRel);
}

/// fBm helper de 2 oitavas (warp)
pub fn f2() -> Fbm {
    Fbm { octaves: 2, lacunarity: 2.0, gain: tun().h_gain_warp }
}

/// fBm helper de 3 oitavas (base)
pub fn f3() -> Fbm {
    Fbm { octaves: 3, lacunarity: 2.0, gain: tun().h_gain_base }
}
