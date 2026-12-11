//! Clima: campos de baixa frequência, insolação e sombra de chuva.

use super::backends::{ClimateSpec, TerrainGenerator};
use super::shape;
use super::Params;
use super::tuning::{tun, f3};
use super::noise::{clamp01, Fbm, Noise};
use super::util::{par_rows, sample_bilinear};

// ---------------------------------------------------------------- 4. clima
/// Transporte de umidade com adveccao pelo vento: dq/dt + v.grad q = E - P.
/// P e proporcional a ascendencia orografica v.grad h (so quando positiva).
/// `q` e o vapor na coluna; a umidade final e a base mais a precipitacao.
pub(crate) fn orographic_humidity(
    h: &[f32],
    humid: &mut [f32],
    q: &mut [f32],
    n: usize,
    cell: f32,
) {
    let step_cells = 3.0f32;
    let wind_len = (tun().wind_x * tun().wind_x + tun().wind_z * tun().wind_z).sqrt();
    let wx = tun().wind_x / wind_len;
    let wz = tun().wind_z / wind_len;
    for j in 0..n {
        for i in 0..n {
            let k = j * n + i;
            let sx = i as f32 - wx * step_cells;
            let sz = j as f32 - wz * step_cells;
            let src_q = sample_bilinear(q, n, sx, sz);
            let src_h = sample_bilinear(h, n, sx, sz);
            let rise = ((h[k] - src_h) / (step_cells * cell)).max(0.0);
            let p = src_q * rise * tun().oro_p;
            q[k] = (src_q * (1.0 - tun().oro_evap) - p).max(0.0);
            humid[k] = clamp01(humid[k] + p * tun().oro_humid);
        }
    }
}

// ---------------------------------------------------------------- geração

/// Campos climáticos de baixa frequência + máscara de costa.
/// Tenta a GPU (resultado verificado contra o CPU); se não houver GPU, calcula
/// em paralelo no CPU com a mesma fórmula de sempre.
pub(crate) fn climate_fields(p: &Params, world: f32, n: usize, backend: &dyn TerrainGenerator) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    let spec = ClimateSpec {
        seed: p.seed,
        n,
        world,
        gain: tun().h_gain_base,
        t: (26_000.0, 3.0, 9.0, 2),
        h: (24_000.0, 21.0, 5.0, 3),
        d: (6_500.0, 5.0, 13.0, 3),
        disc_scale: tun().disc_scale,
        coast_wobble: tun().coast_wobble,
        shape: p.shape,
        aspect: p.aspect,
        sides: p.sides,
        round: p.round,
    };
    if let Some((t, h, d, ok)) = backend.climate(&spec) {
        if ok == [true; 3] {
            return (t, h, d);
        }
        let (ct, ch, cd) = climate_cpu(p, world, n);
        return (
            if ok[0] { t } else { ct },
            if ok[1] { h } else { ch },
            if ok[2] { d } else { cd },
        );
    }
    climate_cpu(p, world, n)
}

/// Cálculo no CPU dos três campos (fallback e conferência).
pub(crate) fn climate_cpu(p: &Params, world: f32, n: usize) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    let noise = Noise::new(p.seed);
    let inv = 1.0 / (n as f32 - 1.0);
    let mut f = vec![[0.0f32; 3]; n * n];
    par_rows(&mut f, n, |j, row| {
        let fy = j as f32 * inv;
        let y = fy * world;
        for (i, o) in row.iter_mut().enumerate() {
            let fx = i as f32 * inv;
            let x = fx * world;
            let t = noise.unit(
                x / 26_000.0 + 3.0,
                y / 26_000.0 + 9.0,
                Fbm { octaves: 2, lacunarity: 2.0, gain: tun().h_gain_base },
            );
            let h = noise.unit(
                x / 24_000.0 + 21.0,
                y / 24_000.0 + 5.0,
                Fbm { octaves: 3, lacunarity: 2.0, gain: tun().h_gain_base },
            );
            let d = shape::dist_at(fx, fy, p);
            let dn = d * tun().disc_scale
                + tun().coast_wobble * noise.fbm(x / 6500.0 + 5.0, y / 6500.0 + 13.0, f3());
            *o = [t, h, dn];
        }
    });
    let mut t = Vec::with_capacity(n * n);
    let mut h = Vec::with_capacity(n * n);
    let mut d = Vec::with_capacity(n * n);
    for v in f {
        t.push(v[0]);
        h.push(v[1]);
        d.push(v[2]);
    }
    (t, h, d)
}
