//! O app completo (desktop e Android): CLI, mundo (geração, cache, streaming),
//! câmera, render 3D e cliente do servidor Temenanki.
//!
//! No desktop o ponto de entrada é `main`; no Android é `android_main`,
//! chamado pela `NativeActivity` (ver `android/`).
//!
//! No Android só o caminho da `NativeActivity` é alcançável: a CLI do desktop
//! (`parse`, `run`, `shot`, `plant`...) continua compilada, mas sem uso.
#![cfg_attr(target_os = "android", allow(dead_code))]

use crate::{client, maps, persist, render, terrain};
#[cfg(target_os = "android")]
use crate::hud::Hud;
use render::{Camera, Renderer};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

/// altura dos olhos acima do chão (m)
const EYE_H: f32 = 1.75;
const GRAVITY: f32 = 22.0;
const JUMP_V: f32 = 6.0;


struct Opts {
    cmd: String,
    p: terrain::Params,
    out: String,
    width: u32,
    height: u32,
    eye: Option<[f32; 3]>,
    target: Option<[f32; 3]>,
    mesh: usize,
    world: f32,
    /// distância de desenho em metros; 0 = automático (andando 9 km, voando o mundo todo)
    view: f32,
    cache: String,
    use_cache: bool,
    /// começa andando no chão (senão começa voando na visão geral; F alterna)
    walk: bool,
    /// velocidade de caminhada em m/s
    speed: f32,
    /// .bin escolhido à mão: carrega exatamente este arquivo, sem checar equivalência
    world_file: Option<String>,
    /// sobrescritas de ajustes finos: `--set chave=valor`
    sets: Vec<(String, String)>,
    /// conecta no Temenanki server em vez de gerar/carregar o mundo local
    connect: Option<String>,
    /// chunks ao redor do spawn ao conectar
    radius: i32,
    /// espécie do preview `plant`
    species: String,
    /// idade (anos efetivos) do preview `plant`
    age: f32,
}

/// Valores padrão (desktop e Android partem daqui).
fn base_opts() -> Opts {
    Opts {
        cmd: "run".into(),
        p: terrain::Params::default(),
        out: "out/".into(),
        width: 1600,
        height: 900,
        eye: None,
        target: None,
        mesh: 1024,
        world: terrain::Params::default().world,
        view: 0.0,
        cache: "cache".into(),
        use_cache: true,
        walk: false,
        speed: 8.0,
        world_file: None,
        sets: Vec::new(),
        connect: None,
        radius: 2,
        species: "BirchTree".into(),
        age: 60.0,
    }
}

fn parse() -> Opts {
    let args: Vec<String> = std::env::args().collect();
    let mut o = base_opts();
    o.cmd = args.get(1).cloned().unwrap_or_else(|| "run".into());
    o.p.droplets = 0; // 0 = automático (proporcional à grade), resolvido depois do laço
    let mut i = 2;
    while i < args.len() {
        // flags sem valor
        match args[i].as_str() {
            "--walk" => {
                o.walk = true;
                i += 1;
                continue;
            }
            "--no-cache" => {
                o.use_cache = false;
                i += 1;
                continue;
            }
            "--no-erode" => {
                std::env::set_var("NO_ERODE", "1");
                i += 1;
                continue;
            }
            "--gpu" => {
                terrain::backends::configure_gpu(Some(true));
                i += 1;
                continue;
            }
            "--no-gpu" => {
                terrain::backends::configure_gpu(Some(false));
                i += 1;
                continue;
            }
            _ => {}
        }
        let v = args.get(i + 1).cloned().unwrap_or_default();
        match args[i].as_str() {
            "--seed" => o.p.seed = v.parse().unwrap_or(7),
            "--size" => o.p.n = v.parse().unwrap_or(1024),
            "--droplets" => o.p.droplets = v.parse().unwrap_or(120_000),
            "--river" => o.p.river = v.parse::<f32>().unwrap_or(1.0).clamp(0.2, 8.0),
            "--sea" => o.p.sea = v.parse().unwrap_or(0.0),
            "--temp" => o.p.temp = v.parse().unwrap_or(0.0),
            "--shape" => match terrain::Shape::parse(&v) {
                Some(sh) => o.p.shape = sh,
                None => eprintln!("[enki] forma desconhecida: {v} (disco|quadrado|retangulo|elipse|poligono)"),
            },
            "--shape-aspect" => o.p.aspect = v.parse::<f32>().unwrap_or(1.0).clamp(0.2, 5.0),
            "--shape-sides" => o.p.sides = v.parse().unwrap_or(6).clamp(3, 12),
            "--shape-round" => o.p.round = v.parse::<f32>().unwrap_or(0.0).clamp(0.0, 1.0),
            "--mesh" => o.mesh = v.parse().unwrap_or(1024),
            "--world" => o.world = v.parse().unwrap_or(28_960.0),
            "--view" => o.view = v.parse().unwrap_or(0.0),
            "--cache" => o.cache = v,
            "--world-file" => o.world_file = if v.trim().is_empty() { None } else { Some(v) },
            "--speed" => o.speed = v.parse().unwrap_or(8.0),
            "--simd" => std::env::set_var("WORLDGEN_SIMD", v),
            "--connect" => o.connect = Some(v),
            "--radius" => o.radius = v.parse().unwrap_or(2).clamp(0, 16),
            "--species" => o.species = v,
            "--age" => o.age = v.parse::<f32>().unwrap_or(60.0).clamp(1.0, 400.0),
            "--set" => match v.split_once('=') {
                Some((k, val)) => o.sets.push((k.trim().to_string(), val.trim().to_string())),
                None => eprintln!("[enki] --set espera chave=valor (recebi {v})"),
            },
            "--out" => o.out = v,
            "--w" => o.width = v.parse().unwrap_or(1600),
            "--h" => o.height = v.parse().unwrap_or(900),
            "--eye" => o.eye = Some(parse3(&v)),
            "--target" => o.target = Some(parse3(&v)),
            _ => {}
        }
        i += 2;
    }
    o.p.world = o.world;
    if o.p.droplets == 0 {
        // ~0,125 gota por célula: a mesma densidade de erosão em qualquer resolução
        // (1500² -> 281 mil; 8192² -> 8,4 milhões)
        o.p.droplets = ((o.p.n as f64) * (o.p.n as f64) * 0.125).min(u32::MAX as f64) as u32;
    }
    o
}

