//! Ajustes finos do gerador num lugar só.
//!
//! Cada grupo corresponde a um módulo: tectônica, erosão, hidrologia, clima,
//! relevo e forma do mundo. Editar aqui não mexe na lógica.

use crate::terrain::noise::Fbm;

pub(crate) const F2: Fbm = Fbm { octaves: 2, lacunarity: 2.0, gain: H_GAIN_WARP };
pub(crate) const F3: Fbm = Fbm { octaves: 3, lacunarity: 2.0, gain: H_GAIN_BASE };

// ---- ajustes finos (mexa aqui) ------------------------------------------
/// área mínima de drenagem para uma célula virar rio, como FRAÇÃO da área do
/// mundo (0,0143 ≈ 12 km² num mundo de 29 km). Assim um mundo de 12 km tem a
/// mesma densidade relativa de rios que um de 29 km — nada de limiar fixo
/// calibrado para um tamanho só.
pub(crate) const RIVER_MIN_FRAC: f32 = 0.0143;
/// só existe rio se a bacia a montante alcança pelo menos esta altitude (m):
/// rios nascem nas partes altas e descem, planícies isoladas ficam sem rio
pub(crate) const RIVER_SRC_H: f32 = 300.0;
/// alcance da ligação lago→rio, como FRAÇÃO do lado do mundo: vale igual para
/// mundos de 12 km e de 29 km (independe da resolução da grade)
pub(crate) const RIVER_LINK_FRAC: f32 = 0.13;
/// desnível máximo do divisor que aceitamos escavar para ligar um lago ao rio
pub(crate) const RIVER_LINK_CUT: f32 = 110.0;


// ---- 1. TECTÔNICA E MACRO-RELEVO ----------------------------------------
/// rigidez flexural D = E Te³ / (12 (1-ν²)) [N m]; com Δρ≈520 e g≈9.81 dá
/// comprimento de flexura α = (4D/Δρg)^¼ ≈ 20 km
pub(crate) const FLEX_D: f32 = 3.4e21;
/// Δρ entre manto e crosta [kg/m³]
pub(crate) const FLEX_DRHO: f32 = 520.0;
pub(crate) const GRAV: f32 = 9.81;
/// grade grossa onde a equação de Euler-Bernoulli é resolvida no domínio de Fourier
pub(crate) const FLEX_GRID: usize = 128;
/// conversão da carga tectônica (m de relevo) para deflexão (m)
pub(crate) const FLEX_GAIN: f32 = 0.045;
/// dz/dt = U(x,y) - k·z : decaimento k e número de passos
pub(crate) const UPLIFT_K: f32 = 0.30;
pub(crate) const UPLIFT_STEPS: u32 = 16;
pub(crate) const UPLIFT_GAIN: f32 = 210.0;
/// falhas: deslocamento em degrau + ruído 1D e domain warp severo
pub(crate) const FAULT_COUNT: usize = 8;
pub(crate) const FAULT_W_CELLS: f32 = 1.8;      /// largura da transição do degrau
pub(crate) const FAULT_BAND_M: f32 = 3_600.0;   /// faixa onde o warp da falha atua
pub(crate) const FAULT_WARP_M: f32 = 180.0;     /// deslocamento lateral máximo do warp

// ---- 2. EROSÃO E SEDIMENTAÇÃO ------------------------------------------
/// Stream Power Law: E = K A^m S^n (A em km², S em m/m)
pub(crate) const SPL_K: f32 = 5.0;
pub(crate) const SPL_M: f32 = 0.5;
pub(crate) const SPL_N: f32 = 1.0;
pub(crate) const SPL_ITERS: u32 = 6;
/// difusão não-linear: D = D0 + Ds·smoothstep(ângulo de repouso, ...)
pub(crate) const DIFF_ITERS: u32 = 6;
/// capacidade de transporte C = max(-Δh, ε)·v·w·Kc
pub(crate) const KC: f32 = 5.0;
pub(crate) const EPS_SLOPE: f32 = 0.004;
/// largura do pincel da erosão hidráulica (m)
pub(crate) const BRUSH_M: f32 = 70.0;

