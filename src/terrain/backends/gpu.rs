//! Caminho GPU opcional para o campo climático de baixa frequência.
//!
//! O gerador continua no CPU (a hidrologia, a erosão e os rios são sequenciais),
//! mas o ruído/clima que é paralelo por célula pode rodar num compute shader
//! WGSL. O resultado é **verificado contra o CPU por amostragem determinística**
//! antes de ser usado: qualquer divergência de 1 bit descarta a GPU e o CPU
//! assume, então o mundo gerado é sempre o mesmo.
//!
//! Controle:
//! - padrão (`auto`): usa a GPU se existir adaptador;
//! - `WORLDGEN_GPU=0`: desliga;
//! - `WORLDGEN_GPU=1`: exige GPU (se falhar, cai no CPU avisando).

use crate::terrain::noise::{Fbm, Noise};
use super::{ClimateSpec, Fields, TerrainGenerator};
use std::sync::atomic::{AtomicI8, Ordering};

static MODE: AtomicI8 = AtomicI8::new(-1); // -1 auto, 0 off, 1 on

/// `None` = auto (padrão), `Some(true)` = exigir, `Some(false)` = desligar.
pub fn configure(mode: Option<bool>) {
    let v = match mode {
        None => -1,
        Some(true) => 1,
        Some(false) => 0,
    };
    MODE.store(v, Ordering::Relaxed);
}

/// A GPU está habilitada (auto ou forçada)?
pub(super) fn enabled() -> bool {
    mode() != 0
}