fn parse3(s: &str) -> [f32; 3] {
    let p: Vec<f32> = s.split(',').map(|x| x.trim().parse().unwrap_or(0.0)).collect();
    [p[0], p.get(1).copied().unwrap_or(0.0), p.get(2).copied().unwrap_or(0.0)]
}

/// carrega o mundo do cache em disco; se não houver (ou o gerador/parâmetros
/// mudaram), gera e salva
/// Região em streaming vinda do servidor (para recentralizar ao andar).
#[derive(Clone)]
struct StreamInfo {
    addr: String,
    radius: i32,
    span: usize,
    center: (i32, i32),
}

struct Loaded {
    world: terrain::World,
    stream: Option<StreamInfo>,
    /// props em coordenadas do mundo completo (só no modo --connect)
    props: Vec<client::WireProp>,
}

fn load_or_generate(o: &Opts) -> Loaded {
    // cliente do Temenanki server: baixa os chunks ao redor do spawn
    if let Some(addr) = &o.connect {
        match client::fetch_region(addr, o.radius) {
            Ok(f) => {
                return Loaded {
                    world: f.world,
                    stream: Some(StreamInfo {
                        addr: addr.clone(),
                        radius: o.radius,
                        span: f.info.span,
                        center: f.info.center,
                    }),
                    props: f.props,
                }
            }
            Err(e) => {
                eprintln!("[client] não consegui falar com {addr}: {e}");
                std::process::exit(1);
            }
        }
    }
    // arquivo escolhido à mão: carrega exatamente ele (grade, tamanho e mar vêm do
    // cabeçalho; --seed/--size/--world/--droplets não valem). Nunca gera outro no lugar.
    if let Some(path) = &o.world_file {
        let t = Instant::now();
        match persist::load_file(path) {
            Ok(w) => {
                eprintln!(
                    "[cache] mundo escolhido {path}: {}x{}, {:.1} km, carregado em {:.2}s",
                    w.n,
                    w.n,
                    w.world / 1000.0,
                    t.elapsed().as_secs_f32()
                );
                return Loaded { world: w, stream: None, props: Vec::new() };
            }
            Err(e) => {
                eprintln!("[cache] não consegui carregar {path}: {e}");
                std::process::exit(1);
            }
        }
    }
    if o.use_cache {
        let t = Instant::now();
        match persist::load(&o.cache, &o.p) {
            Ok(Some(w)) => {
                eprintln!(
                    "[cache] mundo carregado de {} em {:.2}s",
                    persist::path_for(&o.cache, &o.p),
                    t.elapsed().as_secs_f32()
                );
                return Loaded { world: w, stream: None, props: Vec::new() };
            }
            Ok(None) => eprintln!("[cache] nenhum cache válido para estes parâmetros, gerando"),
            Err(e) => eprintln!("[cache] erro ao ler ({e}), gerando"),
        }
    }
    eprintln!("[enki] gerando {}x{} seed {}", o.p.n, o.p.n, o.p.seed);
    let t0 = Instant::now();
    let world = terrain::generate(&o.p);
    eprintln!("[enki] terreno em {:.2}s", t0.elapsed().as_secs_f32());
    if o.use_cache {
        match persist::save(&o.cache, &o.p, &world) {
            Ok(p) => eprintln!("[cache] salvo em {p}"),
            Err(e) => eprintln!("[cache] não consegui salvar: {e}"),
        }
    }
    Loaded { world, stream: None, props: Vec::new() }
}

/// Entrada do desktop: parse dos argumentos e comando escolhido.
#[cfg(not(target_os = "android"))]
pub fn main() {
    let o = parse();
    if o.cmd == "params" {
        tuning_params();
        return;
    }
    if o.cmd == "species" {
        for sp in crate::terrain::scatter::SPECIES {
            println!("{}|{:?}", sp.name, sp.kind);
        }
        return;
    }
    if o.cmd == "plant" {
        plant(&o);
        return;
    }
    if let Err(e) = terrain::tuning::init(&o.sets) {
        eprintln!("[enki] configuração inválida: {e}");
        std::process::exit(2);
    }
    let loaded = load_or_generate(&o);
    let world = Arc::new(loaded.world);

    match o.cmd.as_str() {
        "gen" => {} // só gera/atualiza o cache
        "map" => maps::dump_maps(&world, &o.p, &o.out, &o.cache, o.world_file.as_deref()),
        "shot" => {
            let origin = loaded
                .stream
                .as_ref()
                .map(|st| region_origin(st, world.cell_size()))
                .unwrap_or((0.0, 0.0));
            let vis = props_to_inst(&world, &loaded.props, origin);
            shot(world, &o, vis)
        }
        "run" => run(world, &o, loaded.stream, loaded.props),
        other => eprintln!("comandos: gen | map | shot | run | params | species | plant  (recebi {other})"),
    }
}

