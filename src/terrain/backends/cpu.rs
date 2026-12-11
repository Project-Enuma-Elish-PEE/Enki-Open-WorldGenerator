//! Backend escalar: a referência portátil, usada em qualquer arquitetura.
//!
//! Os kernels vetorizados (`simd`) são comparados com estas funções bit a bit.

use super::{TerrainGenerator, DIFF_D0, DIFF_DSLOPE, DIFF_MAX_RATE, INSOL_GAIN, REPOSE_SLOPE};

pub(super) fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(super) fn diffuse_scalar(a: &[f32], b: &mut [f32], n: usize, cell: f32) {
    for j in 0..n {
        let (j0, j1) = (j.saturating_sub(1), (j + 1).min(n - 1));
        for i in 0..n {
            let k = j * n + i;
            let (i0, i1) = (i.saturating_sub(1), (i + 1).min(n - 1));
            let dx = (a[j * n + i1] - a[j * n + i0]) / ((i1 - i0) as f32 * cell);
            let dz = (a[j1 * n + i] - a[j0 * n + i]) / ((j1 - j0) as f32 * cell);
            let s = (dx * dx + dz * dz).sqrt();
            let rate = (DIFF_D0 + DIFF_DSLOPE * smoothstep(REPOSE_SLOPE, REPOSE_SLOPE * 1.9, s))
                .min(DIFF_MAX_RATE);
            let avg = (a[j * n + i0] + a[j * n + i1] + a[j0 * n + i] + a[j1 * n + i]) * 0.25;
            b[k] = a[k] + rate * (avg - a[k]);
        }
    }
}

/// Passada horizontal do box blur 3.
pub(super) fn blur_rows_scalar(src: &[f32], dst: &mut [f32], n: usize) {
    for j in 0..n {
        let row = j * n;
        for i in 0..n {
            let l = src[row + i.saturating_sub(1)];
            let r = src[row + (i + 1).min(n - 1)];
            dst[row + i] = (l + src[row + i] + r) * (1.0 / 3.0);
        }
    }
}

/// Passada vertical do box blur 3.
pub(super) fn blur_cols_scalar(src: &[f32], dst: &mut [f32], n: usize) {
    for j in 0..n {
        let (u, d) = (j.saturating_sub(1) * n, (j + 1).min(n - 1) * n);
        for i in 0..n {
            dst[j * n + i] = (src[u + i] + src[j * n + i] + src[d + i]) * (1.0 / 3.0);
        }
    }
}

// ------------------------------------------------------------------ x86
#[cfg(target_arch = "x86_64")]

/// Insolação por aspecto com raio configurável (em células).
/// `insolation_scalar` é o caso de raio 1, usado como referência dos kernels.
#[allow(clippy::too_many_arguments)]
pub(super) fn insolation_generic(
    height: &[f32],
    temp0: &[f32],
    temp: &mut [f32],
    n: usize,
    cell: f32,
    sea: f32,
    sun: [f32; 3],
    lapse: f32,
    radius: usize,
) {
    for j in 0..n {
        let (j0, j1) = (j.saturating_sub(radius), (j + radius).min(n - 1));
        for i in 0..n {
            let k = j * n + i;
            let (i0, i1) = (i.saturating_sub(radius), (i + radius).min(n - 1));
            let dx = (height[j * n + i1] - height[j * n + i0]) / ((i1 - i0) as f32 * cell);
            let dz = (height[j1 * n + i] - height[j0 * n + i]) / ((j1 - j0) as f32 * cell);
            let inv = 1.0 / (dx * dx + 1.0 + dz * dz).sqrt();
            let nrm = [-dx * inv, inv, -dz * inv];
            let insol = nrm[0] * sun[0] + nrm[1] * sun[1] + nrm[2] * sun[2];
            temp[k] = (temp0[k]
                - lapse * (height[k] - sea).max(0.0)
                + INSOL_GAIN * (insol - 0.60))
                .clamp(0.0, 1.0);
        }
    }
}

/// Referência de raio 1, exatamente como o kernel vetorizado.
#[allow(clippy::too_many_arguments)]
pub(super) fn insolation_scalar(
    height: &[f32],
    temp0: &[f32],
    temp: &mut [f32],
    n: usize,
    cell: f32,
    sea: f32,
    sun: [f32; 3],
    lapse: f32,
) {
    insolation_generic(height, temp0, temp, n, cell, sea, sun, lapse, 1);
}

/// Backend escalar (sem SIMD e sem GPU).
pub struct Cpu;

pub static CPU: Cpu = Cpu;

impl TerrainGenerator for Cpu {
    fn name(&self) -> &'static str {
        "scalar"
    }

    fn diffuse(&self, a: &[f32], b: &mut [f32], n: usize, cell: f32) {
        diffuse_scalar(a, b, n, cell);
    }

    fn insolation(
        &self,
        height: &[f32],
        temp0: &[f32],
        temp: &mut [f32],
        n: usize,
        cell: f32,
        sea: f32,
        sun: [f32; 3],
        lapse: f32,
        radius: usize,
    ) {
        insolation_generic(height, temp0, temp, n, cell, sea, sun, lapse, radius);
    }

    fn blur_rows(&self, src: &[f32], dst: &mut [f32], n: usize) {
        blur_rows_scalar(src, dst, n);
    }

    fn blur_cols(&self, src: &[f32], dst: &mut [f32], n: usize) {
        blur_cols_scalar(src, dst, n);
    }
}