fn mode() -> i8 {
    let m = MODE.load(Ordering::Relaxed);
    if m != -1 {
        return m;
    }
    match std::env::var("WORLDGEN_GPU").ok().as_deref() {
        Some("0") | Some("off") | Some("none") => 0,
        Some("1") | Some("on") => 1,
        _ => -1,
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GP {
    seed: u32,
    n: u32,
    world: f32,
    gain: f32,
    t_freq: f32,
    t_ox: f32,
    t_oy: f32,
    o_t: u32,
    h_freq: f32,
    h_ox: f32,
    h_oy: f32,
    o_h: u32,
    d_freq: f32,
    d_ox: f32,
    d_oy: f32,
    o_d: u32,
    disc_scale: f32,
    coast_wobble: f32,
    pad0: f32,
    pad1: f32,
}

const SAMPLE: usize = 8192;

/// Tenta calcular os três campos na GPU. Retorna `None` se não houver GPU,
/// se o shader falhar ou se a verificação contra o CPU divergir.
pub(super) fn climate_fields(spec: &ClimateSpec) -> Option<Fields> {
    let mode = mode();
    if mode == 0 {
        return None;
    }
    // limite de segurança: acima disso a transferência custa mais que o cálculo
    let nn = spec.n * spec.n;
    if nn > 16_000_000 {
        if mode == 1 {
            eprintln!("[gpu] grade grande demais para o campo na GPU; usando CPU");
        }
        return None;
    }

    let t0 = std::time::Instant::now();
    let out = pollster::block_on(run(spec));
    match out {
        Some((t, h, d, name)) => {
            let force = std::env::var("WORLDGEN_GPU_FORCE").is_ok();
            if force {
                eprintln!(
                    "[gpu] campo climático na GPU SEM verificação (WORLDGEN_GPU_FORCE): o mundo pode diferir do CPU · {} · {:.0} ms",
                    name,
                    t0.elapsed().as_secs_f64() * 1000.0
                );
                return Some((t, h, d, [true; 3]));
            }
            let ok = verify(spec, &t, &h, &d);
            let used: Vec<&str> = ["temp", "umidade", "costa"]
                .iter()
                .zip(ok)
                .filter(|(_, v)| *v)
                .map(|(n, _)| *n)
                .collect();
            let keep = if used.len() == 3 {
                "tudo na GPU".to_string()
            } else if used.is_empty() {
                "nada bateu bit a bit; tudo no CPU".to_string()
            } else {
                format!("{} na GPU; o resto no CPU", used.join(", "))
            };
            eprintln!(
                "[gpu] clima · {} · {} · {:.0} ms",
                name,
                keep,
                t0.elapsed().as_secs_f64() * 1000.0
            );
            Some((t, h, d, ok))
        }
        None => {
            if mode == 1 {
                eprintln!("[gpu] pedida, mas indisponível; usando CPU");
            }
            None
        }
    }
}

async fn run(spec: &ClimateSpec) -> Option<(Vec<f32>, Vec<f32>, Vec<f32>, String)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            ..Default::default()
        })
        .await
        .ok()?;

    let info = adapter.get_info();
    // Adaptadores de software são mais lentos que o CPU neste estágio.
    if info.device_type == wgpu::DeviceType::Cpu && mode() != 1 {
        return None;
    }

    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("enki-compute"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .ok()?;

    let nn = spec.n * spec.n;
    let bytes = (nn * std::mem::size_of::<f32>()) as u64;
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("climate"),
        source: wgpu::ShaderSource::Wgsl(include_str!("climate.wgsl").into()),
    });
    let ci = pollster::block_on(module.get_compilation_info());
    for m in &ci.messages {
        let loc = m
            .location
            .as_ref()
            .map(|l| format!("{}:{}", l.line_number, l.line_position))
            .unwrap_or_else(|| "?".into());
        eprintln!("[gpu] {:?} {}: {}", m.message_type, loc, m.message);
    }
    if !ci.messages.is_empty() {
        return None;
    }
    if let Some(e) = pollster::block_on(scope.pop()) {
        eprintln!("[gpu] shader do clima falhou: {e}");
        return None;
    }

    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("climate-bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });

    let params = GP {
        seed: spec.seed,
        n: spec.n as u32,
        world: spec.world,
        gain: spec.gain,
        t_freq: spec.t.0,
        t_ox: spec.t.1,
        t_oy: spec.t.2,
        o_t: spec.t.3,
        h_freq: spec.h.0,
        h_ox: spec.h.1,
        h_oy: spec.h.2,
        o_h: spec.h.3,
        d_freq: spec.d.0,
        d_ox: spec.d.1,
        d_oy: spec.d.2,
        o_d: spec.d.3,
        disc_scale: spec.disc_scale,
        coast_wobble: spec.coast_wobble,
        pad0: 0.0,
        pad1: 0.0,
    };
    let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("climate-params"),
        size: std::mem::size_of::<GP>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&ubuf, 0, bytemuck::bytes_of(&params));

    // coordenadas exatas do CPU (a divisão da GPU pode diferir 1 ULP e mudar o ruído)
    let inv = 1.0 / (spec.n as f32 - 1.0);
    let mut coords = Vec::with_capacity(6 * spec.n);
    for field in [spec.t, spec.h, spec.d] {
        for i in 0..spec.n {
            let x = (i as f32 * inv) * spec.world;
            coords.push(x / field.0 + field.1);
        }
        for j in 0..spec.n {
            let y = (j as f32 * inv) * spec.world;
            coords.push(y / field.0 + field.2);
        }
    }
    let cbuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("climate-coords"),
        size: (coords.len() * std::mem::size_of::<f32>()) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&cbuf, 0, bytemuck::cast_slice(&coords));

    let make_out = |label: &str| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: bytes,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    };
    let bt = make_out("climate-t");
    let bh = make_out("climate-h");
    let bw = make_out("climate-w");

    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("climate-bg"),
        layout: &layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: bt.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: bh.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 3, resource: bw.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 4, resource: cbuf.as_entire_binding() },
        ],
    });

    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("climate-pl"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("climate-pipe"),
        layout: Some(&pl),
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });

    let mut enc = device.create_command_encoder(&Default::default());
    {
        let mut cp = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("climate-pass"),
            timestamp_writes: None,
        });
        cp.set_pipeline(&pipeline);
        cp.set_bind_group(0, &bind, &[]);
        let g = (spec.n as u32).div_ceil(8);
        cp.dispatch_workgroups(g, g, 1);
    }
    queue.submit([enc.finish()]);

    let read = |buf: &wgpu::Buffer, label: &str| -> Option<Vec<f32>> {
        let stage = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(buf, 0, &stage, 0, bytes);
        queue.submit([enc.finish()]);
        let slice = stage.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        let data = slice.get_mapped_range().ok()?;
        let v: Vec<f32> = bytemuck::cast_slice(&data).to_vec();
        drop(data);
        stage.unmap();
        Some(v)
    };

    let t_sum = read(&bt, "climate-t-read")?;
    let h_sum = read(&bh, "climate-h-read")?;
    let w = read(&bw, "climate-w-read")?;
    // normalização do fBm no CPU (mesma ordem de somas do gerador)
    let nt = fbm_norm(spec.t.3, spec.gain);
    let nh = fbm_norm(spec.h.3, spec.gain);
    let nw = fbm_norm(spec.d.3, spec.gain);
    let unit = |s: f32, norm: f32| (s / norm) * 0.5 + 0.5;
    let t: Vec<f32> = t_sum.iter().map(|&v| unit(v, nt)).collect();
    let h: Vec<f32> = h_sum.iter().map(|&v| unit(v, nh)).collect();
    // o ruído da costa usa fbm cru (sem *0.5+0.5)
    let w: Vec<f32> = w.iter().map(|&v| v / nw).collect();
    // distância ao centro e combinação no CPU (mesmos bits do escalar)
    let inv = 1.0 / (spec.n as f32 - 1.0);
    let mut d = Vec::with_capacity(nn);
    for (k, wk) in w.iter().enumerate().take(nn) {
        let fx = (k % spec.n) as f32 * inv;
        let fy = (k / spec.n) as f32 * inv;
        let dist = super::super::shape::distance(fx - 0.5, fy - 0.5, spec.shape, spec.aspect, spec.sides, spec.round);
        d.push(dist * spec.disc_scale + spec.coast_wobble * wk);
    }
    Some((t, h, d, info.name))
}