// ---- 3. HIDROLOGIA E FLUXO ---------------------------------------------
/// D-Infinity: peso wi = Si^p / ΣSj^p
pub(crate) const DINF_P: f32 = 1.4;
/// Manning: v = R^(2/3) S^(1/2) / n
pub(crate) const MANNING_N: f32 = 0.035;
/// fator de escala vertical (exagero de relevo) para a profundidade de Manning
pub(crate) const DEPTH_SCALE: f32 = 56.0;
/// largura W = W_COEFF · Q^0.5 (Q em m³/s)
pub(crate) const W_COEFF: f32 = 52.0;
/// pincel de escavação do rio: sigma em células = (largura/célula) × RIVER_BRUSH.
/// Pincel largo = margens suaves (mais barra de areia, menos paredão).
pub(crate) const RIVER_BRUSH: f32 = 0.8;
/// sigma mínimo em células (rios pequenos)
pub(crate) const RIVER_BRUSH_MIN: f32 = 1.8;
/// chuva efetiva [mm/ano] usada no acúmulo
pub(crate) const RAIN_MM_YR: f32 = 900.0;
/// Lei de Hack: L = HACK_C · A^HACK_H (A em km², L em km)
pub(crate) const HACK_H: f32 = 0.6;
pub(crate) const HACK_C: f32 = 1.7;

// ---- 4. CLIMATOLOGIA ---------------------------------------------------
/// gradiente adiabático 6,5 °C/km, expresso em temperatura normalizada (0..1)
pub(crate) const LAPSE_C_M: f32 = 0.0065;
pub(crate) const T_SPAN_C: f32 = 40.0;
/// vento predominante (direção de onde vem a umidade) e balanço q = E - P
pub(crate) const WIND_X: f32 = 0.86;
pub(crate) const WIND_Z: f32 = 0.51;
pub(crate) const ORO_P: f32 = 1.6;       /// P ∝ v·∇h quando positivo
pub(crate) const ORO_EVAP: f32 = 0.04;
pub(crate) const ORO_HUMID: f32 = 0.55;

// ---- 5/6. PEDOLOGIA E ESCALA -------------------------------------------
/// expoente de Hurst H: gain = lacunarity^-H
/// H≈0.8 montanhas suaves, H=0.5 gaussiano, H<0.5 muito rugoso
pub(crate) const H_GAIN_BASE: f32 = 0.637;   // H=0.65
pub(crate) const H_GAIN_MTN: f32 = 0.574;    // H=0.80
pub(crate) const H_GAIN_WARP: f32 = 0.707;   // H=0.50
pub(crate) const H_GAIN_DETAIL: f32 = 0.732; // H=0.45
pub(crate) const H_GAIN_HILL: f32 = 0.680;    // H=0.55 (morros: mais baixo que montanhas)

// ---- forma do mundo: disco ----
pub(crate) const DISC_SCALE: f32 = 0.97;
pub(crate) const COAST_WOBBLE: f32 = 0.05;
pub(crate) const COAST_IN: f32 = 0.93;
pub(crate) const COAST_OUT: f32 = 0.99;
pub(crate) const RIM_MIN: f32 = 14.0;
pub(crate) const OUTSIDE_H: f32 = 6.0;
pub(crate) const PLAIN_H: f32 = 150.0;
pub(crate) const LAKE_ALPINE_H: f32 = 120.0;
pub(crate) const LAKE_PLAIN_KEEP: f32 = 0.50;
/// menor comprimento de onda de relevo = DETAIL_CELLS células (Nyquist)
pub(crate) const DETAIL_CELLS: f32 = 3.0;
/// critérios de lago em m² (independem da resolução da grade)
pub(crate) const LAKE_MIN_M2: f32 = 18_000.0;
/// profundidade máxima (m) para uma bacia virar lago em vez de planície
pub(crate) const LAKE_MAX_DEPTH: f32 = 70.0;
pub(crate) const LAKE_MAX_ALPINE_M2: f32 = 3_500_000.0;
pub(crate) const LAKE_MAX_PLAIN_M2: f32 = 2_200_000.0;