/// Exporta a malha de uma planta (espécie + idade) em OBJ para o launcher.
fn plant(o: &Opts) {
    use crate::terrain::scatter::{Kind, SPECIES};
    let Some(sp) = SPECIES.iter().find(|s| s.name == o.species) else {
        eprintln!("[plant] espécie desconhecida: {} (use `enki species`)", o.species);
        std::process::exit(1);
    };
    if matches!(sp.kind, Kind::Animal) {
        eprintln!("[plant] {} é animal; o preview é de planta", sp.name);
        std::process::exit(1);
    }
    let a = crate::tree::archetype_for(sp.name);
    let temp01 = (sp.t.0 + sp.t.1) * 0.5;
    let humid = (sp.h.0 + sp.h.1) * 0.5;
    let stage = crate::tree::mu(a.level);
    let mut g = crate::tree::grow(a, sp.name, temp01, humid, stage, 0.8, o.age, o.p.seed ^ 0x51ed_270b);
    if g.mesh.idx.is_empty() && g.tufts.is_empty() {
        eprintln!("[plant] {} não cresce com esse clima", sp.name);
        std::process::exit(1);
    }
    // o OBJ é a árvore completa (madeira + tufos assados); o render instancia
    let tufts = g.tufts;
    crate::tree::bake_tufts(&mut g.mesh, &tufts);
    let dir = o.out.trim_end_matches('/').to_string();
    std::fs::create_dir_all(&dir).unwrap();
    let path = format!("{dir}/{}.obj", sp.name);
    crate::obj::write(std::path::Path::new(&path), &g.mesh, g.wood).unwrap();
    println!("{path}");
    eprintln!(
        "[plant] {} · {:.1} m · copa {:.1} m · {} galhos · {} folhas",
        sp.name, g.height, g.crown, g.branches, g.leaves
    );
}

/// Lista os ajustes finos para interfaces: grupo|chave|tipo|valor padrão.
fn tuning_params() {
    let d = terrain::tuning::Tuning::default();
    for sp in terrain::tuning::specs() {
        println!("{}|{}|{}|{}", sp.group, sp.key, sp.kind, d.get(sp.key).unwrap_or_default());
    }
}

// ---------------------------------------------------------------- mapas 2D
// ---------------------------------------------------------------- gpu comum
fn init_gpu(format: wgpu::TextureFormat, surface: Option<&wgpu::Surface<'_>>) -> Renderer {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: surface,
        force_fallback_adapter: false,
        ..Default::default()
    }))
    .expect("adapter");
    eprintln!("[gpu] {}", adapter.get_info().name);
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("dev"),
        required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
        ..Default::default()
    }))
    .expect("device");
    Renderer::new(device, queue, format)
}

fn srgb_format(f: wgpu::TextureFormat) -> bool {
    matches!(
        f,
        wgpu::TextureFormat::Rgba8UnormSrgb
            | wgpu::TextureFormat::Bgra8UnormSrgb
            | wgpu::TextureFormat::Rgb10a2Unorm
    )
}

fn max_height(w: &terrain::World) -> f32 {
    w.height.iter().fold(0.0f32, |a, &b| a.max(b))
}