fn fbm_norm(octaves: u32, gain: f32) -> f32 {
    let mut amp = 1.0f32;
    let mut norm = 0.0f32;
    for _ in 0..octaves {
        norm += amp;
        amp *= gain;
    }
    norm
}

/// Verificação determinística contra a implementação escalar do CPU,
/// campo a campo (amostra fixa de 8192 células).
fn verify(spec: &ClimateSpec, t: &[f32], h: &[f32], d: &[f32]) -> [bool; 3] {
    let n = spec.n;
    let nn = n * n;
    if t.len() != nn || h.len() != nn || d.len() != nn {
        return [false; 3];
    }
    let mut ok = [true, true, true];
    let noise = Noise::new(spec.seed);
    let inv = 1.0 / (n as f32 - 1.0);
    let step = (nn / SAMPLE).max(1);
    let mut checked = 0usize;
    for k in (0..nn).step_by(step) {
        let i = k % n;
        let j = k / n;
        let fx = i as f32 * inv;
        let fy = j as f32 * inv;
        let x = fx * spec.world;
        let y = fy * spec.world;
        let ft = Fbm { octaves: spec.t.3, lacunarity: 2.0, gain: spec.gain };
        let fh = Fbm { octaves: spec.h.3, lacunarity: 2.0, gain: spec.gain };
        let fd = Fbm { octaves: spec.d.3, lacunarity: 2.0, gain: spec.gain };
        let cpu_t = noise.unit(x / spec.t.0 + spec.t.1, y / spec.t.0 + spec.t.2, ft);
        let cpu_h = noise.unit(x / spec.h.0 + spec.h.1, y / spec.h.0 + spec.h.2, fh);
        let cx = fx - 0.5;
        let cy = fy - 0.5;
        let dist = (cx * cx + cy * cy).sqrt() * 2.0;
        let cpu_d = dist * spec.disc_scale
            + spec.coast_wobble * noise.fbm(x / spec.d.0 + spec.d.1, y / spec.d.0 + spec.d.2, fd);
        let bad = [
            t[k].to_bits() != cpu_t.to_bits(),
            h[k].to_bits() != cpu_h.to_bits(),
            d[k].to_bits() != cpu_d.to_bits(),
        ];
        if bad.iter().any(|v| *v) {
            let names = ["t", "h", "d"];
            let vals = [t[k], h[k], d[k]];
            let cpu = [cpu_t, cpu_h, cpu_d];
            for f in 0..3 {
                if bad[f] {
                    if ok[f] && std::env::var_os("WORLDGEN_GPU_DEBUG").is_some() {
                        eprintln!(
                            "[gpu] {} diverge em k={k}: {:08x} vs {:08x} ({:.9} vs {:.9})",
                            names[f], vals[f].to_bits(), cpu[f].to_bits(), vals[f], cpu[f]
                        );
                    }
                    ok[f] = false;
                }
            }
        }
        checked += 1;
    }
    if checked == 0 {
        [false; 3]
    } else {
        ok
    }
}

/// Backend com compute de GPU no clima, delegando os kernels ao CPU/SIMD.
pub struct Gpu {
    /// Backend (CPU/SIMD) usado nos kernels que não rodam na GPU.
    pub kernels: &'static dyn TerrainGenerator,
}

impl TerrainGenerator for Gpu {
    fn name(&self) -> &'static str {
        self.kernels.name()
    }

    fn diffuse(&self, a: &[f32], b: &mut [f32], n: usize, cell: f32) {
        self.kernels.diffuse(a, b, n, cell);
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
        self.kernels
            .insolation(height, temp0, temp, n, cell, sea, sun, lapse, radius);
    }

    fn blur_rows(&self, src: &[f32], dst: &mut [f32], n: usize) {
        self.kernels.blur_rows(src, dst, n);
    }

    fn blur_cols(&self, src: &[f32], dst: &mut [f32], n: usize) {
        self.kernels.blur_cols(src, dst, n);
    }

    fn climate(&self, spec: &ClimateSpec) -> Option<Fields> {
        climate_fields(spec)
    }
}
