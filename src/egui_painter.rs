//! Desenho das malhas do egui com o wgpu do render.
//!
//! O `egui-wgpu` oficial ainda depende do wgpu 30 (e o Enki usa o 31), então só
//! o lado de desenho é reimplementado aqui: o egui continua cuidando de
//! layout, texto e widgets, e este módulo converte os `ClippedPrimitive`s em
//! draws do wgpu.

use egui::{ClippedPrimitive, TextureId, TexturesDelta};
use std::collections::HashMap;
use std::ops::Range;

/// Vértice do egui: posição/uv em pontos e cor sRGBA premultiplicada.
///
/// A cor chega como `egui::Color32` (RGBA) e é guardada no u32 little-endian
/// que o shader desempacota.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    pos: [f32; 2],
    uv: [f32; 2],
    color: u32,
}

/// Textura do egui (a fonte é um atlas RGBA) e o bind group dela.
struct Texture {
    _tex: wgpu::Texture,
    bind: wgpu::BindGroup,
}

/// Um trecho da lista de índices com a textura e o recorte (clip) do egui.
struct Draw {
    tex: TextureId,
    range: Range<u32>,
    clip: egui::Rect,
}

/// Pinta a saída do egui num `RenderPass` qualquer (sem profundidade).
pub struct EguiPainter {
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    tex_layout: wgpu::BindGroupLayout,
    local_buf: wgpu::Buffer,
    local_bg: wgpu::BindGroup,
    textures: HashMap<TextureId, Texture>,
    vbuf: Option<(wgpu::Buffer, u64)>,
    ibuf: Option<(wgpu::Buffer, u64)>,
}

