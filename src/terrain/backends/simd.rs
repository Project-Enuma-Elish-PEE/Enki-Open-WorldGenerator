//! Kernels vetorizados com despacho em tempo de execução.
//!
//! Cada kernel tem implementação escalar (referência) e versões AVX2 (8 lanes),
//! SSE4.1 (4 lanes) e NEON (4 lanes). O resultado é **bit-a-bit igual** ao
//! escalar: mesmas operações, mesma ordem, sem FMA e sem reassociação.
//!
//! O backend é escolhido em tempo de execução pelo `select` de `backends`.
//!
//! Controle:
//! - padrão: usa a melhor ISA disponível na máquina;
//! - `WORLDGEN_SIMD=0` (ou `scalar`): força a referência escalar;
//! - `WORLDGEN_SIMD=avx2|sse` / `sse4.1` / `neon`: força uma ISA (se existir).

use std::sync::OnceLock;

use super::cpu::{
    blur_cols_scalar, blur_rows_scalar, diffuse_scalar, insolation_generic, insolation_scalar,
    smoothstep,
};
use super::{
    TerrainGenerator, DIFF_D0, DIFF_DSLOPE, DIFF_MAX_RATE, INSOL_GAIN, REPOSE_SLOPE,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
/// ISA escolhida para os kernels.
pub enum Backend {
    /// Referência escalar portátil.
    Scalar,
    /// AVX2 (x86_64, 8 lanes).
    Avx2,
    /// SSE4.1 (x86_64, 4 lanes).
    Sse41,
    /// NEON (aarch64, 4 lanes).
    #[allow(dead_code)] // só existe em aarch64
    Neon,
}

impl Backend {
    /// Nome da ISA, usado em logs e em `TerrainGenerator::name`.
    pub fn name(self) -> &'static str {
        match self {
            Backend::Scalar => "scalar",
            Backend::Avx2 => "avx2",
            Backend::Sse41 => "sse4.1",
            Backend::Neon => "neon",
        }
    }
}

/// ISA escolhida, resolvida uma única vez por processo.
pub fn backend() -> Backend {
    static B: OnceLock<Backend> = OnceLock::new();
    *B.get_or_init(resolve)
}

fn resolve() -> Backend {
    let forced = std::env::var("WORLDGEN_SIMD").ok();
    let forced = forced.as_deref().map(|s| s.trim().to_ascii_lowercase());
    match forced.as_deref() {
        Some("0") | Some("off") | Some("none") | Some("scalar") => return Backend::Scalar,
        Some("avx2") => {
            #[cfg(target_arch = "x86_64")]
            if std::arch::is_x86_feature_detected!("avx2") {
                return Backend::Avx2;
            }
            eprintln!("[simd] avx2 pedido, mas indisponível: usando escalar");
            return Backend::Scalar;
        }
        Some("sse") | Some("sse4.1") | Some("sse41") => {
            #[cfg(target_arch = "x86_64")]
            if std::arch::is_x86_feature_detected!("sse4.1") {
                return Backend::Sse41;
            }
            eprintln!("[simd] sse4.1 pedido, mas indisponível: usando escalar");
            return Backend::Scalar;
        }
        Some("neon") => {
            #[cfg(target_arch = "aarch64")]
            if std::arch::is_aarch64_feature_detected!("neon") {
                return Backend::Neon;
            }
            eprintln!("[simd] neon pedido, mas indisponível: usando escalar");
            return Backend::Scalar;
        }
        _ => {}
    }

    #[cfg(target_arch = "x86_64")]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            return Backend::Avx2;
        }
        if std::arch::is_x86_feature_detected!("sse4.1") {
            return Backend::Sse41;
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        if std::arch::is_aarch64_feature_detected!("neon") {
            return Backend::Neon;
        }
    }
    Backend::Scalar
}

// ------------------------------------------------------------------ escalar
#[cfg(target_arch = "x86_64")]
mod x86 {
    use super::*;

