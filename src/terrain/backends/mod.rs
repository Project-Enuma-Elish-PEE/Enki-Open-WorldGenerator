//! Backends do gerador atrás da trait `TerrainGenerator`.
//!
//! - `cpu`: referência escalar portátil;
//! - `simd`: AVX2 / SSE4.1 / NEON com despacho em tempo de execução;
//! - `gpu`: compute WGSL só para os campos climáticos, com verificação e queda
//!   para o CPU.
//!
//! O backend de kernels é escolhido por `WORLDGEN_SIMD` (ou `--simd`); a GPU é
//! ligada por `WORLDGEN_GPU` / `--gpu` / `--no-gpu`. Como todos os kernels
//! reproduzem a mesma ordem de operações, o mundo é bit a bit idêntico.

pub mod cpu;
pub mod gpu;
pub mod simd;

use std::sync::OnceLock;

use super::shape::Shape;

/// Constantes dos kernels de difusão (compartilhadas entre CPU e SIMD).
pub(super) const DIFF_D0: f32 = 0.018;
pub(super) const DIFF_DSLOPE: f32 = 0.55;
pub(super) const REPOSE_SLOPE: f32 = 0.60;
pub(super) const DIFF_MAX_RATE: f32 = 0.45;
pub(super) const INSOL_GAIN: f32 = 0.075;

/// Parâmetros dos campos climáticos calculados na GPU.
#[derive(Clone, Copy)]
pub struct ClimateSpec {
    pub seed: u32,
    pub n: usize,
    pub world: f32,
    pub gain: f32,
    /// (frequência, offset x, offset y, oitavas)
    pub t: (f32, f32, f32, u32),
    pub h: (f32, f32, f32, u32),
    pub d: (f32, f32, f32, u32),
    pub disc_scale: f32,
    pub coast_wobble: f32,
    pub shape: Shape,
    pub aspect: f32,
    pub sides: u32,
    pub round: f32,
}

/// Campos calculados: os três vetores + quais realmente vieram da GPU.
/// Um campo cuja verificação falhar continua válido no CPU (`false`).
pub type Fields = (Vec<f32>, Vec<f32>, Vec<f32>, [bool; 3]);

/// Operações que podem ser aceleradas por um backend.
///
/// O contrato é rígido: todo backend devolve **os mesmos bits** do caminho
/// escalar. É isso que permite trocar CPU/SIMD/GPU sem mudar o mundo.
#[allow(clippy::too_many_arguments)]
pub trait TerrainGenerator: Sync {
    /// Nome do backend de kernels (`scalar`, `avx2`, `sse4.1`, `neon`).
    fn name(&self) -> &'static str;

    /// Difusão não-linear de talude (dois buffers).
    fn diffuse(&self, a: &[f32], b: &mut [f32], n: usize, cell: f32);

    /// Insolação por aspecto com raio em células.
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
    );

    fn blur_rows(&self, src: &[f32], dst: &mut [f32], n: usize);
    fn blur_cols(&self, src: &[f32], dst: &mut [f32], n: usize);

    /// Campos climáticos na GPU. `None` = este backend não tem GPU; o chamador
    /// calcula no CPU. A implementação da GPU já verifica contra o CPU e
    /// devolve, por campo, o que realmente pode ser usado.
    fn climate(&self, spec: &ClimateSpec) -> Option<Fields> {
        let _ = spec;
        None
    }
}

/// Backend de kernels escolhido para o processo (SIMD detectado, ou GPU por
/// cima dele quando habilitada).
pub fn select() -> &'static dyn TerrainGenerator {
    static SEL: OnceLock<&'static dyn TerrainGenerator> = OnceLock::new();
    *SEL.get_or_init(|| {
        let kernels: &'static dyn TerrainGenerator = if simd::backend() == simd::Backend::Scalar {
            &cpu::CPU
        } else {
            &simd::SIMD
        };
        if gpu::enabled() {
            Box::leak(Box::new(gpu::Gpu { kernels }))
        } else {
            kernels
        }
    })
}

/// Liga/desliga a GPU no clima (`--gpu` / `--no-gpu`).
pub fn configure_gpu(on: Option<bool>) {
    gpu::configure(on);
}

/// Loga o backend de kernels uma vez por geração.
pub fn announce() {
    eprintln!("[simd] {}", select().name());
}