impl EguiPainter {
    /// Cria os pipelines para desenhar egui na superfície de `format`.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("egui"),
            source: wgpu::ShaderSource::Wgsl(include_str!("egui.wgsl").into()),
        });

        let local_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("egui-local-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let tex_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("egui-tex-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let local_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("egui-local"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let local_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("egui-local-bind"),
            layout: &local_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: local_buf.as_entire_binding() }],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("egui-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("egui-layout"),
            bind_group_layouts: &[Some(&local_layout), Some(&tex_layout)],
            immediate_size: 0,
        });
        let vb = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Uint32],
        };
        // as cores do egui já vêm premultiplicadas pelo alfa
        let blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("egui-pipe"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[Some(vb)],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                // o egui não é consistente na ordem dos vértices
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        Self {
            pipeline,
            sampler,
            tex_layout,
            local_buf,
            local_bg,
            textures: HashMap::new(),
            vbuf: None,
            ibuf: None,
        }
    }

    /// Aplica as mudanças de textura do egui (fonte e texturas do usuário).
    pub fn update_textures(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, delta: &TexturesDelta) {
        for (id, imgs) in &delta.set {
          for img in imgs {
            let egui::ImageData::Color(col) = &img.image;
            let [w, h] = col.resolution();
            // Color32 não é Pod; as_raw() dá os bytes RGBA na ordem certa
            let data: &[u8] = col.as_raw();
            let size = wgpu::Extent3d {
                width: w as u32,
                height: h as u32,
                depth_or_array_layers: 1,
            };
            let layout = wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * w as u32),
                rows_per_image: Some(h as u32),
            };
            match img.pos {
                // atualização parcial: grava só o retângulo na textura existente
                Some([x, y]) => {
                    let Some(t) = self.textures.get(id) else { continue };
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &t._tex,
                            mip_level: 0,
                            origin: wgpu::Origin3d { x: x as u32, y: y as u32, z: 0 },
                            aspect: wgpu::TextureAspect::All,
                        },
                        data,
                        layout,
                        size,
                    );
                }
                None => {
                    let tex = device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("egui-texture"),
                        size,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                        view_formats: &[],
                        texture_binding_view_dimension: None,
                    });
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &tex,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        data,
                        layout,
                        size,
                    );
                    let view = tex.create_view(&Default::default());
                    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("egui-tex-bind"),
                        layout: &self.tex_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::TextureView(&view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::Sampler(&self.sampler),
                            },
                        ],
                    });
                    self.textures.insert(*id, Texture { _tex: tex, bind });
                }
            }
          }
        }
    }

    /// Desenha as primitivas já tesseladas na tela `screen` (pixels físicos).
    #[allow(clippy::too_many_arguments)] // contextos de desenho + dados do quadro
    pub fn paint(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pass: &mut wgpu::RenderPass<'_>,
        prims: &[ClippedPrimitive],
        screen: [u32; 2],
        pixels_per_point: f32,
        free: &[TextureId],
    ) {
        let mut verts: Vec<Vertex> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let mut draws: Vec<Draw> = Vec::new();
        for ClippedPrimitive { clip_rect, primitive } in prims {
            let egui::epaint::Primitive::Mesh(m) = primitive else { continue };
            if m.indices.is_empty() {
                continue;
            }
            let base = verts.len() as u32;
            for v in &m.vertices {
                verts.push(Vertex {
                    pos: [v.pos.x, v.pos.y],
                    uv: [v.uv.x, v.uv.y],
                    color: u32::from_le_bytes(v.color.to_array()),
                });
            }
            let start = indices.len() as u32;
            indices.extend(m.indices.iter().map(|i| base + i));
            draws.push(Draw { tex: m.texture_id, range: start..indices.len() as u32, clip: *clip_rect });
        }
        if draws.is_empty() {
            return;
        }

        // a shader espera a tela em pontos (as posições dos vértices são pontos)
        let ppp = pixels_per_point.max(1e-3);
        let size = [screen[0] as f32 / ppp, screen[1] as f32 / ppp, 0.0, 0.0];
        queue.write_buffer(&self.local_buf, 0, bytemuck::cast_slice(&size));

        let vbuf = ensure(device, queue, &mut self.vbuf, bytemuck::cast_slice(&verts), wgpu::BufferUsages::VERTEX, "egui-vb");
        let ibuf = ensure(device, queue, &mut self.ibuf, bytemuck::cast_slice(&indices), wgpu::BufferUsages::INDEX, "egui-ib");

        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.local_bg, &[]);
        pass.set_vertex_buffer(0, vbuf.slice(..));
        pass.set_index_buffer(ibuf.slice(..), wgpu::IndexFormat::Uint32);
        for d in &draws {
            let Some(t) = self.textures.get(&d.tex) else { continue };
            // recorte em pontos -> pixels físicos, preso à tela
            let min = d.clip.min * ppp;
            let max = d.clip.max * ppp;
            let x = (min.x.max(0.0) as u32).min(screen[0]);
            let y = (min.y.max(0.0) as u32).min(screen[1]);
            let w = (max.x.max(0.0) as u32).min(screen[0]).saturating_sub(x);
            let h = (max.y.max(0.0) as u32).min(screen[1]).saturating_sub(y);
            if w == 0 || h == 0 {
                continue;
            }
            pass.set_scissor_rect(x, y, w, h);
            pass.set_bind_group(1, &t.bind, &[]);
            pass.draw_indexed(d.range.clone(), 0, 0..1);
        }
        // só depois de desenhar: o egui pode liberar uma textura no mesmo
        // quadro em que ela é usada pela última vez
        for id in free {
            self.textures.remove(id);
        }
    }
}

/// Envia `data` para `slot`, recriando o buffer se ele não couber mais.
fn ensure<'a>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    slot: &'a mut Option<(wgpu::Buffer, u64)>,
    data: &[u8],
    usage: wgpu::BufferUsages,
    label: &str,
) -> &'a wgpu::Buffer {
    let need = data.len() as u64;
    let fits = match slot {
        Some((_, cap)) => *cap >= need,
        None => false,
    };
    if !fits {
        let cap = need.next_power_of_two().max(1024);
        *slot = Some((
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: cap,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            cap,
        ));
    }
    let buf = &slot.as_ref().expect("buffer acabou de ser criado").0;
    queue.write_buffer(buf, 0, data);
    buf
}
