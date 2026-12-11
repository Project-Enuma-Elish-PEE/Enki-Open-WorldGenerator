//! Utilidades pequenas: RNG determinístico, hashes e paralelismo por linhas.

use std::io::Write;
use std::thread;

/// Linha de progresso estruturada (`PROGRESS 0.42 erosao`) com flush imediato:
/// stdout em pipe é block-buffered e pareceria congelado sem isso.
pub(crate) fn progress(frac: f32, stage: &str) {
    println!("PROGRESS {:.2} {}", frac.clamp(0.0, 1.0), stage);
    let _ = std::io::stdout().flush();
}

pub(crate) struct Rng(pub(crate) u32);

impl Rng {
    pub(crate) fn new(seed: u32) -> Self {
        Self(seed ^ 0x9e37_79b9)
    }
    pub(crate) fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    pub(crate) fn f32(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / 16_777_216.0
    }
}

/// hash de 32 bits (desempate aleatório no flood, variação de cor)
#[inline]
pub(crate) fn mix32(k: u32) -> u32 {
    let mut x = k.wrapping_mul(0x9e37_79b1);
    x ^= x >> 15;
    x = x.wrapping_mul(0x85eb_ca77);
    x ^= x >> 13;
    x = x.wrapping_mul(0xc2b2_ae3d);
    x ^= x >> 16;
    x
}

/// hash barato por célula -> 0..1
#[inline]
pub(crate) fn hash01(k: u32) -> f32 {
    (mix32(k) & 0xffff) as f32 / 65535.0
}

/// Roda `f(linha, fatia_da_linha)` em várias threads, por blocos de linhas.
pub(crate) fn par_rows<T: Send>(out: &mut [T], n: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    let threads = thread::available_parallelism().map_or(1, |v| v.get()).max(1);
    let rows = (n + threads - 1) / threads;
    thread::scope(|s| {
        for (c, chunk) in out.chunks_mut(rows * n).enumerate() {
            let f = &f;
            s.spawn(move || {
                for (r, row) in chunk.chunks_mut(n).enumerate() {
                    f(c * rows + r, row);
                }
            });
        }
    });
}

/// Amostragem bilinear em coordenadas de celula (para adveccao do vento).
pub(crate) fn sample_bilinear(field: &[f32], n: usize, fx: f32, fz: f32) -> f32 {
    let max = (n - 1) as f32;
    let fx = fx.clamp(0.0, max);
    let fz = fz.clamp(0.0, max);
    let (i0, j0) = (fx.floor() as usize, fz.floor() as usize);
    let (i1, j1) = ((i0 + 1).min(n - 1), (j0 + 1).min(n - 1));
    let (u, v) = (fx - i0 as f32, fz - j0 as f32);
    let a = field[j0 * n + i0] * (1.0 - u) + field[j0 * n + i1] * u;
    let b = field[j1 * n + i0] * (1.0 - u) + field[j1 * n + i1] * u;
    a * (1.0 - v) + b * v
}