    // ---------------- AVX2 (8 lanes)
    #[target_feature(enable = "avx2")]
    pub unsafe fn diffuse_avx2(a: &[f32], b: &mut [f32], n: usize, cell: f32) {
        use std::arch::x86_64::*;
        let den = _mm256_set1_ps(2.0 * cell);
        let d0 = _mm256_set1_ps(DIFF_D0);
        let ds = _mm256_set1_ps(DIFF_DSLOPE);
        let e0 = _mm256_set1_ps(REPOSE_SLOPE);
        let e1 = _mm256_set1_ps(REPOSE_SLOPE * 1.9);
        let one = _mm256_set1_ps(1.0);
        let zero = _mm256_setzero_ps();
        let three = _mm256_set1_ps(3.0);
        let two = _mm256_set1_ps(2.0);
        let maxr = _mm256_set1_ps(DIFF_MAX_RATE);
        let q = _mm256_set1_ps(0.25);

        for j in 0..n {
            let (j0, j1) = (j.saturating_sub(1), (j + 1).min(n - 1));
            let row = j * n;
            // linha de borda (j0..j1 = 1 célula): escalar
            if j == 0 || j + 1 == n {
                for i in 0..n {
                    b[row + i] = diffuse_one(a, n, cell, j, i, j0, j1);
                }
                continue;
            }
            // bordas escalares
            for &i in &[0usize, n - 1] {
                b[row + i] = diffuse_one(a, n, cell, j, i, j0, j1);
            }
            let mut i = 1usize;
            while i + 8 < n {
                let ip = a.as_ptr().add(row + i);
                let left = _mm256_loadu_ps(ip.sub(1));
                let right = _mm256_loadu_ps(ip.add(1));
                let down = _mm256_loadu_ps(a.as_ptr().add(j1 * n + i));
                let up = _mm256_loadu_ps(a.as_ptr().add(j0 * n + i));
                let cur = _mm256_loadu_ps(ip);

                let dx = _mm256_div_ps(_mm256_sub_ps(right, left), den);
                let dz = _mm256_div_ps(_mm256_sub_ps(down, up), den);
                let s = _mm256_sqrt_ps(_mm256_add_ps(
                    _mm256_mul_ps(dx, dx),
                    _mm256_mul_ps(dz, dz),
                ));
                let t = _mm256_min_ps(
                    _mm256_max_ps(_mm256_div_ps(_mm256_sub_ps(s, e0), _mm256_sub_ps(e1, e0)), zero),
                    one,
                );
                // t*t*(3 - 2t), mesma ordem do escalar
                let sm = _mm256_mul_ps(
                    _mm256_mul_ps(t, t),
                    _mm256_sub_ps(three, _mm256_mul_ps(two, t)),
                );
                let rate = _mm256_min_ps(_mm256_add_ps(d0, _mm256_mul_ps(ds, sm)), maxr);
                // mesma ordem do escalar: ((l + r) + up) + down
                let avg = _mm256_mul_ps(
                    _mm256_add_ps(
                        _mm256_add_ps(_mm256_add_ps(left, right), up),
                        down,
                    ),
                    q,
                );
                let out = _mm256_add_ps(cur, _mm256_mul_ps(rate, _mm256_sub_ps(avg, cur)));
                _mm256_storeu_ps(b.as_mut_ptr().add(row + i), out);
                i += 8;
            }
            while i < n - 1 {
                b[row + i] = diffuse_one(a, n, cell, j, i, j0, j1);
                i += 1;
            }
        }
    }

    #[inline]
    fn diffuse_one(a: &[f32], n: usize, cell: f32, j: usize, i: usize, j0: usize, j1: usize) -> f32 {
        let k = j * n + i;
        let (i0, i1) = (i.saturating_sub(1), (i + 1).min(n - 1));
        let dx = (a[j * n + i1] - a[j * n + i0]) / ((i1 - i0) as f32 * cell);
        let dz = (a[j1 * n + i] - a[j0 * n + i]) / ((j1 - j0) as f32 * cell);
        let s = (dx * dx + dz * dz).sqrt();
        let rate = (DIFF_D0 + DIFF_DSLOPE * smoothstep(REPOSE_SLOPE, REPOSE_SLOPE * 1.9, s))
            .min(DIFF_MAX_RATE);
        let avg = (a[j * n + i0] + a[j * n + i1] + a[j0 * n + i] + a[j1 * n + i]) * 0.25;
        a[k] + rate * (avg - a[k])
    }