/// câmera de visão geral (3/4 a partir do sul, olhando o centro do disco)
fn overview_cam(world_size: f32, hmax: f32) -> Camera {
    let eye = [world_size * 0.50, hmax * 1.1 + world_size * 0.03, -world_size * 0.06];
    let t = [world_size * 0.50, hmax * 0.30, world_size * 0.52];
    let d = [t[0] - eye[0], t[1] - eye[1], t[2] - eye[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    Camera { eye, yaw: d[0].atan2(-d[2]), pitch: (d[1] / len).asin(), fov: 62f32.to_radians() }
}

// ---------------------------------------------------------------- shot
fn shot(world: Arc<terrain::World>, o: &Opts, props: Vec<render::PropInst>) {
    let fmt = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut r = init_gpu(fmt, None);
    eprintln!("[props] {} instâncias no shot", props.len());
    r.set_props(&props);
    r.set_world(world.clone(), o.mesh, o.view);

    let (w, h) = (o.width, o.height);
    let target_tex = r.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("target"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: fmt,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let tview = target_tex.create_view(&Default::default());
    let dview = render::make_depth(&r.device, w, h);

    let cam = match (o.eye, o.target) {
        (Some(eye), Some(t)) => {
            let d = [t[0] - eye[0], t[1] - eye[1], t[2] - eye[2]];
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-3);
            Camera {
                eye,
                yaw: d[0].atan2(-d[2]),
                pitch: (d[1] / len).asin(),
                fov: 62f32.to_radians(),
            }
        }
        // câmera rente ao chão, no spawn: útil para conferir props de perto
        _ if o.walk => {
            let (x, z) = terrain::find_spawn(&world);
            Camera {
                eye: [x, world.ground_at(x, z) + EYE_H, z],
                yaw: 0.7,
                pitch: -0.12,
                fov: 62f32.to_radians(),
            }
        }
        _ => overview_cam(world.world, max_height(&world)),
    };

    let aspect = w as f32 / h as f32;
    let far = world.world * 1.8;
    r.prefetch(&cam, aspect, far); // sem pop-in na captura
    r.render(&tview, &dview, &cam, aspect, far);
    let (drawn, resident) = r.stats();
    eprintln!("[render] {drawn} chunks desenhados · {resident} na GPU");

    // wgpu exige bytes_per_row multiplo de 256; arredonda e usa o passo
    // alinhado também na leitura dos pixels
    let bpr = (w * 4).div_ceil(256) * 256;
    let buf = r.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("read"),
        size: (bpr * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = r.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &target_tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bpr),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    r.queue.submit([enc.finish()]);

    let slice = buf.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    r.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let data = slice.get_mapped_range().expect("map").to_vec();

    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h as usize {
        for x in 0..w as usize {
            let i = y * bpr as usize + x * 4;
            rgb.extend_from_slice(&data[i..i + 3]);
        }
    }
    let path = if o.out.ends_with(".ppm") { o.out.clone() } else { format!("{}shot.ppm", o.out) };
    maps::write_ppm(&path, w as usize, h as usize, &rgb).unwrap();
    eprintln!("[shot] {path}");
}

// ---------------------------------------------------------------- janela
struct App {
    world: Arc<terrain::World>,
    mesh: usize,
    gpu: Option<Renderer>,
    window: Option<Arc<Window>>,
    surface: Option<wgpu::Surface<'static>>,
    config: Option<wgpu::SurfaceConfiguration>,
    depth: Option<wgpu::TextureView>,
    cam: Camera,
    keys: HashSet<KeyCode>,
    last: Instant,
    grabbed: bool,
    world_size: f32,
    // ---- caminhada ----
    walking: bool,
    vy: f32,
    grounded: bool,
    walk_speed: f32,
    speed_mult: f32,
    walk_view: f32,
    fly_view: f32,
    /// tamanho inicial da janela (--w / --h)
    win: (u32, u32),
    // ---- streaming do servidor ----
    stream: Option<StreamInfo>,
    pending: Option<std::sync::mpsc::Receiver<client::Fetched>>,
    /// último chunk pedido: evita repetir o pedido quando a região é limitada
    /// pelo mundo e o centro não se move
    last_req: Option<(i32, i32)>,
    /// props já em coordenadas locais, para desenhar
    props: Vec<render::PropInst>,
    // ---- interface mobile (Android) ----
    /// parâmetros do mundo (para regerar com outro tuning)
    #[cfg(target_os = "android")]
    params: terrain::Params,
    /// HUD do toque e o editor
    #[cfg(target_os = "android")]
    hud: Option<Hud>,
    /// mundo sendo gerado de novo em segundo plano
    #[cfg(target_os = "android")]
    regen: Option<std::sync::mpsc::Receiver<terrain::World>>,
}

/// cor do modelo por tipo (sRGB 0..1)
/// converte props do mundo completo em instâncias locais, assentando cada um
/// na altura real do terreno no ponto e com a altura real da espécie
fn props_to_inst(w: &terrain::World, props: &[client::WireProp], origin: (f32, f32)) -> Vec<render::PropInst> {
    let size = crate::terrain::tuning::tun().scatter_size;
    props
        .iter()
        .map(|q| {
            let (x, z) = (q.x - origin.0, q.z - origin.1);
            // a altura vem do terreno local no ponto exato (o y do servidor é
            // o da célula e pode flutuar em declive)
            render::PropInst {
                species: q.species,
                pos: [x, w.ground_at(x, z) - 0.15, z],
                height: crate::terrain::scatter::species_height(q.species) * q.scale * size,
                rot: q.rot,
            }
        })
        .collect()
}

/// origem (canto noroeste em metros) da região em streaming
fn region_origin(st: &StreamInfo, cell: f32) -> (f32, f32) {
    (
        (st.center.0 - st.radius) as f32 * st.span as f32 * cell,
        (st.center.1 - st.radius) as f32 * st.span as f32 * cell,
    )
}

fn run(world: Arc<terrain::World>, o: &Opts, stream: Option<StreamInfo>, props: Vec<client::WireProp>) {
    let ev = EventLoop::new().expect("event loop");
    run_app(ev, world, o, stream, props);
}

/// Monta a câmera/App e roda o laço de eventos já criado (desktop ou Android).
fn run_app(
    ev: EventLoop<()>,
    world: Arc<terrain::World>,
    o: &Opts,
    stream: Option<StreamInfo>,
    props: Vec<client::WireProp>,
) {
    let world_size = world.world;
    let mut cam = overview_cam(world_size, max_height(&world));

    let walk_view = if o.view > 0.0 { o.view } else { 9_000.0 };
    let fly_view = if o.view > 0.0 { o.view } else { world_size * 1.5 };

    if o.walk {
        let (x, z) = terrain::find_spawn(&world);
        let c = world_size * 0.5;
        cam.eye = [x, world.ground_at(x, z) + EYE_H, z];
        cam.yaw = (c - x).atan2(-(c - z));
        cam.pitch = -0.05;
    }

    let origin = stream.as_ref().map(|st| region_origin(st, world.cell_size())).unwrap_or((0.0, 0.0));
    let vis = props_to_inst(&world, &props, origin);
    eprintln!("[props] {} instâncias no mundo local", vis.len());

    let mut app = App {
        world,
        mesh: o.mesh,
        gpu: None,
        window: None,
        surface: None,
        config: None,
        depth: None,
        cam,
        keys: HashSet::new(),
        last: Instant::now(),
        grabbed: false,
        world_size,
        walking: o.walk,
        vy: 0.0,
        grounded: false,
        walk_speed: o.speed,
        speed_mult: 1.0,
        walk_view,
        fly_view,
        win: (o.width, o.height),
        stream,
        pending: None,
        last_req: None,
        props: vis,
        #[cfg(target_os = "android")]
        params: o.p,
        #[cfg(target_os = "android")]
        hud: None,
        #[cfg(target_os = "android")]
        regen: None,
    };
    ev.run_app(&mut app).expect("run");
}

impl App {
    /// Streaming: pede uma região nova quando o jogador se afasta do centro e
    /// troca o mundo quando ela chega (o mundo inteiro nunca vem de uma vez).
    fn stream_update(&mut self) {
        let Some(st) = self.stream.clone() else { return };
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(f) => {
                    let info = f.info;
                    let span_cell = info.span as f32 * info.cell;
                    // o mundo local mudou de origem: mantém o jogador no mesmo lugar
                    self.cam.eye[0] += (st.center.0 - info.center.0) as f32 * span_cell;
                    self.cam.eye[2] += (st.center.1 - info.center.1) as f32 * span_cell;
                    self.world = Arc::new(f.world);
                    self.stream = Some(StreamInfo { center: info.center, span: info.span, ..st });
                    let origin = region_origin(self.stream.as_ref().unwrap(), self.world.cell_size());
                    self.props = props_to_inst(&self.world, &f.props, origin);
                    eprintln!("[props] {} instâncias no mundo local", self.props.len());
                    let view = self.current_view();
                    if let Some(g) = self.gpu.as_mut() {
                        // descarta a malha antiga; o render reconstrói sob demanda
                        g.set_world(self.world.clone(), self.mesh, view);
                        g.set_props(&self.props);
                    }
                    self.pending = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.pending = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
            return;
        }
        let span_cell = st.span as f32 * self.world.cell_size();
        let lx = (self.cam.eye[0] / span_cell).floor() as i32;
        let lz = (self.cam.eye[2] / span_cell).floor() as i32;
        let abs = (st.center.0 - st.radius + lx, st.center.1 - st.radius + lz);
        if self.last_req == Some(abs) {
            return;
        }
        if (abs.0 - st.center.0).abs().max((abs.1 - st.center.1).abs()) > (st.radius / 2).max(1) {
            self.last_req = Some(abs);
            let (tx, rx) = std::sync::mpsc::channel();
            let (addr, radius) = (st.addr.clone(), st.radius);
            std::thread::spawn(move || {
                if let Ok(v) = client::fetch_region_around(&addr, abs.0, abs.1, radius) {
                    let _ = tx.send(v);
                }
            });
            self.pending = Some(rx);
        }
    }

    fn current_view(&self) -> f32 {
        if self.walking { self.walk_view } else { self.fly_view }
    }

    /// F: alterna entre voar (livre) e andar (colide com o chão)
    fn toggle_walk(&mut self) {
        self.walking = !self.walking;
        self.vy = 0.0;
        self.grounded = false;
        let view = self.current_view();
        if let Some(g) = self.gpu.as_mut() {
            g.set_view(view);
        }
        eprintln!("[modo] {}", if self.walking { "andando (F para voar)" } else { "voando (F para andar)" });
    }

    /// um passo de caminhada: colisão com o chão, subida limitada, gravidade, pulo, água
    fn walk(&mut self, dt: f32, fwd: [f32; 2], right: [f32; 2], axes: [f32; 2], jump: bool, crouch: bool) {
        let w = self.world.clone();
        let lim = w.world - 2.0;

        // direção desejada (analógica: meia inclinação = meia velocidade)
        let mut mv = [
            fwd[0] * axes[1] + right[0] * axes[0],
            fwd[1] * axes[1] + right[1] * axes[0],
        ];

        // velocidade: correr com Shift, mais lento dentro d'água
        let (ex, ez) = (self.cam.eye[0], self.cam.eye[2]);
        let depth_here = (w.water_at(ex, ez) - w.ground_at(ex, ez)).max(0.0);
        let mut spd = self.walk_speed * self.speed_mult;
        if self.keys.contains(&KeyCode::ShiftLeft) {
            spd *= 3.0;
        }
        if crouch {
            spd *= 0.5;
        }
        if depth_here > 0.3 {
            spd *= 0.6;
        }
        if depth_here > 1.2 {
            spd *= 0.6;
        }

        let len = (mv[0] * mv[0] + mv[1] * mv[1]).sqrt();
        if len > 1e-4 {
            let step = spd * dt;
            // mag 1 = velocidade cheia; joystick no meio anda devagar
            let mag = len.min(1.0);
            mv = [mv[0] / len * mag, mv[1] / len * mag];
            // um eixo por vez: encostar numa encosta íngreme desliza em vez de travar
            for (axis, m) in mv.iter().enumerate() {
                let d = m * step;
                if d == 0.0 {
                    continue;
                }
                let (cx, cz) = (self.cam.eye[0], self.cam.eye[2]);
                let (nx, nz) = if axis == 0 { (cx + d, cz) } else { (cx, cz + d) };
                let (nx, nz) = (nx.clamp(2.0, lim), nz.clamp(2.0, lim));
                let climb = w.ground_at(nx, nz) - w.ground_at(cx, cz);
                // sobe até ~56° (1.5 m/m); descer é sempre permitido
                if climb <= 1.5 * d.abs() + 0.05 {
                    self.cam.eye[0] = nx;
                    self.cam.eye[2] = nz;
                }
            }
        }

        // vertical
        let (x, z) = (self.cam.eye[0], self.cam.eye[2]);
        let g = w.ground_at(x, z);
        let wl = w.water_at(x, z);
        // fundo raso: anda no leito; fundo (> 1.2 m): nada, com os olhos logo acima da água
        let eye_h = if crouch { EYE_H * 0.45 } else { EYE_H };
        let target = if wl > g + 1.2 { wl + 0.35 } else { g + eye_h };

        if self.grounded && jump {
            self.vy = JUMP_V;
            self.grounded = false;
        }
        if self.grounded && self.vy <= 0.0 && self.cam.eye[1] - target < 0.8 {
            // cola no chão (descidas e degraus pequenos)
            self.cam.eye[1] = target;
        } else {
            self.vy = (self.vy - GRAVITY * dt).max(-70.0);
            self.cam.eye[1] += self.vy * dt;
        }
        if self.cam.eye[1] <= target {
            self.cam.eye[1] = target;
            self.vy = 0.0;
            self.grounded = true;
        } else if self.cam.eye[1] - target > 0.05 && self.vy != 0.0 {
            self.grounded = false;
        }
    }
}

// ------------------------------------------------------------ Android
/// Ações da interface mobile que mexem no mundo ou no render.
#[cfg(target_os = "android")]
impl App {
    /// Aplica o rascunho do tuning e gera o mundo de novo em segundo plano.
    fn apply_tuning(&mut self) {
        let Some(h) = &mut self.hud else { return };
        terrain::tuning::replace(h.draft.clone());
        h.busy = true;
        let p = self.params;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let w = terrain::generate(&p);
            let _ = tx.send(w);
        });
        self.regen = Some(rx);
    }

    /// Troca o mundo quando a geração em segundo plano termina.
    fn poll_regen(&mut self) {
        let Some(rx) = &self.regen else { return };
        let w = match rx.try_recv() {
            Ok(w) => w,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            // a thread morreu (pânico): libera o HUD em vez de ficar "gerando"
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                if let Some(h) = &mut self.hud {
                    h.busy = false;
                }
                self.regen = None;
                return;
            }
        };
        self.world = Arc::new(w);
        self.world_size = self.world.world;
        let view = self.current_view();
        if let Some(g) = self.gpu.as_mut() {
            g.set_world(self.world.clone(), self.mesh, view);
            // no Android não há streaming: os props do servidor não existem aqui
            g.set_props(&[]);
            self.props.clear();
        }
        if let Some(h) = &mut self.hud {
            h.busy = false;
        }
        self.regen = None;
    }

    /// Gera a planta do editor de natureza e manda para o preview.
    fn regen_plant(&mut self) {
        use crate::terrain::scatter::{Kind, SPECIES};
        let Some(h) = &self.hud else { return };
        let (name, age) = (h.species_name(), h.age());
        let Some(sp) = SPECIES.iter().find(|s| s.name == name) else { return };
        if matches!(sp.kind, Kind::Animal) {
            return;
        }
        let a = crate::tree::archetype_for(sp.name);
        let temp01 = (sp.t.0 + sp.t.1) * 0.5;
        let humid = (sp.h.0 + sp.h.1) * 0.5;
        let stage = crate::tree::mu(a.level);
        let mut g = crate::tree::grow(a, sp.name, temp01, humid, stage, 0.8, age, self.params.seed ^ 0x51ed_270b);
        if g.mesh.idx.is_empty() && g.tufts.is_empty() {
            if let Some(h) = &mut self.hud {
                h.plant_info = format!("{} não cresce com esse clima", sp.name);
            }
            return;
        }
        crate::tree::bake_tufts(&mut g.mesh, &g.tufts);
        let info = format!(
            "{} · {:.1} m · {} triângulos · {} anos",
            sp.name,
            g.height,
            g.mesh.idx.len() / 3,
            age as u32
        );
        if let Some(r) = self.gpu.as_mut() {
            r.set_plant(&g.mesh, g.wood, g.height, g.crown);
        }
        if let Some(h) = &mut self.hud {
            h.plant_info = info;
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, ev: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Enki OWG — mundo 3D")
            .with_inner_size(winit::dpi::PhysicalSize::new(self.win.0, self.win.1));
        let window = Arc::new(ev.create_window(attrs).expect("janela"));
        let size = window.inner_size();

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance.create_surface(Arc::clone(&window)).expect("surface");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .expect("adapter");
        eprintln!("[gpu] {}", adapter.get_info().name);
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("dev"),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .expect("device");

        let mut config = surface.get_default_config(&adapter, size.width, size.height).expect("cfg");
        if let Some(srgb) = surface
            .get_capabilities(&adapter)
            .formats
            .iter()
            .copied()
            .find(|&f| srgb_format(f))
        {
            config.format = srgb;
        }
        surface.configure(&device, &config);
        let mut renderer = Renderer::new(device, queue, config.format);
        renderer.set_world(self.world.clone(), self.mesh, self.current_view());

        self.depth = Some(render::make_depth(&renderer.device, size.width, size.height));
        // interface mobile: HUD de toque + editor, desenhados pelo egui
        #[cfg(target_os = "android")]
        {
            self.hud = Some(Hud::new(&window, &renderer.device, config.format));
        }
        self.gpu = Some(renderer);
        self.config = Some(config);
        self.surface = Some(surface);
        self.window = Some(window);

        // o cursor só é capturado quando o usuário clica; Esc libera
        if let Some(win) = self.window.as_ref() {
            win.set_cursor_visible(true);
        }
        eprintln!("[controles] WASD move · Shift corre · Espaço pula (andando) / sobe (voando) · Ctrl desce (voando)");
        eprintln!("[controles] F alterna andar/voar · roda do mouse muda a velocidade · clique captura o mouse · Esc libera/sai");
    }

    fn device_event(&mut self, _ev: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event {
            if self.grabbed {
                self.cam.yaw += delta.0 as f32 * 0.0022;
                self.cam.pitch -= delta.1 as f32 * 0.0022;
                self.cam.pitch = self.cam.pitch.clamp(-1.45, 1.45);
            }
        }
    }

    fn window_event(&mut self, ev: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // no jogo os toques alimentam o HUD (joystick + arrastar, vários dedos);
        // no editor vão para o egui, que tem os widgets
        #[cfg(target_os = "android")]
        if let (Some(h), Some(win)) = (self.hud.as_mut(), self.window.as_ref()) {
            match &event {
                WindowEvent::Touch(t) if !h.editor => h.touch(t),
                _ => h.on_event(win, &event),
            }
        }
        match event {
            WindowEvent::CloseRequested => ev.exit(),
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    match event.state {
                        ElementState::Pressed => {
                            if code == KeyCode::Escape && self.grabbed {
                                self.grabbed = false;
                                if let Some(win) = self.window.as_ref() {
                                    let _ = win.set_cursor_grab(CursorGrabMode::None);
                                    win.set_cursor_visible(true);
                                }
                            } else if code == KeyCode::Escape {
                                ev.exit();
                            }
                            if code == KeyCode::KeyF && !event.repeat {
                                self.toggle_walk();
                            }
                            self.keys.insert(code);
                        }
                        ElementState::Released => {
                            self.keys.remove(&code);
                        }
                    }
                }
            }
            WindowEvent::Focused(false) => {
                // perdeu o foco (Alt+Tab, clicou fora): libera o mouse e solta as teclas
                self.grabbed = false;
                self.keys.clear();
                if let Some(win) = self.window.as_ref() {
                    let _ = win.set_cursor_grab(CursorGrabMode::None);
                    win.set_cursor_visible(true);
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: winit::event::MouseButton::Left, .. } => {
                if !self.grabbed {
                    if let Some(win) = self.window.as_ref() {
                        // tenta Locked (esconde e prende); se falhar, Confined (só prende na janela)
                        let grab = win
                            .set_cursor_grab(CursorGrabMode::Locked)
                            .or_else(|_| win.set_cursor_grab(CursorGrabMode::Confined));
                        if grab.is_ok() {
                            win.set_cursor_visible(false);
                            self.grabbed = true;
                        }
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let notches = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                };
                self.speed_mult = (self.speed_mult * 1.2f32.powf(notches)).clamp(0.05, 200.0);
                eprintln!("[velocidade] x{:.2}", self.speed_mult);
            }
            WindowEvent::Resized(size) => {
                if let (Some(cfg), Some(s), Some(g)) = (self.config.as_mut(), self.surface.as_ref(), self.gpu.as_ref()) {
                    if size.width > 0 && size.height > 0 {
                        cfg.width = size.width;
                        cfg.height = size.height;
                        s.configure(&g.device, cfg);
                        self.depth = Some(render::make_depth(&g.device, size.width, size.height));
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                self.stream_update();
                #[cfg(target_os = "android")]
                self.poll_regen();
                let now = Instant::now();
                let dt = (now - self.last).as_secs_f32().min(0.1);
                self.last = now;

                // vira a câmera com o arrasto do dedo
                #[cfg(target_os = "android")]
                if let Some(h) = &mut self.hud {
                    let d = h.take_look();
                    self.cam.yaw += d.x;
                    self.cam.pitch = (self.cam.pitch - d.y).clamp(-1.45, 1.45);
                }
                // botão Voar/Andar: alterna o modo no toque
                #[cfg(target_os = "android")]
                if self.hud.as_mut().is_some_and(|h| std::mem::take(&mut h.toggle_walk)) {
                    self.toggle_walk();
                }

                // entrada combinada: teclado + HUD de toque
                #[cfg(target_os = "android")]
                if let Some(h) = &self.hud {
                    self.speed_mult = h.speed;
                }
                let mut axes = [0.0f32; 2];
                if self.keys.contains(&KeyCode::KeyW) {
                    axes[1] += 1.0;
                }
                if self.keys.contains(&KeyCode::KeyS) {
                    axes[1] -= 1.0;
                }
                if self.keys.contains(&KeyCode::KeyD) {
                    axes[0] += 1.0;
                }
                if self.keys.contains(&KeyCode::KeyA) {
                    axes[0] -= 1.0;
                }
                #[allow(unused_mut)] // os toques que somam só existem no Android
                let mut jump = self.keys.contains(&KeyCode::Space);
                #[allow(unused_mut)]
                let mut crouch = self.keys.contains(&KeyCode::ControlLeft);
                #[cfg(target_os = "android")]
                if let Some(h) = &mut self.hud {
                    axes[0] += h.joy[0];
                    axes[1] += h.joy[1];
                    jump |= h.jump || h.jump_edge;
                    crouch |= h.down;
                    h.jump_edge = false;
                }
                let axes = [axes[0].clamp(-1.0, 1.0), axes[1].clamp(-1.0, 1.0)];

                // eixos horizontais da câmera (normalizados)
                let d = self.cam.dir();
                let flat = (d[0] * d[0] + d[2] * d[2]).sqrt().max(1e-3);
                let fwd = [d[0] / flat, d[2] / flat];
                let right = [-fwd[1], fwd[0]];

                if self.walking {
                    self.walk(dt, fwd, right, axes, jump, crouch);
                } else {
                    // voo livre
                    let mut speed = 260.0 * (self.world_size / 4096.0) * dt * self.speed_mult;
                    if self.keys.contains(&KeyCode::ShiftLeft) {
                        speed *= 6.0;
                    }
                    self.cam.eye[0] += (fwd[0] * axes[1] + right[0] * axes[0]) * speed;
                    self.cam.eye[2] += (fwd[1] * axes[1] + right[1] * axes[0]) * speed;
                    if jump {
                        self.cam.eye[1] += speed;
                    }
                    if crouch {
                        self.cam.eye[1] -= speed;
                    }
                }

                // interface mobile (egui): HUD ou editor, e as ações pedidas
                #[cfg(target_os = "android")]
                let ui_frame = if self.hud.is_some() {
                    let walking = self.walking;
                    let win = self.window.clone().unwrap();
                    let (frame, act) = self.hud.as_mut().unwrap().run(&win, walking);
                    if act.apply_tuning {
                        self.apply_tuning();
                    }
                    if act.regen_plant {
                        self.regen_plant();
                    }
                    Some(frame)
                } else {
                    None
                };

                // a orientação segue o modo: jogo em paisagem, editor em retrato
                #[cfg(target_os = "android")]
                if let Some(open) = self.hud.as_mut().and_then(|h| h.editor_changed()) {
                    use winit::platform::android::ActiveEventLoopExtAndroid;
                    set_orientation(ev.android_app(), !open);
                }

                #[cfg(target_os = "android")]
                let (editor, nature) =
                    self.hud.as_ref().map(|h| (h.editor, h.plant_preview())).unwrap_or((false, false));
                #[cfg(not(target_os = "android"))]
                let (editor, nature) = (false, false);

                if let (Some(s), Some(g), Some(cfg), Some(depth)) =
                    (self.surface.as_ref(), self.gpu.as_mut(), self.config.as_ref(), self.depth.as_ref())
                {
                    let frame = match s.get_current_texture() {
                        wgpu::CurrentSurfaceTexture::Success(f) => f,
                        wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
                        wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                            s.configure(&g.device, cfg);
                            return;
                        }
                        _ => return,
                    };
                    let view = frame.texture.create_view(&Default::default());
                    if editor {
                        // editor: o mostrador fica na metade de cima e os
                        // controles na de baixo (o painel do egui cobre o resto)
                        let rect = [0.0, 0.0, cfg.width as f32, cfg.height as f32 * 0.5];
                        if nature {
                            let yaw = g.start.elapsed().as_secs_f32() * 0.4;
                            g.render_plant(&view, depth, rect, yaw);
                        } else {
                            g.render_rect(&view, depth, &self.cam, rect[2] / rect[3], self.world_size * 1.8, Some(rect));
                        }
                    } else {
                        g.render(
                            &view,
                            depth,
                            &self.cam,
                            cfg.width as f32 / cfg.height as f32,
                            self.world_size * 1.8,
                        );
                    }
                    // egui por cima do 3D
                    #[cfg(target_os = "android")]
                    if let Some(ui_frame) = &ui_frame {
                        if let Some(h) = &mut self.hud {
                            let mut enc = g.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                                label: Some("egui"),
                            });
                            {
                                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                                    label: Some("egui"),
                                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                        view: &view,
                                        depth_slice: None,
                                        resolve_target: None,
                                        ops: wgpu::Operations {
                                            load: wgpu::LoadOp::Load,
                                            store: wgpu::StoreOp::Store,
                                        },
                                    })],
                                    depth_stencil_attachment: None,
                                    timestamp_writes: None,
                                    occlusion_query_set: None,
                                    multiview_mask: None,
                                });
                                h.paint(&g.device, &g.queue, &mut pass, ui_frame, [cfg.width, cfg.height]);
                            }
                            g.queue.submit([enc.finish()]);
                        }
                    }
                    g.queue.present(frame);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _ev: &ActiveEventLoop) {
        if let Some(w) = self.window.as_ref() {
            w.request_redraw();
        }
    }
}

