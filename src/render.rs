//! Cena 3D em wgpu: terreno em chunks (LOD por distância, frustum culling e
//! cache lazy), água por chunk, céu, props instanciados e câmera livre.
//!
//! O mundo inteiro fica só na CPU (`Arc<World>`). A GPU recebe apenas os chunks
//! que a câmera enxerga, no LOD certo, construídos sob demanda. Por isso dá para
//! subir bastante o `--mesh`: o custo é por chunk visível, não pelo mundo todo.

use crate::terrain::World;
use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

/// Formato da textura de profundidade dos passes 3D.
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// quads por lado de um chunk, na grade da malha (LOD 0)
const CH: usize = 64;
/// níveis de detalhe: LOD l usa 1 vértice a cada 2^l da malha (CH >> l quads)
const LODS: usize = 5;
/// máximo de chunks (malhas) mantidos na GPU; o resto é descartado (mais antigo primeiro)
const MAX_CACHE: usize = 700;
/// chunks construídos por quadro (evita travadas ao andar)
const BUILD_BUDGET: usize = 24;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
/// Uniform de câmera enviado aos shaders a cada quadro.
pub struct Cam {
    /// Matriz view-projeção.
    pub view_proj: [[f32; 4]; 4],
    /// Posição da câmera (xyz; w livre).
    pub eye: [f32; 4],
    /// Direção do sol (xyz) e intensidade (w).
    pub sun: [f32; 4],
    /// Cor da névoa (xyz) e distância (w).
    pub fog: [f32; 4],
    /// Tempo (s) em x, usado nas animações.
    pub time: [f32; 4],
    /// Vetor "para frente" da câmera.
    pub fwd: [f32; 4],
    /// Vetor "para cima" da câmera.
    pub up: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
/// Vértice do terreno.
pub struct Tv {
    /// Posição.
    pub pos: [f32; 3],
    /// Normal.
    pub nrm: [f32; 3],
    /// Cor.
    pub col: [f32; 3],
}

/// Instância de um modelo de prop: espécie, posição, altura desejada (m) e rotação.
#[derive(Clone, Copy)]
pub struct PropInst {
    /// Índice da espécie (ver `scatter::SPECIES`).
    pub species: u16,
    /// Posição no mundo (metros).
    pub pos: [f32; 3],
    /// Altura desejada (m).
    pub height: f32,
    /// Rotação em torno do eixo Y (rad).
    pub rot: f32,
}

/// Folhagem instanciada de uma variante: uma malha de tufo + matrizes locais.
struct TuftModel {
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
    icount: u32,
    /// matrizes locais (mat4) dos tufos da árvore
    mats: wgpu::Buffer,
    /// quantos tufos por árvore
    count: u32,
}

/// Modelo de uma espécie já na GPU.
struct PropModel {
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
    icount: u32,
    height: f32,
    /// folhagem fora da malha (opcional)
    tuft: Option<TuftModel>,
}

/// Um draw de tufos: instâncias = árvores × tufos por árvore.
/// Malha de uma planta do preview (editor de natureza), em mundo próprio.
struct PlantModel {
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
    icount: u32,
    /// altura da árvore (m), para enquadrar a câmera
    height: f32,
    /// raio de copa (m)
    crown: f32,
}

struct TuftDraw {
    key: u32,
    bind: wgpu::BindGroup,
    instances: u32,
}

/// Matriz local de um tufo: base (u,v,w) do eixo × tamanho + translação.
fn tuft_matrix(t: &crate::tree::Tuft) -> [f32; 16] {
    let w = norm(t.axis);
    let helper = if w[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
    let u = norm(cross(helper, w));
    let v = cross(w, u);
    let s = t.size;
    [
        u[0] * s, u[1] * s, u[2] * s, 0.0,
        v[0] * s, v[1] * s, v[2] * s, 0.0,
        w[0] * s, w[1] * s, w[2] * s, 0.0,
        t.at[0], t.at[1], t.at[2], 1.0,
    ]
}



#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
/// Vértice da água.
pub struct Wv {
    /// Posição.
    pub pos: [f32; 3],
    /// Profundidade (para a cor e a transparência).
    pub depth: f32,
}

// ------------------------------------------------ matemática
/// Normaliza `v` (devolve `v` se ele for quase nulo).
pub fn norm(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
    [v[0] / l, v[1] / l, v[2] / l]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Matriz de projeção perspectiva (`fov_y` vertical, em radianos).
pub fn perspective(fov_y: f32, aspect: f32, znear: f32, zfar: f32) -> [f32; 16] {
    let f = 1.0 / (fov_y * 0.5).tan();
    let nf = 1.0 / (znear - zfar);
    [
        f / aspect, 0.0, 0.0, 0.0,
        0.0, f, 0.0, 0.0,
        0.0, 0.0, zfar * nf, -1.0,
        0.0, 0.0, znear * zfar * nf, 0.0,
    ]
}

/// Matriz de visão olhando de `eye` para `target`.
pub fn look_at(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> [f32; 16] {
    let f = norm([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
    let s = norm(cross(f, up));
    let u = cross(s, f);
    [
        s[0], u[0], -f[0], 0.0,
        s[1], u[1], -f[1], 0.0,
        s[2], u[2], -f[2], 0.0,
        -dot(s, eye), -dot(u, eye), dot(f, eye), 1.0,
    ]
}

/// Multiplica duas matrizes 4x4 (coluna maior).
pub fn mul(a: [f32; 16], b: [f32; 16]) -> [f32; 16] {
    let mut o = [0.0f32; 16];
    for c in 0..4 {
        for r in 0..4 {
            let mut s = 0.0;
            for k in 0..4 {
                s += a[k * 4 + r] * b[c * 4 + k];
            }
            o[c * 4 + r] = s;
        }
    }
    o
}

/// planos do frustum (a,b,c,d), a normal aponta para dentro; profundidade wgpu 0..1
fn frustum(m: &[f32; 16]) -> [[f32; 4]; 6] {
    let row = |i: usize| [m[i], m[4 + i], m[8 + i], m[12 + i]];
    let (r0, r1, r2, r3) = (row(0), row(1), row(2), row(3));
    let add = |a: [f32; 4], b: [f32; 4], s: f32| [a[0] + s * b[0], a[1] + s * b[1], a[2] + s * b[2], a[3] + s * b[3]];
    [add(r3, r0, 1.0), add(r3, r0, -1.0), add(r3, r1, 1.0), add(r3, r1, -1.0), r2, add(r3, r2, -1.0)]
}

/// b = [minx, miny, minz, maxx, maxy, maxz]
fn aabb_visible(planes: &[[f32; 4]; 6], b: &[f32; 6]) -> bool {
    for p in planes {
        let x = if p[0] >= 0.0 { b[3] } else { b[0] };
        let y = if p[1] >= 0.0 { b[4] } else { b[1] };
        let z = if p[2] >= 0.0 { b[5] } else { b[2] };
        if p[0] * x + p[1] * y + p[2] * z + p[3] < 0.0 {
            return false;
        }
    }
    true
}

#[derive(Clone, Copy)]
/// Câmera livre: posição, ângulos e campo de visão.
pub struct Camera {
    /// Posição da câmera.
    pub eye: [f32; 3],
    /// Rotação em torno do eixo Y (rad).
    pub yaw: f32,
    /// Inclinação (rad).
    pub pitch: f32,
    /// Campo de visão vertical (rad).
    pub fov: f32,
}

impl Camera {
    /// Vetor unitário para onde a câmera aponta.
    pub fn dir(&self) -> [f32; 3] {
        let cp = self.pitch.cos();
        [self.yaw.sin() * cp, self.pitch.sin(), -self.yaw.cos() * cp]
    }
    /// Matriz view-projeção para o aspecto e o plano distante dados.
    pub fn view_proj(&self, aspect: f32, far: f32) -> [f32; 16] {
        let d = self.dir();
        let target = [self.eye[0] + d[0], self.eye[1] + d[1], self.eye[2] + d[2]];
        mul(perspective(self.fov, aspect, 0.3, far), look_at(self.eye, target, [0.0, 1.0, 0.0]))
    }
}

/// normal por diferenças centrais com passo `s` células (suaviza nos LODs grossos)
fn normal_at(w: &World, i: usize, j: usize, s: usize) -> [f32; 3] {
    let n = w.n;
    let (i0, i1) = (i.saturating_sub(s), (i + s).min(n - 1));
    let (j0, j1) = (j.saturating_sub(s), (j + s).min(n - 1));
    let cs = w.cell_size();
    let dx = (w.height_at(i1, j) - w.height_at(i0, j)) / ((i1 - i0).max(1) as f32 * cs);
    let dz = (w.height_at(i, j1) - w.height_at(i, j0)) / ((j1 - j0).max(1) as f32 * cs);
    let inv = 1.0 / (dx * dx + 1.0 + dz * dz).sqrt();
    [-dx * inv, inv, -dz * inv]
}

struct ChunkMesh {
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
    icount: u32,
    water: Option<(wgpu::Buffer, wgpu::Buffer, u32)>,
    last: u64,
}

// ------------------------------------------------ renderer
/// Renderizador wgpu: pipelines, cache de chunks e buffers de instâncias.
pub struct Renderer {
    /// Dispositivo wgpu.
    pub device: wgpu::Device,
    /// Fila wgpu (envio de comandos e escritas).
    pub queue: wgpu::Queue,
    /// Instante de criação (base do tempo de animação).
    pub start: Instant,
    terrain_pipe: wgpu::RenderPipeline,
    water_pipe: wgpu::RenderPipeline,
    sky_pipe: wgpu::RenderPipeline,
    cam_buf: wgpu::Buffer,
    cam_bind: wgpu::BindGroup,
    fog: f32,
    // ---- chunks ----
    world: Option<Arc<World>>,
    step: usize,
    nch: usize,
    bounds: Vec<[f32; 6]>,
    cache: HashMap<u32, ChunkMesh>,
    draw: Vec<u32>,
    frame: u64,
    view_dist: f32,
    // ---- props instanciados ----
    prop_pipe: wgpu::RenderPipeline,
    prop_models: HashMap<u32, PropModel>,
    prop_draw: Vec<(u32, wgpu::Buffer, u32)>,
    // ---- tufos instanciados ----
    tuft_pipe: wgpu::RenderPipeline,
    tuft_bgl: wgpu::BindGroupLayout,
    tuft_draw: Vec<TuftDraw>,
    // ---- céu ----
    sky_bind: wgpu::BindGroup,
    /// 1 = skybox carregado; 0 = usa o gradiente procedural
    sky_flag: f32,
    /// planta do preview (editor de natureza)
    plant: Option<PlantModel>,
}

impl Renderer {
    /// Cria o renderizador e todos os pipelines para o `format` da superfície.
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let cam_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cam"),
            size: std::mem::size_of::<Cam>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cam-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let cam_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cam-bind"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: cam_buf.as_entire_binding() }],
        });

        // ---- céu: skybox equiretangular (panorama 2:1) ----
        let sky_path = std::env::var("ENKI_SKY")
            .unwrap_or_else(|_| "assets/sky/kenney/Skyboxes/skybox-day.png".into());
        let (sky_view, sky_flag) = load_sky(&device, &queue, &sky_path);
        let sky_smp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sky-sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let sky_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sky-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sky_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sky-bind"),
            layout: &sky_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: cam_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&sky_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sky_smp) },
            ],
        });
        let sky_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sky-layout"),
            bind_group_layouts: &[Some(&sky_bgl)],
            immediate_size: 0,
        });

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });

        let t_sh = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("terrain"),
            source: wgpu::ShaderSource::Wgsl(include_str!("terrain.wgsl").into()),
        });
        let w_sh = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("water"),
            source: wgpu::ShaderSource::Wgsl(include_str!("water.wgsl").into()),
        });
        let s_sh = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sky"),
            source: wgpu::ShaderSource::Wgsl(include_str!("sky.wgsl").into()),
        });

        let tvb = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Tv>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3],
        };
        let wvb = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Wv>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32],
        };

        let p_sh = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("props"),
            source: wgpu::ShaderSource::Wgsl(include_str!("props.wgsl").into()),
        });
        let prop_pvb = wgpu::VertexBufferLayout {
            array_stride: 24,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
        };
        let prop_ivb = wgpu::VertexBufferLayout {
            array_stride: 32,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![2 => Float32x3, 3 => Float32x2, 4 => Float32x3],
        };
        let prop_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("props-pipe"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &p_sh,
                entry_point: Some("vs"),
                buffers: &[Some(prop_pvb), Some(prop_ivb)],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &p_sh,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        // ---- tufos: uma malha de tufo + storage de árvores e matrizes ----
        let tuft_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tuft-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let tuft_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tuft-layout"),
            bind_group_layouts: &[Some(&bgl), Some(&tuft_bgl)],
            immediate_size: 0,
        });
        let tuft_sh = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tufts"),
            source: wgpu::ShaderSource::Wgsl(include_str!("tufts.wgsl").into()),
        });
        let tuft_pvb = wgpu::VertexBufferLayout {
            array_stride: 24,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
        };
        let tuft_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("tufts-pipe"),
            layout: Some(&tuft_layout),
            vertex: wgpu::VertexState {
                module: &tuft_sh,
                entry_point: Some("vs"),
                buffers: &[Some(tuft_pvb)],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &tuft_sh,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let terrain_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("terrain-pipe"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &t_sh,
                entry_point: Some("vs"),
                buffers: &[Some(tvb)],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &t_sh,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let water_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("water-pipe"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &w_sh,
                entry_point: Some("vs"),
                buffers: &[Some(wvb)],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &w_sh,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let sky_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sky-pipe"),
            layout: Some(&sky_layout),
            vertex: wgpu::VertexState {
                module: &s_sh,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &s_sh,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        Self {
            device,
            queue,
            start: Instant::now(),
            terrain_pipe,
            water_pipe,
            sky_pipe,
            cam_buf,
            cam_bind,
            fog: 0.00016,
            world: None,
            step: 1,
            nch: 0,
            bounds: Vec::new(),
            cache: HashMap::new(),
            draw: Vec::new(),
            frame: 0,
            view_dist: 20_000.0,
            prop_pipe,
            prop_models: HashMap::new(),
            prop_draw: Vec::new(),
            tuft_pipe,
            tuft_bgl,
            tuft_draw: Vec::new(),
            sky_bind,
            sky_flag,
            plant: None,
        }
    }

    /// Distância máxima de desenho (m). <= 0 = mundo inteiro. A névoa acompanha:
    /// no limite a cena já está quase toda em névoa, então o corte não aparece.
    pub fn set_view(&mut self, view_m: f32) {
        let world = self.world.as_ref().map_or(20_000.0, |w| w.world);
        self.view_dist = if view_m > 0.0 { view_m } else { world * 1.5 };
        self.fog = 1.6 / self.view_dist.max(1.0);
    }

    /// Guarda o mundo e prepara a grade de chunks. NÃO sobe nada para a GPU:
    /// os chunks são construídos sob demanda, conforme a câmera os enxerga.
    /// `max_side` = vértices por lado da malha no LOD 0 (o antigo --mesh).
    pub fn set_world(&mut self, w: Arc<World>, max_side: usize, view_m: f32) {
        let n = w.n;
        self.step = (((n - 1) as f32 / max_side.max(2) as f32).ceil() as usize).max(1);
        let quads = (n - 1).div_ceil(self.step);
        self.nch = quads.div_ceil(CH);

        let cs = w.cell_size();
        self.bounds.clear();
        for cz in 0..self.nch {
            for cx in 0..self.nch {
                let i0 = cx * CH * self.step;
                let j0 = cz * CH * self.step;
                let i1 = ((cx + 1) * CH * self.step).min(n - 1);
                let j1 = ((cz + 1) * CH * self.step).min(n - 1);
                let (mut lo, mut hi) = (f32::MAX, f32::MIN);
                for j in j0..=j1 {
                    for i in i0..=i1 {
                        let k = j * n + i;
                        lo = lo.min(w.height[k]);
                        hi = hi.max(w.height[k].max(w.water[k]));
                    }
                }
                self.bounds.push([i0 as f32 * cs, lo - 1.0, j0 as f32 * cs, i1 as f32 * cs, hi + 1.0, j1 as f32 * cs]);
            }
        }
        self.cache.clear();
        self.draw.clear();
        self.world = Some(w);
        self.set_view(view_m);
        eprintln!(
            "[render] malha LOD0 {}x{} (passo {} células) · {}x{} chunks de {} quads · {} LODs · vista {:.0} m",
            quads + 1,
            quads + 1,
            self.step,
            self.nch,
            self.nch,
            CH,
            LODS,
            self.view_dist
        );
    }

    /// (chunks desenhados no último quadro, chunks na GPU)
    pub fn stats(&self) -> (usize, usize) {
        (self.draw.len(), self.cache.len())
    }

    fn make_buf(&self, label: &str, data: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        let b = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: data.len() as u64,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&b, 0, data);
        b
    }

    fn build_chunk(&self, w: &World, cx: usize, cz: usize, lod: usize) -> ChunkMesh {
        let n = w.n;
        let stride = self.step << lod; // células do mundo por quad
        let q = CH >> lod; // quads por lado
        let g = q + 1; // vértices por lado
        let base_i = cx * CH * self.step;
        let base_j = cz * CH * self.step;
        // saia: esconde as frestas entre chunks de LODs diferentes
        let skirt = (w.cell_size() * stride as f32 * 1.5).max(25.0);

        let mut verts: Vec<Tv> = Vec::with_capacity(g * g + 4 * g);
        for b in 0..g {
            for a in 0..g {
                let i = (base_i + a * stride).min(n - 1);
                let j = (base_j + b * stride).min(n - 1);
                let k = w.idx(i, j);
                let (x, z) = w.pos(i, j);
                let c = w.color[k];
                verts.push(Tv {
                    pos: [x, w.height[k], z],
                    nrm: normal_at(w, i, j, stride),
                    col: [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0],
                });
            }
        }
        // índice do t-ésimo vértice da borda e (0=sul 1=norte 2=oeste 3=leste)
        let edge = |e: usize, t: usize| -> usize {
            match e {
                0 => t,
                1 => q * g + t,
                2 => t * g,
                _ => t * g + q,
            }
        };
        let sb = verts.len();
        for e in 0..4 {
            for t in 0..g {
                let mut v = verts[edge(e, t)];
                v.pos[1] -= skirt;
                verts.push(v);
            }
        }

        let mut idx: Vec<u32> = Vec::with_capacity(q * q * 6 + 4 * q * 12);
        for b in 0..q {
            for a in 0..q {
                // fora da forma do mundo: sem terreno (recorte)
                let (i0, j0) = (base_i + a * stride, base_j + b * stride);
                let (i1, j1) = (i0 + stride, j0 + stride);
                let inside = w.mask[w.idx(i0.min(n - 1), j0.min(n - 1))] == 1
                    && w.mask[w.idx(i1.min(n - 1), j0.min(n - 1))] == 1
                    && w.mask[w.idx(i0.min(n - 1), j1.min(n - 1))] == 1
                    && w.mask[w.idx(i1.min(n - 1), j1.min(n - 1))] == 1;
                if !inside {
                    continue;
                }
                let ia = (b * g + a) as u32;
                let ib = ia + 1;
                let ic = ia + g as u32;
                let id = ic + 1;
                idx.extend_from_slice(&[ia, ic, ib, ib, ic, id]);
            }
        }
        // saia dupla face (não depende do sentido do enrolamento)
        for e in 0..4 {
            for t in 0..q {
                let s0 = edge(e, t) as u32;
                let s1 = edge(e, t + 1) as u32;
                let k0 = (sb + e * g + t) as u32;
                let k1 = k0 + 1;
                idx.extend_from_slice(&[s0, k0, s1, s1, k0, k1, s0, s1, k0, s1, k1, k0]);
            }
        }

        // ---- água (só onde há lago; rios ficam pintados no terreno) ----
        let mut wv: Vec<Wv> = Vec::new();
        let mut wmap = vec![-1i32; g * g];
        for b in 0..g {
            for a in 0..g {
                let i0 = base_i + a * stride;
                let j0 = base_j + b * stride;
                let mut best: Option<(f32, f32)> = None;
                // amostra o bloco inteiro: lagos pequenos não somem nos LODs grossos
                for dj in 0..stride {
                    for di in 0..stride {
                        let k = w.idx((i0 + di).min(n - 1), (j0 + dj).min(n - 1));
                        if w.mask[k] == 0 {
                            continue;
                        }
                        if w.river[k] > 0.04 && w.height[k] > 1.0 {
                            continue;
                        }
                        let depth = w.water[k] - w.height[k];
                        if depth > 0.05 && best.is_none_or(|bb| depth > bb.0) {
                            best = Some((depth, w.water[k]));
                        }
                    }
                }
                if let Some((depth, level)) = best {
                    let (x, z) = w.pos(i0.min(n - 1), j0.min(n - 1));
                    wmap[b * g + a] = wv.len() as i32;
                    wv.push(Wv { pos: [x, level + 0.06, z], depth });
                }
            }
        }
        let mut wi: Vec<u32> = Vec::new();
        for b in 0..q {
            for a in 0..q {
                let ids = [wmap[b * g + a], wmap[b * g + a + 1], wmap[(b + 1) * g + a], wmap[(b + 1) * g + a + 1]];
                if ids.iter().any(|&x| x < 0) {
                    continue;
                }
                let (pa, pb, pc, pd) = (ids[0] as u32, ids[1] as u32, ids[2] as u32, ids[3] as u32);
                wi.extend_from_slice(&[pa, pc, pb, pb, pc, pd]);
            }
        }
        let water = if wi.is_empty() {
            None
        } else {
            Some((
                self.make_buf("chunk-wvb", bytemuck::cast_slice(&wv), wgpu::BufferUsages::VERTEX),
                self.make_buf("chunk-wib", bytemuck::cast_slice(&wi), wgpu::BufferUsages::INDEX),
                wi.len() as u32,
            ))
        };

        ChunkMesh {
            vb: self.make_buf("chunk-vb", bytemuck::cast_slice(&verts), wgpu::BufferUsages::VERTEX),
            ib: self.make_buf("chunk-ib", bytemuck::cast_slice(&idx), wgpu::BufferUsages::INDEX),
            icount: idx.len() as u32,
            water,
            last: self.frame,
        }
    }

    /// Define os props desenhados. Os modelos de cada espécie são carregados
    /// uma vez e cada prop vira uma instância (sem duplicar geometria).
    pub fn set_props(&mut self, list: &[PropInst]) {
        use std::collections::HashMap as Map;
        self.prop_draw.clear();
        self.tuft_draw.clear();
        if list.is_empty() {
            return;
        }
        // agrupa por (espécie, variante) - árvores têm formas diferentes
        let mut groups: Map<u32, Vec<[f32; 8]>> = Map::new();
        for q in list {
            let kind = crate::terrain::scatter::species_kind(q.species);
            let name = crate::terrain::scatter::species_name(q.species);
            // árvores e arbustos saem do gerador modular (o cancro fica no OBJ)
            let modular = match kind {
                crate::terrain::scatter::Kind::Tree => true,
                crate::terrain::scatter::Kind::Bush => name != "Cactus",
                _ => false,
            };
            let variant = if kind == crate::terrain::scatter::Kind::Tree {
                ((q.rot * 7919.0) as u32) & 3
            } else if modular {
                ((q.rot * 7919.0) as u32) & 1
            } else {
                0
            };
            let key = q.species as u32 | (variant << 16);
            let mdl = match self.prop_models.get(&key) {
                Some(m) => m,
                None => {
                    // folhagem instanciada (só o gerador modular produz tufos)
                    let mut tufts: Vec<crate::tree::Tuft> = Vec::new();
                    let m = if modular {
                        // planta modular calculada: idade pela variante
                        let a = crate::tree::archetype_for(name);
                        let sp = &crate::terrain::scatter::SPECIES[q.species as usize];
                        let temp01 = (sp.t.0 + sp.t.1) * 0.5;
                        let humid = (sp.h.0 + sp.h.1) * 0.5;
                        let stage = crate::tree::mu(a.level);
                        let age = if kind == crate::terrain::scatter::Kind::Tree {
                            25.0 + variant as f32 * 30.0
                        } else {
                            10.0 + variant as f32 * 6.0
                        };
                        let g = crate::tree::grow(a, name, temp01, humid, stage, 0.8, age, key ^ 0x51ed_270b);
                        tufts = g.tufts;
                        g.mesh
                    } else {
                        let Some(path) = crate::terrain::scatter::model_obj(name) else { continue };
                        match crate::obj::load(&path) {
                            Ok(m) => m,
                            Err(_) => continue,
                        }
                    };
                    if m.idx.is_empty() {
                        continue;
                    }
                    // modelo: posição + normal (6 floats por vértice)
                    let mut data: Vec<f32> = Vec::with_capacity(m.pos.len() * 6);
                    for (p, n) in m.pos.iter().zip(m.nrm.iter()) {
                        data.extend_from_slice(&[p[0], p[1], p[2], n[0], n[1], n[2]]);
                    }
                    let vb = self.make_buf("prop-model-vb", bytemuck::cast_slice(&data), wgpu::BufferUsages::VERTEX);
                    let ib = self.make_buf("prop-model-ib", bytemuck::cast_slice(&m.idx), wgpu::BufferUsages::INDEX);
                    // tufo canônico + matrizes locais: a variante não guarda folha assada
                    let tuft = if tufts.is_empty() {
                        None
                    } else {
                        let tm = crate::tree::tuft_mesh(key ^ 0x2545_f491);
                        let mut td: Vec<f32> = Vec::with_capacity(tm.pos.len() * 6);
                        for (p, n) in tm.pos.iter().zip(tm.nrm.iter()) {
                            td.extend_from_slice(&[p[0], p[1], p[2], n[0], n[1], n[2]]);
                        }
                        let tvb = self.make_buf("tuft-vb", bytemuck::cast_slice(&td), wgpu::BufferUsages::VERTEX);
                        let tib = self.make_buf("tuft-ib", bytemuck::cast_slice(&tm.idx), wgpu::BufferUsages::INDEX);
                        let mats: Vec<[f32; 16]> = tufts.iter().map(tuft_matrix).collect();
                        let mb = self.make_buf("tuft-mats", bytemuck::cast_slice(&mats), wgpu::BufferUsages::STORAGE);
                        Some(TuftModel { vb: tvb, ib: tib, icount: tm.idx.len() as u32, mats: mb, count: tufts.len() as u32 })
                    };
                    self.prop_models.insert(
                        key,
                        PropModel { vb, ib, icount: m.idx.len() as u32, height: m.height(), tuft },
                    );
                    self.prop_models.get(&key).unwrap()
                }
            };
            let s = q.height / mdl.height.max(1e-4);
            let hsh = ((q.species as u32).wrapping_mul(0x9e37_79b1) >> 16 & 255) as f32 / 255.0;
            let shade = 0.72 + 0.55 * hsh;
            let kind = crate::terrain::scatter::species_kind(q.species);
            let base: [f32; 3] = match kind {
                crate::terrain::scatter::Kind::Tree => [0.20, 0.38, 0.17],
                crate::terrain::scatter::Kind::Bush => [0.32, 0.42, 0.17],
                crate::terrain::scatter::Kind::Grass => [0.52, 0.58, 0.26],
                crate::terrain::scatter::Kind::Rock => [0.46, 0.45, 0.43],
                crate::terrain::scatter::Kind::Animal => [0.62, 0.40, 0.20],
            };
            let col = [base[0] * shade, base[1] * shade, base[2] * shade];
            let raw = groups.entry(key).or_default();
            raw.push([q.pos[0], q.pos[1], q.pos[2], q.rot, s, col[0], col[1], col[2]]);
        }
        let mut ids: Vec<u32> = groups.keys().copied().collect();
        ids.sort_unstable();
        let mut total = 0u32;
        for id in ids {
            let raw = &groups[&id];
            // o mesmo buffer é vértice (madeira) e storage (tufos)
            let ibuf = self.make_buf(
                "prop-inst",
                bytemuck::cast_slice(raw),
                wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
            );
            if let Some(t) = self.prop_models.get(&id).and_then(|m| m.tuft.as_ref()) {
                let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("tuft-bind"),
                    layout: &self.tuft_bgl,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: ibuf.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: t.mats.as_entire_binding() },
                    ],
                });
                self.tuft_draw.push(TuftDraw {
                    key: id,
                    bind,
                    instances: raw.len() as u32 * t.count,
                });
            }
            self.prop_draw.push((id, ibuf, raw.len() as u32));
            total += raw.len() as u32;
        }
        if std::env::var_os("DBG_TIME").is_some() {
            let mut resumo: Vec<String> = self
                .prop_draw
                .iter()
                .map(|(id, _, c)| format!("{}={}", crate::terrain::scatter::species_name((*id & 0xffff) as u16), c))
                .collect();
            resumo.sort();
            eprintln!("[props] {total} instâncias · {}", resumo.join(" "));
            let ti: u32 = self.tuft_draw.iter().map(|d| d.instances).sum();
            eprintln!("[tufts] {} draws · {ti} instâncias de tufo", self.tuft_draw.len());
        }
    }

    /// escolhe os chunks visíveis, constrói os que faltam (até `budget`) e monta a lista de desenho
    fn update(&mut self, cam: &Camera, aspect: f32, far: f32, budget: usize) {
        self.frame += 1;
        self.draw.clear();
        let Some(w) = self.world.clone() else { return };
        let planes = frustum(&cam.view_proj(aspect, far));
        let e = cam.eye;
        let cw = CH as f32 * self.step as f32 * w.cell_size();

        // (distância, chunk, lod)
        let mut wanted: Vec<(f32, u32, usize)> = Vec::new();
        for c in 0..self.nch * self.nch {
            let b = &self.bounds[c];
            if !aabb_visible(&planes, b) {
                continue;
            }
            let dx = (b[0] - e[0]).max(0.0).max(e[0] - b[3]);
            let dy = (b[1] - e[1]).max(0.0).max(e[1] - b[4]);
            let dz = (b[2] - e[2]).max(0.0).max(e[2] - b[5]);
            let d = (dx * dx + dy * dy + dz * dz).sqrt();
            if d > self.view_dist {
                continue;
            }
            let lod = if d < cw { 0 } else { ((d / cw).log2().floor() as i32 + 1).clamp(0, LODS as i32 - 1) as usize };
            wanted.push((d, c as u32, lod));
        }
        wanted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

        let mut built = 0usize;
        for (_, c, lod) in wanted {
            let key = (c << 3) | lod as u32;
            if !self.cache.contains_key(&key) {
                if built < budget {
                    let (cx, cz) = (c as usize % self.nch, c as usize / self.nch);
                    let m = self.build_chunk(&w, cx, cz, lod);
                    self.cache.insert(key, m);
                    built += 1;
                } else {
                    // sem orçamento: usa qualquer LOD desse chunk que já exista
                    let alt = (0..LODS)
                        .filter(|&l| self.cache.contains_key(&((c << 3) | l as u32)))
                        .min_by_key(|&l| (l as i32 - lod as i32).abs());
                    if let Some(l) = alt {
                        let k2 = (c << 3) | l as u32;
                        if let Some(m) = self.cache.get_mut(&k2) {
                            m.last = self.frame;
                        }
                        self.draw.push(k2);
                    }
                    continue;
                }
            }
            if let Some(m) = self.cache.get_mut(&key) {
                m.last = self.frame;
            }
            self.draw.push(key);
        }

        // descarta os mais antigos (nunca os usados neste quadro)
        if self.cache.len() > MAX_CACHE {
            let mut v: Vec<(u64, u32)> = self.cache.iter().map(|(k, m)| (m.last, *k)).collect();
            v.sort();
            let remove = self.cache.len() - MAX_CACHE * 3 / 4;
            for (last, k) in v.into_iter().take(remove) {
                if last == self.frame {
                    break;
                }
                self.cache.remove(&k);
            }
        }
    }

    /// constrói TODOS os chunks visíveis agora (para capturas de tela sem "pop-in")
    pub fn prefetch(&mut self, cam: &Camera, aspect: f32, far: f32) {
        self.update(cam, aspect, far, usize::MAX);
    }

    /// Desenha um quadro na `view` (com `depth`), atualizando os chunks visíveis.
    pub fn render(&mut self, view: &wgpu::TextureView, depth: &wgpu::TextureView, cam: &Camera, aspect: f32, far: f32) {
        self.render_rect(view, depth, cam, aspect, far, None);
    }

    /// Como [`Self::render`], mas desenhando só dentro de `rect` (x, y, w, h em
    /// pixels) quando dado - usado para o preview na metade de cima da tela.
    pub fn render_rect(
        &mut self,
        view: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        cam: &Camera,
        aspect: f32,
        far: f32,
        rect: Option<[f32; 4]>,
    ) {
        let far = far.min(self.view_dist * 1.25 + 500.0);
        self.update(cam, aspect, far, BUILD_BUDGET);

        let vp = cam.view_proj(aspect, far);
        let c = Cam {
            view_proj: [
                [vp[0], vp[1], vp[2], vp[3]],
                [vp[4], vp[5], vp[6], vp[7]],
                [vp[8], vp[9], vp[10], vp[11]],
                [vp[12], vp[13], vp[14], vp[15]],
            ],
            eye: [cam.eye[0], cam.eye[1], cam.eye[2], 0.0],
            sun: [SUN[0], SUN[1], SUN[2], 0.0],
            fog: [self.fog, 0.58, 0.65, 0.74],
            time: [
                self.start.elapsed().as_secs_f32(),
                aspect,
                (cam.fov * 0.5).tan(),
                self.sky_flag,
            ],
            fwd: { let d = cam.dir(); [d[0], d[1], d[2], 0.0] },
            up: [0.0, 1.0, 0.0, 0.0],
        };
        self.queue.write_buffer(&self.cam_buf, 0, bytemuck::bytes_of(&c));

        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.55, g: 0.66, b: 0.78, a: 1.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some([x, y, w, h]) = rect {
                pass.set_viewport(x, y, w.max(1.0), h.max(1.0), 0.0, 1.0);
            }
            pass.set_bind_group(0, &self.cam_bind, &[]);

            pass.set_bind_group(0, &self.sky_bind, &[]);
            pass.set_pipeline(&self.sky_pipe);
            pass.draw(0..3, 0..1);
            pass.set_bind_group(0, &self.cam_bind, &[]);

            pass.set_pipeline(&self.terrain_pipe);
            for key in &self.draw {
                let m = &self.cache[key];
                pass.set_vertex_buffer(0, m.vb.slice(..));
                pass.set_index_buffer(m.ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..m.icount, 0, 0..1);
            }

            // props instanciados: um draw por espécie
            if !self.prop_draw.is_empty() {
                pass.set_pipeline(&self.prop_pipe);
                for (id, ibuf, count) in &self.prop_draw {
                    let m = &self.prop_models[id];
                    pass.set_vertex_buffer(0, m.vb.slice(..));
                    pass.set_vertex_buffer(1, ibuf.slice(..));
                    pass.set_index_buffer(m.ib.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..m.icount, 0, 0..*count);
                }
            }

            // tufos instanciados: uma malha de tufo, N matrizes por árvore
            if !self.tuft_draw.is_empty() {
                pass.set_pipeline(&self.tuft_pipe);
                for td in &self.tuft_draw {
                    let t = self.prop_models[&td.key].tuft.as_ref().unwrap();
                    pass.set_bind_group(1, &td.bind, &[]);
                    pass.set_vertex_buffer(0, t.vb.slice(..));
                    pass.set_index_buffer(t.ib.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..t.icount, 0, 0..td.instances);
                }
            }

            // água de trás para frente (mistura alfa); a lista está do mais perto ao mais longe
            pass.set_pipeline(&self.water_pipe);
            for key in self.draw.iter().rev() {
                if let Some((wvb, wib, wcount)) = &self.cache[key].water {
                    pass.set_vertex_buffer(0, wvb.slice(..));
                    pass.set_index_buffer(wib.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..*wcount, 0, 0..1);
                }
            }
        }
        self.queue.submit([enc.finish()]);
    }

    /// Sobe a malha de uma planta para o preview do editor de natureza.
    ///
    /// Os primeiros `wood` índices são madeira; o resto é folhagem, com cor
    /// diferente (o terrain shader pinta pela cor de cada vértice).
    pub fn set_plant(&mut self, mesh: &crate::obj::Mesh, wood: usize, height: f32, crown: f32) {
        let (mut verts, mut idx) = (Vec::new(), Vec::new());
        for (t, tri) in mesh.idx.chunks(3).enumerate() {
            let col = if t * 3 < wood { [0.45, 0.32, 0.22] } else { [0.22, 0.42, 0.16] };
            for &i in tri {
                let i = i as usize;
                verts.push(Tv { pos: mesh.pos[i], nrm: mesh.nrm[i], col });
                idx.push(idx.len() as u32);
            }
        }
        let vb = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("plant-vb"),
            size: (verts.len() * std::mem::size_of::<Tv>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&vb, 0, bytemuck::cast_slice(&verts));
        let ib = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("plant-ib"),
            size: (idx.len() * std::mem::size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&ib, 0, bytemuck::cast_slice(&idx));
        self.plant = Some(PlantModel { vb, ib, icount: idx.len() as u32, height, crown });
    }

    /// Desenha só a planta do preview em `rect`, com a câmera orbitando em `yaw`.
    pub fn render_plant(&mut self, view: &wgpu::TextureView, depth: &wgpu::TextureView, rect: [f32; 4], yaw: f32) {
        let Some(pl) = &self.plant else { return };
        let (w, h) = (rect[2].max(1.0), rect[3].max(1.0));
        let aspect = w / h;
        let target = [0.0, pl.height * 0.55, 0.0];
        let dist = pl.height.max(pl.crown * 2.0) * 1.6;
        let eye = [yaw.sin() * dist, target[1] + pl.height * 0.15, yaw.cos() * dist];
        let vp = mul(perspective(0.75, aspect, 0.05, dist * 4.0), look_at(eye, target, [0.0, 1.0, 0.0]));
        let c = Cam {
            view_proj: [
                [vp[0], vp[1], vp[2], vp[3]],
                [vp[4], vp[5], vp[6], vp[7]],
                [vp[8], vp[9], vp[10], vp[11]],
                [vp[12], vp[13], vp[14], vp[15]],
            ],
            eye: [eye[0], eye[1], eye[2], 0.0],
            sun: [SUN[0], SUN[1], SUN[2], 0.0],
            // sem névoa: a câmera do preview fica perto do modelo
            fog: [0.00002, 0.62, 0.70, 0.80],
            time: [self.start.elapsed().as_secs_f32(), aspect, (0.75f32 * 0.5).tan(), 0.0],
            fwd: [0.0, 0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0, 0.0],
        };
        self.queue.write_buffer(&self.cam_buf, 0, bytemuck::bytes_of(&c));
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("plant") });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("plant"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.10, g: 0.12, b: 0.14, a: 1.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_viewport(rect[0], rect[1], w, h, 0.0, 1.0);
            // fundo: o mesmo céu do mundo
            pass.set_bind_group(0, &self.sky_bind, &[]);
            pass.set_pipeline(&self.sky_pipe);
            pass.draw(0..3, 0..1);
            // a planta usa o pipeline do terreno (posição, normal e cor por vértice)
            pass.set_bind_group(0, &self.cam_bind, &[]);
            pass.set_pipeline(&self.terrain_pipe);
            pass.set_vertex_buffer(0, pl.vb.slice(..));
            pass.set_index_buffer(pl.ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..pl.icount, 0, 0..1);
        }
        self.queue.submit([enc.finish()]);
    }
}

/// Carrega o panorama do céu (equiretangular). Se falhar, devolve uma textura
/// 1x1 e a flag 0, e o shader volta ao gradiente procedural.
fn load_sky(device: &wgpu::Device, queue: &wgpu::Queue, path: &str) -> (wgpu::TextureView, f32) {
    let img = image::open(path).ok().map(|i| i.to_rgba8());
    let (w, h, data, flag) = match img {
        Some(i) => (i.width(), i.height(), i.into_raw(), 1.0),
        None => {
            eprintln!("[sky] não consegui carregar {path}: usando o gradiente procedural");
            (1, 1, vec![128u8, 150, 170, 255], 0.0)
        }
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("skybox"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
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
        &data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * w),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    if flag > 0.0 {
        eprintln!("[sky] {path} ({w}x{h})");
    }
    (tex.create_view(&Default::default()), flag)
}

/// Direção do sol usada no céu e na iluminação.
pub const SUN: [f32; 3] = [-0.55, 0.62, 0.42];

/// Cria a textura de profundidade do tamanho pedido e devolve a view.
pub fn make_depth(device: &wgpu::Device, w: u32, h: u32) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("depth"),
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
        .create_view(&Default::default())
}
