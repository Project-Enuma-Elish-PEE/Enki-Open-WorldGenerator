//! Tectônica: flexura litosférica, soerguimento e falhas.

use super::tuning::{tun, f2, f3};
use super::Params;
use super::noise::{clamp01, smoothstep, Noise};
use super::relief::Provinces;
use super::util::Rng;

// ---------------------------------------------------------------- 1. tectônica
/// Transformada de Fourier 1D ingênua (N pequeno) usada para resolver
/// D*w'''' + DeltaRho*g*w = q(x) no dominio de frequencias.
fn flex_1d(q: &[f32], dx: f32) -> Vec<f32> {
    let n = q.len();
    let mut re = vec![0.0f32; n];
    let mut im = vec![0.0f32; n];
    #[allow(clippy::needless_range_loop)] // x é coordenada da DFT, não índice de um slice só
    for f in 0..n {
        let (mut sr, mut si) = (0.0f32, 0.0f32);
        let w = std::f32::consts::TAU * f as f32 / n as f32;
        for x in 0..n {
            let a = w * x as f32;
            sr += q[x] * a.cos();
            si -= q[x] * a.sin();
        }
        re[f] = sr;
        im[f] = si;
    }
    let k = tun().flex_drho * tun().grav;
    let rho_c_g = 2700.0 * tun().grav;
    let mut out = vec![0.0f32; n];
    #[allow(clippy::needless_range_loop)] // idem: x é a coordenada de saída
    for x in 0..n {
        let mut sum = 0.0f32;
        for f in 0..n {
            let w = std::f32::consts::TAU * f as f32 / n as f32;
            let kw = w / dx;
            let den = k + tun().flex_d * kw.powi(4);
            let a = w * x as f32;
            sum += (re[f] * a.cos() - im[f] * a.sin()) / den;
        }
        out[x] = sum * rho_c_g * tun().flex_gain / n as f32;
    }
    out
}

/// Campo macromorfologico grosseiro: flexura + soerguimento com decaimento.
pub(crate) struct Tect {
    g: usize,
    field: Vec<f32>,
}

impl Tect {
    pub(crate) fn sample(&self, x: f32, z: f32, world: f32) -> f32 {
        let g = self.g;
        let fx = (x / world * (g - 1) as f32).clamp(0.0, (g - 1) as f32);
        let fz = (z / world * (g - 1) as f32).clamp(0.0, (g - 1) as f32);
        let (i0, j0) = (fx.floor() as usize, fz.floor() as usize);
        let (i1, j1) = ((i0 + 1).min(g - 1), (j0 + 1).min(g - 1));
        let (u, v) = (fx - i0 as f32, fz - j0 as f32);
        let a = self.field[j0 * g + i0] * (1.0 - u) + self.field[j0 * g + i1] * u;
        let b = self.field[j1 * g + i0] * (1.0 - u) + self.field[j1 * g + i1] * u;
        a * (1.0 - v) + b * v
    }
}

pub(crate) fn build_tectonics(p: &Params, prov: &Provinces, noise: &Noise) -> Tect {
    let g = tun().flex_grid;
    let dx = p.world / (g as f32 - 1.0);
    let res = dx * tun().detail_cells;
    let mut load = vec![0.0f32; g * g];
    let mut target = vec![0.0f32; g * g];
    for j in 0..g {
        for i in 0..g {
            let (x, z) = (i as f32 * dx, j as f32 * dx);
            let h = prov.height(x, z, noise, res).max(0.0);
            load[j * g + i] = h;
            target[j * g + i] = clamp01(h / 1100.0) * 0.8
                + 0.2 * noise.unit(x / 9000.0 + 13.0, z / 9000.0 + 29.0, f3());
        }
    }

    // flexura nas duas direcoes (placa empurrada por cadeias e por subsidencia)
    let mut flex = vec![0.0f32; g * g];
    for j in 0..g {
        let row = (0..g).map(|i| load[j * g + i]).collect::<Vec<_>>();
        let fr = flex_1d(&row, dx);
        for i in 0..g {
            flex[j * g + i] += fr[i];
        }
    }
    for i in 0..g {
        let col = (0..g).map(|j| load[j * g + i]).collect::<Vec<_>>();
        let fc = flex_1d(&col, dx);
        for j in 0..g {
            flex[j * g + i] += fc[j];
        }
    }
    for v in flex.iter_mut() {
        *v *= 0.5; // media das duas direcoes
    }

    // dz/dt = U - k*z ; U escolhido para que o estado estacionario seja `target`
    let mut z = vec![0.0f32; g * g];
    for _ in 0..tun().uplift_steps {
        for k in 0..g * g {
            let u = tun().uplift_k * target[k];
            z[k] += u - tun().uplift_k * z[k];
        }
    }
    for k in 0..g * g {
        flex[k] += z[k] * tun().uplift_gain;
    }
    Tect { g, field: flex }
}

// ---------------------------------------------------------------- falhas
pub(crate) struct Fault {
    tx: f32,
    tz: f32,
    nx: f32,
    nz: f32,
    center: f32,
    amp: f32,
    phase: f32,
    idx: f32,
}

pub(crate) fn make_faults(seed: u32, world: f32) -> Vec<Fault> {
    let mut rng = Rng::new(seed ^ 0x2f91_d4c3);
    let mut out = Vec::with_capacity(tun().fault_count);
    for _ in 0..tun().fault_count {
        let a = rng.f32() * std::f32::consts::TAU;
        let (tx, tz) = (a.cos(), a.sin());
        out.push(Fault {
            tx,
            tz,
            nx: -tz,
            nz: tx,
            center: (rng.f32() - 0.5) * world * 0.9,
            amp: 30.0 + 150.0 * rng.f32(),
            phase: rng.f32() * 91.0,
            idx: rng.f32() * 17.0,
        });
    }
    out
}

/// Deslocamento em degrau (step) ao cruzar a falha + domain warp severo.
/// O traco da falha e uma curva 1D deslocada por ruido ao longo da direcao.
pub(crate) fn fault_effect(
    faults: &[Fault],
    noise: &Noise,
    x: f32,
    z: f32,
    cell: f32,
) -> (f32, f32, f32) {
    let mut offset = 0.0f32;
    let mut wx = 0.0f32;
    let mut wz = 0.0f32;
    let w = tun().fault_band_m * 2.0;
    for f in faults.iter() {
        let along = x * f.tx + z * f.tz;
        let bend = noise.fbm(along / 2100.0 + f.phase, f.idx, f2()) * tun().fault_band_m;
        let dist = x * f.nx + z * f.nz - f.center - bend;
        if dist.abs() > w {
            continue;
        }
        // step function suavizada na largura de poucas celulas
        let step = smoothstep(-tun().fault_w_cells * cell, tun().fault_w_cells * cell, dist) * 2.0 - 1.0;
        // amplitude varia suavemente ao longo da falha (ruido 1D)
        let amp = f.amp * (0.45 + 0.85 * noise.unit(along / 3200.0 + f.phase * 3.0, f.idx * 2.3, f3()));
        offset += amp * step;

        let falloff = 1.0 - smoothstep(0.0, w, dist.abs());
        let warp = tun().fault_warp_m * falloff * noise.fbm(along / 850.0 + f.phase, f.idx * 5.0, f2());
        wx += f.nx * warp;
        wz += f.nz * warp;
    }
    (
        offset.clamp(-420.0, 420.0),
        wx.clamp(-400.0, 400.0),
        wz.clamp(-400.0, 400.0),
    )
}