// ------------------------------------------------------------------ Android
/// Trava a tela em paisagem (jogo) ou retrato (editor) pela `Activity`.
///
/// O manifest já pede paisagem; aqui a orientação é trocada em runtime quando o
/// editor abre/fecha. O `configChanges` do manifest trata a rotação sem recriar
/// a activity, então o estado do app (mundo, planta, sliders) continua.
#[cfg(target_os = "android")]
fn set_orientation(app: &winit::platform::android::activity::AndroidApp, landscape: bool) {
    use jni::objects::{Global, JObject, JValue};
    use jni::{jni_sig, jni_str, JavaVM};
    // ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE = 6, SENSOR_PORTRAIT = 7
    let o = if landscape { 6 } else { 7 };
    // SAFETY: a VM e a Activity vêm da android-activity e vivem enquanto o app
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let r = vm.attach_current_thread(|env| -> Result<(), jni::errors::Error> {
        let raw = app.activity_as_ptr() as jni::sys::jobject;
        // SAFETY: global ref da Activity, válido enquanto o app existir
        let activity = unsafe { env.as_cast_raw::<Global<JObject>>(&raw)? };
        env.call_method(
            &*activity,
            jni_str!("setRequestedOrientation"),
            jni_sig!("(I)V"),
            &[JValue::Int(o)],
        )?;
        Ok(())
    });
    if let Err(e) = r {
        eprintln!("[android] não consegui trocar a orientação: {e}");
    }
}

/// Opções do app Android: mundo menor (celular) e sem streaming por enquanto.
#[cfg(target_os = "android")]
fn mobile_opts() -> Opts {
    let mut o = base_opts();
    o.p.n = 256;
    o.p.droplets = ((o.p.n * o.p.n) as f64 * 0.125) as u32;
    o.walk = true;
    o
}

/// Entrada do Android (`NativeActivity` do winit): o mundo é gerado na memória
/// (sem cache em disco) e entra no mesmo laço de render do desktop.
#[cfg(target_os = "android")]
#[no_mangle]
pub fn android_main(app: winit::platform::android::activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    android_logger::init_once(
        android_logger::Config::default().with_max_level(log::LevelFilter::Info),
    );
    let o = mobile_opts();
    let _ = terrain::tuning::init(&o.sets);
    let world = Arc::new(terrain::generate(&o.p));
    let ev = EventLoop::builder()
        .with_android_app(app)
        .build()
        .expect("event loop android");
    run_app(ev, world, &o, None, Vec::new());
}