    #[target_feature(enable = "avx2")]
    #[allow(clippy::too_many_arguments)] // kernel: buffers independentes
    pub unsafe fn insolation_avx2(
        height: &[f32],
        temp0: &[f32],
        temp: &mut [f32],
        n: usize,
        cell: f32,
        sea: f32,
        sun: [f32; 3],
        lapse: f32,
    ) {
        use std::arch::x86_64::*;
        let den = _mm256_set1_ps(2.0 * cell);
        let one = _mm256_set1_ps(1.0);
        let zero = _mm256_setzero_ps();
        let s0 = _mm256_set1_ps(sun[0]);
        let s1 = _mm256_set1_ps(sun[1]);
        let s2 = _mm256_set1_ps(sun[2]);
        let lapse_v = _mm256_set1_ps(lapse);
        let gain = _mm256_set1_ps(INSOL_GAIN);
        let c060 = _mm256_set1_ps(0.60);
        let sea_v = _mm256_set1_ps(sea);

        for j in 0..n {
            let (j0, j1) = (j.saturating_sub(1), (j + 1).min(n - 1));
            let row = j * n;
            // linha de borda (j0..j1 = 1 célula): escalar
            if j == 0 || j + 1 == n {
                for i in 0..n {
                    temp[row + i] =
                        insolation_one(height, temp0, n, cell, sea, sun, lapse, j, i, j0, j1);
                }
                continue;
            }
            temp[row] = insolation_one(height, temp0, n, cell, sea, sun, lapse, j, 0, j0, j1);
            temp[row + n - 1] =
                insolation_one(height, temp0, n, cell, sea, sun, lapse, j, n - 1, j0, j1);
            let mut i = 1usize;
            while i + 8 < n {
                let hp = height.as_ptr().add(row + i);
                let left = _mm256_loadu_ps(hp.sub(1));
                let right = _mm256_loadu_ps(hp.add(1));
                let down = _mm256_loadu_ps(height.as_ptr().add(j1 * n + i));
                let up = _mm256_loadu_ps(height.as_ptr().add(j0 * n + i));
                let cur = _mm256_loadu_ps(hp);

                let dx = _mm256_div_ps(_mm256_sub_ps(right, left), den);
                let dz = _mm256_div_ps(_mm256_sub_ps(down, up), den);
                let inv_l = _mm256_div_ps(
                    one,
                    _mm256_sqrt_ps(_mm256_add_ps(
                        _mm256_add_ps(_mm256_mul_ps(dx, dx), one),
                        _mm256_mul_ps(dz, dz),
                    )),
                );
                let n0 = _mm256_mul_ps(_mm256_sub_ps(zero, dx), inv_l);
                let n2 = _mm256_mul_ps(_mm256_sub_ps(zero, dz), inv_l);
                let insol = _mm256_add_ps(
                    _mm256_add_ps(_mm256_mul_ps(n0, s0), _mm256_mul_ps(inv_l, s1)),
                    _mm256_mul_ps(n2, s2),
                );
                let above = _mm256_max_ps(_mm256_sub_ps(cur, sea_v), zero);
                let out = _mm256_add_ps(
                    _mm256_sub_ps(
                        _mm256_loadu_ps(temp0.as_ptr().add(row + i)),
                        _mm256_mul_ps(lapse_v, above),
                    ),
                    _mm256_mul_ps(gain, _mm256_sub_ps(insol, c060)),
                );
                let out = _mm256_min_ps(_mm256_max_ps(out, zero), one);
                _mm256_storeu_ps(temp.as_mut_ptr().add(row + i), out);
                i += 8;
            }
            while i < n - 1 {
                temp[row + i] =
                    insolation_one(height, temp0, n, cell, sea, sun, lapse, j, i, j0, j1);
                i += 1;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn insolation_one(
        height: &[f32],
        temp0: &[f32],
        n: usize,
        cell: f32,
        sea: f32,
        sun: [f32; 3],
        lapse: f32,
        j: usize,
        i: usize,
        j0: usize,
        j1: usize,
    ) -> f32 {
        let k = j * n + i;
        let (i0, i1) = (i.saturating_sub(1), (i + 1).min(n - 1));
        let dx = (height[j * n + i1] - height[j * n + i0]) / ((i1 - i0) as f32 * cell);
        let dz = (height[j1 * n + i] - height[j0 * n + i]) / ((j1 - j0) as f32 * cell);
        let inv = 1.0 / (dx * dx + 1.0 + dz * dz).sqrt();
        let nrm = [-dx * inv, inv, -dz * inv];
        let insol = nrm[0] * sun[0] + nrm[1] * sun[1] + nrm[2] * sun[2];
        (temp0[k] - lapse * (height[k] - sea).max(0.0) + INSOL_GAIN * (insol - 0.60)).clamp(0.0, 1.0)
    }

    #[target_feature(enable = "avx2")]
    pub unsafe fn blur_rows_avx2(src: &[f32], dst: &mut [f32], n: usize) {
        use std::arch::x86_64::*;
        let third = _mm256_set1_ps(1.0 / 3.0);
        for j in 0..n {
            let row = j * n;
            dst[row] = (src[row] + src[row] + src[row + 1]) * (1.0 / 3.0);
            dst[row + n - 1] =
                (src[row + n - 2] + src[row + n - 1] + src[row + n - 1]) * (1.0 / 3.0);
            let mut i = 1usize;
            while i + 8 < n {
                let l = _mm256_loadu_ps(src.as_ptr().add(row + i - 1));
                let c = _mm256_loadu_ps(src.as_ptr().add(row + i));
                let r = _mm256_loadu_ps(src.as_ptr().add(row + i + 1));
                let v = _mm256_mul_ps(_mm256_add_ps(_mm256_add_ps(l, c), r), third);
                _mm256_storeu_ps(dst.as_mut_ptr().add(row + i), v);
                i += 8;
            }
            while i < n - 1 {
                dst[row + i] = (src[row + i - 1] + src[row + i] + src[row + i + 1]) * (1.0 / 3.0);
                i += 1;
            }
        }
    }

    #[target_feature(enable = "avx2")]
    pub unsafe fn blur_cols_avx2(src: &[f32], dst: &mut [f32], n: usize) {
        use std::arch::x86_64::*;
        let third = _mm256_set1_ps(1.0 / 3.0);
        for j in 0..n {
            let (u, d) = (j.saturating_sub(1) * n, (j + 1).min(n - 1) * n);
            let mut i = 0usize;
            while i + 8 <= n {
                let a = _mm256_loadu_ps(src.as_ptr().add(u + i));
                let b = _mm256_loadu_ps(src.as_ptr().add(j * n + i));
                let c = _mm256_loadu_ps(src.as_ptr().add(d + i));
                let v = _mm256_mul_ps(_mm256_add_ps(_mm256_add_ps(a, b), c), third);
                _mm256_storeu_ps(dst.as_mut_ptr().add(j * n + i), v);
                i += 8;
            }
            while i < n {
                dst[j * n + i] = (src[u + i] + src[j * n + i] + src[d + i]) * (1.0 / 3.0);
                i += 1;
            }
        }
    }

    // ---------------- SSE4.1 / SSE2 (4 lanes)
    #[target_feature(enable = "sse4.1")]
    pub unsafe fn diffuse_sse(a: &[f32], b: &mut [f32], n: usize, cell: f32) {
        use std::arch::x86_64::*;
        let den = _mm_set1_ps(2.0 * cell);
        let d0 = _mm_set1_ps(DIFF_D0);
        let ds = _mm_set1_ps(DIFF_DSLOPE);
        let e0 = _mm_set1_ps(REPOSE_SLOPE);
        let e1 = _mm_set1_ps(REPOSE_SLOPE * 1.9);
        let one = _mm_set1_ps(1.0);
        let zero = _mm_setzero_ps();
        let three = _mm_set1_ps(3.0);
        let two = _mm_set1_ps(2.0);
        let maxr = _mm_set1_ps(DIFF_MAX_RATE);
        let q = _mm_set1_ps(0.25);
        for j in 0..n {
            let (j0, j1) = (j.saturating_sub(1), (j + 1).min(n - 1));
            let row = j * n;
            if j == 0 || j + 1 == n {
                for i in 0..n {
                    b[row + i] = diffuse_one(a, n, cell, j, i, j0, j1);
                }
                continue;
            }
            for &i in &[0usize, n - 1] {
                b[row + i] = diffuse_one(a, n, cell, j, i, j0, j1);
            }
            let mut i = 1usize;
            while i + 4 < n {
                let ip = a.as_ptr().add(row + i);
                let left = _mm_loadu_ps(ip.sub(1));
                let right = _mm_loadu_ps(ip.add(1));
                let down = _mm_loadu_ps(a.as_ptr().add(j1 * n + i));
                let up = _mm_loadu_ps(a.as_ptr().add(j0 * n + i));
                let cur = _mm_loadu_ps(ip);
                let dx = _mm_div_ps(_mm_sub_ps(right, left), den);
                let dz = _mm_div_ps(_mm_sub_ps(down, up), den);
                let s = _mm_sqrt_ps(_mm_add_ps(_mm_mul_ps(dx, dx), _mm_mul_ps(dz, dz)));
                let t = _mm_min_ps(
                    _mm_max_ps(_mm_div_ps(_mm_sub_ps(s, e0), _mm_sub_ps(e1, e0)), zero),
                    one,
                );
                let sm = _mm_mul_ps(_mm_mul_ps(t, t), _mm_sub_ps(three, _mm_mul_ps(two, t)));
                let rate = _mm_min_ps(_mm_add_ps(d0, _mm_mul_ps(ds, sm)), maxr);
                let avg = _mm_mul_ps(
                    _mm_add_ps(_mm_add_ps(_mm_add_ps(left, right), up), down),
                    q,
                );
                let out = _mm_add_ps(cur, _mm_mul_ps(rate, _mm_sub_ps(avg, cur)));
                _mm_storeu_ps(b.as_mut_ptr().add(row + i), out);
                i += 4;
            }
            while i < n - 1 {
                b[row + i] = diffuse_one(a, n, cell, j, i, j0, j1);
                i += 1;
            }
        }
    }

    #[target_feature(enable = "sse4.1")]
    #[allow(clippy::too_many_arguments)] // kernel: buffers independentes
    pub unsafe fn insolation_sse(
        height: &[f32],
        temp0: &[f32],
        temp: &mut [f32],
        n: usize,
        cell: f32,
        sea: f32,
        sun: [f32; 3],
        lapse: f32,
    ) {
        use std::arch::x86_64::*;
        let den = _mm_set1_ps(2.0 * cell);
        let one = _mm_set1_ps(1.0);
        let zero = _mm_setzero_ps();
        let s0 = _mm_set1_ps(sun[0]);
        let s1 = _mm_set1_ps(sun[1]);
        let s2 = _mm_set1_ps(sun[2]);
        let lapse_v = _mm_set1_ps(lapse);
        let gain = _mm_set1_ps(INSOL_GAIN);
        let c060 = _mm_set1_ps(0.60);
        let sea_v = _mm_set1_ps(sea);
        for j in 0..n {
            let (j0, j1) = (j.saturating_sub(1), (j + 1).min(n - 1));
            let row = j * n;
            // linha de borda (j0..j1 = 1 célula): escalar
            if j == 0 || j + 1 == n {
                for i in 0..n {
                    temp[row + i] =
                        insolation_one(height, temp0, n, cell, sea, sun, lapse, j, i, j0, j1);
                }
                continue;
            }
            temp[row] = insolation_one(height, temp0, n, cell, sea, sun, lapse, j, 0, j0, j1);
            temp[row + n - 1] =
                insolation_one(height, temp0, n, cell, sea, sun, lapse, j, n - 1, j0, j1);
            let mut i = 1usize;
            while i + 4 < n {
                let hp = height.as_ptr().add(row + i);
                let left = _mm_loadu_ps(hp.sub(1));
                let right = _mm_loadu_ps(hp.add(1));
                let down = _mm_loadu_ps(height.as_ptr().add(j1 * n + i));
                let up = _mm_loadu_ps(height.as_ptr().add(j0 * n + i));
                let cur = _mm_loadu_ps(hp);
                let dx = _mm_div_ps(_mm_sub_ps(right, left), den);
                let dz = _mm_div_ps(_mm_sub_ps(down, up), den);
                let inv_l = _mm_div_ps(
                    one,
                    _mm_sqrt_ps(_mm_add_ps(
                        _mm_add_ps(_mm_mul_ps(dx, dx), one),
                        _mm_mul_ps(dz, dz),
                    )),
                );
                let n0 = _mm_mul_ps(_mm_sub_ps(zero, dx), inv_l);
                let n2 = _mm_mul_ps(_mm_sub_ps(zero, dz), inv_l);
                let insol = _mm_add_ps(
                    _mm_add_ps(_mm_mul_ps(n0, s0), _mm_mul_ps(inv_l, s1)),
                    _mm_mul_ps(n2, s2),
                );
                let above = _mm_max_ps(_mm_sub_ps(cur, sea_v), zero);
                let out = _mm_add_ps(
                    _mm_sub_ps(
                        _mm_loadu_ps(temp0.as_ptr().add(row + i)),
                        _mm_mul_ps(lapse_v, above),
                    ),
                    _mm_mul_ps(gain, _mm_sub_ps(insol, c060)),
                );
                let out = _mm_min_ps(_mm_max_ps(out, zero), one);
                _mm_storeu_ps(temp.as_mut_ptr().add(row + i), out);
                i += 4;
            }
            while i < n - 1 {
                temp[row + i] =
                    insolation_one(height, temp0, n, cell, sea, sun, lapse, j, i, j0, j1);
                i += 1;
            }
        }
    }

    #[target_feature(enable = "sse4.1")]
    pub unsafe fn blur_rows_sse(src: &[f32], dst: &mut [f32], n: usize) {
        use std::arch::x86_64::*;
        let third = _mm_set1_ps(1.0 / 3.0);
        for j in 0..n {
            let row = j * n;
            dst[row] = (src[row] + src[row] + src[row + 1]) * (1.0 / 3.0);
            dst[row + n - 1] =
                (src[row + n - 2] + src[row + n - 1] + src[row + n - 1]) * (1.0 / 3.0);
            let mut i = 1usize;
            while i + 4 < n {
                let l = _mm_loadu_ps(src.as_ptr().add(row + i - 1));
                let c = _mm_loadu_ps(src.as_ptr().add(row + i));
                let r = _mm_loadu_ps(src.as_ptr().add(row + i + 1));
                let v = _mm_mul_ps(_mm_add_ps(_mm_add_ps(l, c), r), third);
                _mm_storeu_ps(dst.as_mut_ptr().add(row + i), v);
                i += 4;
            }
            while i < n - 1 {
                dst[row + i] = (src[row + i - 1] + src[row + i] + src[row + i + 1]) * (1.0 / 3.0);
                i += 1;
            }
        }
    }

    #[target_feature(enable = "sse4.1")]
    pub unsafe fn blur_cols_sse(src: &[f32], dst: &mut [f32], n: usize) {
        use std::arch::x86_64::*;
        let third = _mm_set1_ps(1.0 / 3.0);
        for j in 0..n {
            let (u, d) = (j.saturating_sub(1) * n, (j + 1).min(n - 1) * n);
            let mut i = 0usize;
            while i + 4 <= n {
                let a = _mm_loadu_ps(src.as_ptr().add(u + i));
                let b = _mm_loadu_ps(src.as_ptr().add(j * n + i));
                let c = _mm_loadu_ps(src.as_ptr().add(d + i));
                let v = _mm_mul_ps(_mm_add_ps(_mm_add_ps(a, b), c), third);
                _mm_storeu_ps(dst.as_mut_ptr().add(j * n + i), v);
                i += 4;
            }
            while i < n {
                dst[j * n + i] = (src[u + i] + src[j * n + i] + src[d + i]) * (1.0 / 3.0);
                i += 1;
            }
        }
    }
}

// ------------------------------------------------------------------ NEON
#[cfg(target_arch = "aarch64")]
mod neon {
    use super::*;
    use std::arch::aarch64::*;

    #[target_feature(enable = "neon")]
    pub unsafe fn diffuse_neon(a: &[f32], b: &mut [f32], n: usize, cell: f32) {
        let den = vdupq_n_f32(2.0 * cell);
        let d0 = vdupq_n_f32(DIFF_D0);
        let ds = vdupq_n_f32(DIFF_DSLOPE);
        let e0 = vdupq_n_f32(REPOSE_SLOPE);
        let e1 = vdupq_n_f32(REPOSE_SLOPE * 1.9);
        let one = vdupq_n_f32(1.0);
        let zero = vdupq_n_f32(0.0);
        let three = vdupq_n_f32(3.0);
        let two = vdupq_n_f32(2.0);
        let maxr = vdupq_n_f32(DIFF_MAX_RATE);
        let q = vdupq_n_f32(0.25);
        for j in 0..n {
            let (j0, j1) = (j.saturating_sub(1), (j + 1).min(n - 1));
            let row = j * n;
            if j == 0 || j + 1 == n {
                for i in 0..n {
                    b[row + i] = neigh_one(a, n, cell, j, i, j0, j1);
                }
                continue;
            }
            for &i in &[0usize, n - 1] {
                b[row + i] = neigh_one(a, n, cell, j, i, j0, j1);
            }
            let mut i = 1usize;
            while i + 4 < n {
                let ip = a.as_ptr().add(row + i);
                let left = vld1q_f32(ip.sub(1));
                let right = vld1q_f32(ip.add(1));
                let down = vld1q_f32(a.as_ptr().add(j1 * n + i));
                let up = vld1q_f32(a.as_ptr().add(j0 * n + i));
                let cur = vld1q_f32(ip);
                let dx = vdivq_f32(vsubq_f32(right, left), den);
                let dz = vdivq_f32(vsubq_f32(down, up), den);
                let s = vsqrtq_f32(vaddq_f32(vmulq_f32(dx, dx), vmulq_f32(dz, dz)));
                let t = vmaxq_f32(
                    vminq_f32(vdivq_f32(vsubq_f32(s, e0), vsubq_f32(e1, e0)), one),
                    zero,
                );
                let sm = vmulq_f32(vmulq_f32(t, t), vsubq_f32(three, vmulq_f32(two, t)));
                let rate = vminq_f32(vaddq_f32(d0, vmulq_f32(ds, sm)), maxr);
                let avg = vmulq_f32(
                    vaddq_f32(vaddq_f32(vaddq_f32(left, right), up), down),
                    q,
                );
                let out = vaddq_f32(cur, vmulq_f32(rate, vsubq_f32(avg, cur)));
                vst1q_f32(b.as_mut_ptr().add(row + i), out);
                i += 4;
            }
            while i < n - 1 {
                b[row + i] = neigh_one(a, n, cell, j, i, j0, j1);
                i += 1;
            }
        }
    }

    #[inline]
    fn neigh_one(a: &[f32], n: usize, cell: f32, j: usize, i: usize, j0: usize, j1: usize) -> f32 {
        let k = j * n + i;
        let (i0, i1) = (i.saturating_sub(1), (i + 1).min(n - 1));
        let dx = (a[j * n + i1] - a[j * n + i0]) / ((i1 - i0) as f32 * cell);
        let dz = (a[j1 * n + i] - a[j0 * n + i]) / ((j1 - j0) as f32 * cell);
        let s = (dx * dx + dz * dz).sqrt();
        let rate = (DIFF_D0 + DIFF_DSLOPE * smoothstep(REPOSE_SLOPE, REPOSE_SLOPE * 1.9, s))
            .min(DIFF_MAX_RATE);
        let avg = (a[j * n + i0] + a[j * n + i1] + a[j0 * n + i] + a[j1 * n + i]) * 0.25;
        a[k] + rate * (avg - a[k])
    }

    #[target_feature(enable = "neon")]
    #[allow(clippy::too_many_arguments)] // kernel: buffers independentes
    pub unsafe fn insolation_neon(
        height: &[f32],
        temp0: &[f32],
        temp: &mut [f32],
        n: usize,
        cell: f32,
        sea: f32,
        sun: [f32; 3],
        lapse: f32,
    ) {
        let den = vdupq_n_f32(2.0 * cell);
        let one = vdupq_n_f32(1.0);
        let zero = vdupq_n_f32(0.0);
        let s0 = vdupq_n_f32(sun[0]);
        let s1 = vdupq_n_f32(sun[1]);
        let s2 = vdupq_n_f32(sun[2]);
        let lapse_v = vdupq_n_f32(lapse);
        let gain = vdupq_n_f32(INSOL_GAIN);
        let c060 = vdupq_n_f32(0.60);
        let sea_v = vdupq_n_f32(sea);
        for j in 0..n {
            let (j0, j1) = (j.saturating_sub(1), (j + 1).min(n - 1));
            let row = j * n;
            // linha de borda (j0..j1 = 1 célula): escalar
            if j == 0 || j + 1 == n {
                for i in 0..n {
                    temp[row + i] =
                        ins_one(height, temp0, n, cell, sea, sun, lapse, j, i, j0, j1);
                }
                continue;
            }
            temp[row] = ins_one(height, temp0, n, cell, sea, sun, lapse, j, 0, j0, j1);
            temp[row + n - 1] =
                ins_one(height, temp0, n, cell, sea, sun, lapse, j, n - 1, j0, j1);
            let mut i = 1usize;
            while i + 4 < n {
                let hp = height.as_ptr().add(row + i);
                let left = vld1q_f32(hp.sub(1));
                let right = vld1q_f32(hp.add(1));
                let down = vld1q_f32(height.as_ptr().add(j1 * n + i));
                let up = vld1q_f32(height.as_ptr().add(j0 * n + i));
                let cur = vld1q_f32(hp);
                let dx = vdivq_f32(vsubq_f32(right, left), den);
                let dz = vdivq_f32(vsubq_f32(down, up), den);
                let inv_l = vdivq_f32(
                    one,
                    vsqrtq_f32(vaddq_f32(
                        vaddq_f32(vmulq_f32(dx, dx), one),
                        vmulq_f32(dz, dz),
                    )),
                );
                let n0 = vmulq_f32(vnegq_f32(dx), inv_l);
                let n2 = vmulq_f32(vnegq_f32(dz), inv_l);
                let insol = vaddq_f32(
                    vaddq_f32(vmulq_f32(n0, s0), vmulq_f32(inv_l, s1)),
                    vmulq_f32(n2, s2),
                );
                let above = vmaxq_f32(vsubq_f32(cur, sea_v), zero);
                let out = vaddq_f32(
                    vsubq_f32(vld1q_f32(temp0.as_ptr().add(row + i)), vmulq_f32(lapse_v, above)),
                    vmulq_f32(gain, vsubq_f32(insol, c060)),
                );
                let out = vmaxq_f32(vminq_f32(out, one), zero);
                vst1q_f32(temp.as_mut_ptr().add(row + i), out);
                i += 4;
            }
            while i < n - 1 {
                temp[row + i] = ins_one(height, temp0, n, cell, sea, sun, lapse, j, i, j0, j1);
                i += 1;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn ins_one(
        height: &[f32],
        temp0: &[f32],
        n: usize,
        cell: f32,
        sea: f32,
        sun: [f32; 3],
        lapse: f32,
        j: usize,
        i: usize,
        j0: usize,
        j1: usize,
    ) -> f32 {
        let k = j * n + i;
        let (i0, i1) = (i.saturating_sub(1), (i + 1).min(n - 1));
        let dx = (height[j * n + i1] - height[j * n + i0]) / ((i1 - i0) as f32 * cell);
        let dz = (height[j1 * n + i] - height[j0 * n + i]) / ((j1 - j0) as f32 * cell);
        let inv = 1.0 / (dx * dx + 1.0 + dz * dz).sqrt();
        let nrm = [-dx * inv, inv, -dz * inv];
        let insol = nrm[0] * sun[0] + nrm[1] * sun[1] + nrm[2] * sun[2];
        (temp0[k] - lapse * (height[k] - sea).max(0.0) + INSOL_GAIN * (insol - 0.60)).clamp(0.0, 1.0)
    }

    #[target_feature(enable = "neon")]
    pub unsafe fn blur_rows_neon(src: &[f32], dst: &mut [f32], n: usize) {
        let third = vdupq_n_f32(1.0 / 3.0);
        for j in 0..n {
            let row = j * n;
            dst[row] = (src[row] + src[row] + src[row + 1]) * (1.0 / 3.0);
            dst[row + n - 1] =
                (src[row + n - 2] + src[row + n - 1] + src[row + n - 1]) * (1.0 / 3.0);
            let mut i = 1usize;
            while i + 4 < n {
                let l = vld1q_f32(src.as_ptr().add(row + i - 1));
                let c = vld1q_f32(src.as_ptr().add(row + i));
                let r = vld1q_f32(src.as_ptr().add(row + i + 1));
                let v = vmulq_f32(vaddq_f32(vaddq_f32(l, c), r), third);
                vst1q_f32(dst.as_mut_ptr().add(row + i), v);
                i += 4;
            }
            while i < n - 1 {
                dst[row + i] = (src[row + i - 1] + src[row + i] + src[row + i + 1]) * (1.0 / 3.0);
                i += 1;
            }
        }
    }

    #[target_feature(enable = "neon")]
    pub unsafe fn blur_cols_neon(src: &[f32], dst: &mut [f32], n: usize) {
        let third = vdupq_n_f32(1.0 / 3.0);
        for j in 0..n {
            let (u, d) = (j.saturating_sub(1) * n, (j + 1).min(n - 1) * n);
            let mut i = 0usize;
            while i + 4 <= n {
                let a = vld1q_f32(src.as_ptr().add(u + i));
                let b = vld1q_f32(src.as_ptr().add(j * n + i));
                let c = vld1q_f32(src.as_ptr().add(d + i));
                let v = vmulq_f32(vaddq_f32(vaddq_f32(a, b), c), third);
                vst1q_f32(dst.as_mut_ptr().add(j * n + i), v);
                i += 4;
            }
            while i < n {
                dst[j * n + i] = (src[u + i] + src[j * n + i] + src[d + i]) * (1.0 / 3.0);
                i += 1;
            }
        }
    }
}

// ------------------------------------------------------------------ dispatch
/// Difusão de talude com a melhor ISA disponível (escalar em `n < 4`).
pub fn diffuse(a: &[f32], b: &mut [f32], n: usize, cell: f32) {
    if n < 4 {
        diffuse_scalar(a, b, n, cell);
        return;
    }
    match backend() {
        #[cfg(target_arch = "x86_64")]
        Backend::Avx2 => unsafe { x86::diffuse_avx2(a, b, n, cell) },
        #[cfg(target_arch = "x86_64")]
        Backend::Sse41 => unsafe { x86::diffuse_sse(a, b, n, cell) },
        #[cfg(target_arch = "aarch64")]
        Backend::Neon => unsafe { neon::diffuse_neon(a, b, n, cell) },
        _ => diffuse_scalar(a, b, n, cell),
    }
}

/// Insolação por aspecto com a melhor ISA disponível (escalar em `n < 4`).
#[allow(clippy::too_many_arguments)]
pub fn insolation(
    height: &[f32],
    temp0: &[f32],
    temp: &mut [f32],
    n: usize,
    cell: f32,
    sea: f32,
    sun: [f32; 3],
    lapse: f32,
) {
    if n < 4 {
        insolation_scalar(height, temp0, temp, n, cell, sea, sun, lapse);
        return;
    }
    match backend() {
        #[cfg(target_arch = "x86_64")]
        Backend::Avx2 => unsafe {
            x86::insolation_avx2(height, temp0, temp, n, cell, sea, sun, lapse)
        },
        #[cfg(target_arch = "x86_64")]
        Backend::Sse41 => unsafe {
            x86::insolation_sse(height, temp0, temp, n, cell, sea, sun, lapse)
        },
        #[cfg(target_arch = "aarch64")]
        Backend::Neon => unsafe {
            neon::insolation_neon(height, temp0, temp, n, cell, sea, sun, lapse)
        },
        _ => insolation_scalar(height, temp0, temp, n, cell, sea, sun, lapse),
    }
}

/// Box blur 3 horizontal com a melhor ISA disponível.
pub fn blur_rows(src: &[f32], dst: &mut [f32], n: usize) {
    if n < 4 {
        blur_rows_scalar(src, dst, n);
        return;
    }
    match backend() {
        #[cfg(target_arch = "x86_64")]
        Backend::Avx2 => unsafe { x86::blur_rows_avx2(src, dst, n) },
        #[cfg(target_arch = "x86_64")]
        Backend::Sse41 => unsafe { x86::blur_rows_sse(src, dst, n) },
        #[cfg(target_arch = "aarch64")]
        Backend::Neon => unsafe { neon::blur_rows_neon(src, dst, n) },
        _ => blur_rows_scalar(src, dst, n),
    }
}

/// Box blur 3 vertical com a melhor ISA disponível.
pub fn blur_cols(src: &[f32], dst: &mut [f32], n: usize) {
    if n < 4 {
        blur_cols_scalar(src, dst, n);
        return;
    }
    match backend() {
        #[cfg(target_arch = "x86_64")]
        Backend::Avx2 => unsafe { x86::blur_cols_avx2(src, dst, n) },
        #[cfg(target_arch = "x86_64")]
        Backend::Sse41 => unsafe { x86::blur_cols_sse(src, dst, n) },
        #[cfg(target_arch = "aarch64")]
        Backend::Neon => unsafe { neon::blur_cols_neon(src, dst, n) },
        _ => blur_cols_scalar(src, dst, n),
    }
}


/// Backend SIMD com despacho em tempo de execução.
pub struct Simd;

/// Instância única do backend SIMD.
pub static SIMD: Simd = Simd;

impl TerrainGenerator for Simd {
    fn name(&self) -> &'static str {
        backend().name()
    }

    fn diffuse(&self, a: &[f32], b: &mut [f32], n: usize, cell: f32) {
        crate::terrain::backends::simd::diffuse(a, b, n, cell);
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
        if radius == 1 {
            crate::terrain::backends::simd::insolation(height, temp0, temp, n, cell, sea, sun, lapse);
        } else {
            // o kernel vetorizado cobre o raio de 1 célula; o raio maior é
            // escalar (mesma fórmula, sem mudar bits)
            insolation_generic(height, temp0, temp, n, cell, sea, sun, lapse, radius);
        }
    }

    fn blur_rows(&self, src: &[f32], dst: &mut [f32], n: usize) {
        crate::terrain::backends::simd::blur_rows(src, dst, n);
    }

    fn blur_cols(&self, src: &[f32], dst: &mut [f32], n: usize) {
        crate::terrain::backends::simd::blur_cols(src, dst, n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;


    fn lcg(seed: &mut u32) -> f32 {
        *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        ((*seed >> 8) as f32) / 16_777_216.0 * 1200.0 - 100.0
    }

    #[test]
    fn kernels_bitexact() {
        let n = 37;
        let cell = 9.37f32;
        let mut seed = 12345u32;
        let a: Vec<f32> = (0..n * n).map(|_| lcg(&mut seed)).collect();
        let temp0: Vec<f32> = (0..n * n).map(|_| lcg(&mut seed) * 0.001).collect();

        let mut b_ref = vec![0.0; n * n];
        diffuse_scalar(&a, &mut b_ref, n, cell);
        let mut b_any = vec![0.0; n * n];
        diffuse(&a, &mut b_any, n, cell);
        assert_eq!(
            b_ref.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            b_any.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            "diffuse divergiu"
        );

        let sun = [-0.55f32, 0.68, 0.48];
        let mut t_ref = vec![0.0; n * n];
        insolation_scalar(&a, &temp0, &mut t_ref, n, cell, 0.0, sun, 0.0065);
        let mut t_any = vec![0.0; n * n];
        insolation(&a, &temp0, &mut t_any, n, cell, 0.0, sun, 0.0065);
        assert_eq!(
            t_ref.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            t_any.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            "insolation divergiu"
        );

        let mut r_ref = vec![0.0; n * n];
        blur_rows_scalar(&a, &mut r_ref, n);
        let mut r_any = vec![0.0; n * n];
        blur_rows(&a, &mut r_any, n);
        assert_eq!(
            r_ref.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            r_any.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            "blur_rows divergiu"
        );

        let mut c_ref = vec![0.0; n * n];
        blur_cols_scalar(&a, &mut c_ref, n);
        let mut c_any = vec![0.0; n * n];
        blur_cols(&a, &mut c_any, n);
        assert_eq!(
            c_ref.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            c_any.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            "blur_cols divergiu"
        );
    }
}
