//! Biomas: Whittaker contínuo e a paleta de cores.

use super::consts::{LAPSE_C_M, T_SPAN_C};
use super::noise::{clamp01, smoothstep};
use super::World;

// ---------------------------------------------------------------- biomas
type V3 = [f32; 3];

#[inline]
pub(crate) fn rgb(c: [u8; 3]) -> V3 {
    [c[0] as f32, c[1] as f32, c[2] as f32]
}

#[inline]
pub(crate) fn mixf(a: V3, b: V3, t: f32) -> V3 {
    let t = clamp01(t);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

#[inline]
pub(crate) fn to_u8(c: V3) -> [u8; 3] {
    [c[0].clamp(0.0, 255.0) as u8, c[1].clamp(0.0, 255.0) as u8, c[2].clamp(0.0, 255.0) as u8]
}

/// média ponderada de cores (os pesos não precisam somar 1)
pub(crate) fn wavg<const N: usize>(items: [(f32, V3); N]) -> V3 {
    let s: f32 = items.iter().map(|i| i.0).sum();
    if s <= 1e-6 {
        return items[0].1;
    }
    let mut c = [0.0f32; 3];
    for (w, col) in items {
        for q in 0..3 {
            c[q] += col[q] * w / s;
        }
    }
    c
}

/// Vegetação como função CONTÍNUA de temperatura e umidade: cada bioma tem um
/// peso suave (smoothstep) e a cor é a média ponderada. Sem as emendas duras do
/// if/else antigo, que viravam manchas de borda reta no terreno.
pub(crate) fn whittaker(temp: f32, humid: f32) -> V3 {
    // Holdridge: biotemperatura a partir da amplitude térmica anual estimada
    let amp = 0.18 + 0.16 * (1.0 - humid);
    let tb = temp / (1.0 + 0.1 * amp);

    // Whittaker por distância euclidiana no espaço T×P, com mistura suave
    // entre os centros (1/d³) em vez de fronteiras retas de if/else.
    const C: [([f32; 2], [u8; 3]); 9] = [
        ([0.86, 0.82], [58, 104, 52]),   // floresta tropical
        ([0.84, 0.45], [110, 138, 68]),  // pradaria tropical
        ([0.88, 0.16], [176, 164, 100]), // savana
        ([0.55, 0.76], [70, 110, 60]),   // floresta temperada
        ([0.52, 0.44], [116, 140, 78]),  // pradaria
        ([0.50, 0.16], [168, 158, 110]), // estepe
        ([0.22, 0.62], [56, 86, 66]),    // taiga
        ([0.18, 0.24], [132, 132, 128]), // tundra
        ([0.04, 0.10], [206, 212, 220]), // polar
    ];
    let mut items = [(0.0f32, [0.0f32; 3]); 9];
    for (n, &(c, col)) in C.iter().enumerate() {
        let d = ((tb - c[0]).powi(2) + (humid - c[1]).powi(2)).sqrt();
        items[n] = (1.0 / (d + 0.018).powi(3), rgb(col));
    }
    wavg(items)
}

pub(crate) fn biome_color(w: &World, i: usize, j: usize, temp_local: f32, humid_local: f32, landv: f32) -> [u8; 3] {
    let k = j * w.n + i;
    let h = w.height[k];
    let water = w.water[k];
    let river = w.river[k];
    let temp = temp_local;
    let humid = humid_local;
    // temperatura ao nível do mar, recuperada do gradiente adiabático
    let temp_sea = clamp01(temp + (LAPSE_C_M / T_SPAN_C) * (h - w.sea).max(0.0));

    // água aberta (mar/lago). Célula de rio não conta: ela é pintada por mistura no fim.
    let in_river = river > 0.02 && water <= h + 3.4;
    if water > h + 0.05 && !in_river {
        return to_u8(water_color((water - h).min(60.0)));
    }

    let slope = w.slope(i, j);
    // altitude normalizada para a região (0..1 pelos extremos locais)
    let alt = clamp01((h - w.sea) / 2400.0);
    // a linha de neve usa a temperatura ao nível do mar (a altitude já entra via `h`)
    let snowline = 1250.0 + 350.0 * (1.0 - temp_sea);
    let snow = clamp01(smoothstep(snowline - 40.0, snowline + 140.0, h)) * clamp01(1.0 - slope * 0.8);
    // praia: baixa altitude + plano
    let beach = smoothstep(4.0, 0.4, h - w.sea) * (1.0 - smoothstep(0.16, 0.40, slope));
    // areia de margem: perto da água (lago ou rio), logo acima da lâmina e
    // plana. O anel de vizinhos molhados pesa mais quando a água abraça a
    // célula (curva interna/enseada), onde a deposição é maior.
    let mut ring = 0u32;
    let mut wsurf = f32::MIN;
    if water <= h + 0.05 {
        let lim = w.n as i32;
        for dj in -1..=1 {
            for di in -1..=1 {
                if di == 0 && dj == 0 {
                    continue;
                }
                let (ii, jj) = (i as i32 + di, j as i32 + dj);
                if ii < 0 || jj < 0 || ii >= lim || jj >= lim {
                    continue;
                }
                let kk = jj as usize * w.n + ii as usize;
                if w.water[kk] > w.height[kk] + 0.05 {
                    ring += 1;
                    wsurf = wsurf.max(w.water[kk]);
                }
            }
        }
    }
    let shore = if ring == 0 {
        0.0
    } else {
        let dh = h - wsurf;
        let near = smoothstep(35.0, 1.0, dh) * smoothstep(-0.2, 0.4, dh);
        let curve = smoothstep(2.5, 5.0, ring as f32);
        let flat = smoothstep(6.0, 2.0, slope);
        near * flat * (0.4 + 0.6 * curve)
    };
    // deserto
    let desert = clamp01(smoothstep(0.58, 0.72, temp_sea) * (1.0 - smoothstep(0.26, 0.40, humid)))
        * smoothstep(220.0, 120.0, h);

    // vegetação (temperatura já com altitude: montanha tem taiga/tundra)
    let mut c = whittaker(temp, humid);
    // encostas íngremes viram rocha
    let rock = smoothstep(1.05, 2.05, slope) * 0.85;
    c = mixf(c, mixf(rgb([96, 90, 84]), rgb([150, 144, 138]), clamp01(alt * 1.8)), rock);
    // pedra exposta perto do cume
    c = mixf(c, rgb([128, 122, 116]), smoothstep(0.55, 0.95, alt) * 0.55);
    // deserto encobre a vegetação
    c = mixf(c, rgb([222, 198, 146]), desert);
    // praia por cima de tudo (menos neve)
    c = mixf(c, rgb([212, 196, 152]), beach * (1.0 - snow));
    // areia de margem (lago/rio), com mais peso nas curvas internas
    c = mixf(c, rgb([214, 198, 158]), smoothstep(0.10, 0.40, shore) * (1.0 - snow));
    // neve por último
    c = mixf(c, rgb([238, 244, 252]), snow * 0.95);
    // fora do disco: terra batida escura, para o contorno do disco ficar nítido
    c = mixf(c, rgb([112, 102, 90]), 1.0 - smoothstep(0.15, 0.85, landv));
    // umidade escurece a vegetação (suave; o grão fica por conta do shader)
    let dark = 0.88 + 0.22 * humid;
    let mut out = [c[0] * dark, c[1] * dark, c[2] * dark];
    // rio: mesma paleta de lago/mar (raso -> fundo). A "profundidade" vem da
    // intensidade do rio: margem rasa, centro de rio grande bem mais escuro.
    if in_river {
        let depth = 2.0 + 20.0 * river * river;
        out = mixf(out, water_color(depth), smoothstep(0.04, 0.30, river));
    }
    to_u8(out)
}

/// paleta única de água (mar, lago, rio): raso turquesa -> fundo azul-marinho
pub(crate) fn water_color(depth: f32) -> V3 {
    let t = clamp01(depth / 40.0);
    let t = t.sqrt() * 0.55 + t * 0.45; // abre mais variação no raso
    mixf(rgb([62, 128, 140]), rgb([14, 38, 66]), t)
}
