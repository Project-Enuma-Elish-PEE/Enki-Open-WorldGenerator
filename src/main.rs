use enki::{client, maps, obj, persist, render, terrain};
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
}

fn parse() -> Opts {
    let args: Vec<String> = std::env::args().collect();
    let mut o = Opts {
        cmd: args.get(1).cloned().unwrap_or_else(|| "run".into()),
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
    };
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

fn main() {
    let o = parse();
    if o.cmd == "params" {
        tuning_params();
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
            let vis = build_prop_mesh(&world, &loaded.props, origin, (o.eye.map_or(world.world * 0.5, |e| e[0]), o.eye.map_or(world.world * 0.5, |e| e[2])));
            shot(world, &o, vis)
        }
        "run" => run(world, &o, loaded.stream, loaded.props),
        other => eprintln!("comandos: gen | map | shot | run | params  (recebi {other})"),
    }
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

/// procura, em anéis a partir do centro, um ponto seco, baixo e plano para nascer

// ---------------------------------------------------------------- shot
fn shot(world: Arc<terrain::World>, o: &Opts, props: (Vec<render::Tv>, Vec<u32>)) {
    let fmt = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut r = init_gpu(fmt, None);
    eprintln!("[props] {} vértices no shot", props.0.len());
    r.set_props_mesh(&props.0, &props.1);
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
    let bpr = ((w * 4 + 255) / 256) * 256;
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
    props: (Vec<render::Tv>, Vec<u32>),
}

/// cor do modelo por tipo (sRGB 0..1)
fn kind_color(kind: enki::terrain::scatter::Kind) -> [f32; 3] {
    use enki::terrain::scatter::Kind;
    match kind {
        Kind::Tree => [0.20, 0.38, 0.17],
        Kind::Bush => [0.32, 0.42, 0.17],
        Kind::Grass => [0.52, 0.58, 0.26],
        Kind::Rock => [0.46, 0.45, 0.43],
        Kind::Animal => [0.62, 0.40, 0.20],
    }
}

type ModelCache = std::sync::Mutex<std::collections::HashMap<u16, Option<std::sync::Arc<obj::Mesh>>>>;

fn model_cache() -> &'static ModelCache {
    static C: std::sync::OnceLock<ModelCache> = std::sync::OnceLock::new();
    C.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// carrega o modelo OBJ de uma espécie (uma vez por processo), se os assets
/// estiverem por perto
fn load_species(species: u16) -> Option<std::sync::Arc<obj::Mesh>> {
    let mut cache = model_cache().lock().unwrap();
    if let Some(v) = cache.get(&species) {
        return v.clone();
    }
    let name = enki::terrain::scatter::species_name(species);
    let out = enki::terrain::scatter::model_obj(name).and_then(|path| match obj::load(&path) {
        Ok(m) if !m.idx.is_empty() => Some(std::sync::Arc::new(m)),
        Ok(_) => None,
        Err(e) => {
            eprintln!("[props] {name}: não consegui ler {} ({e})", path.display());
            None
        }
    });
    cache.insert(species, out.clone());
    out
}

/// monta a malha dos props com os modelos reais (um por espécie), assentados
/// na altura do terreno no ponto e escalados para a altura alvo do tipo
fn build_prop_mesh(
    w: &terrain::World,
    props: &[client::WireProp],
    origin: (f32, f32),
    center: (f32, f32),
) -> (Vec<render::Tv>, Vec<u32>) {
    use enki::terrain::scatter::species_kind;
    let dbg = std::env::var_os("DBG_TIME").is_some();
    let t0 = std::time::Instant::now();

    // orçamento: os props mais próximos primeiro, até o limite de vértices
    // (o resto some no horizonte de qualquer jeito)
    const VERT_BUDGET: usize = 4_000_000;
    let mut order: Vec<(f32, usize)> = props
        .iter()
        .enumerate()
        .map(|(i, q)| {
            let (dx, dz) = (q.x - center.0, q.z - center.1);
            (dx * dx + dz * dz, i)
        })
        .collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut chosen: Vec<&client::WireProp> = Vec::new();
    let mut budget = VERT_BUDGET;
    let mut model_v: std::collections::HashMap<u16, usize> = std::collections::HashMap::new();
    for (_, i) in order {
        let q = &props[i];
        let nv = *model_v.entry(q.species).or_insert_with(|| load_species(q.species).map_or(0, |m| m.pos.len()));
        if nv == 0 {
            continue;
        }
        if nv > budget {
            break;
        }
        budget -= nv;
        chosen.push(q);
    }
    let mut verts: Vec<render::Tv> = Vec::with_capacity(VERT_BUDGET.min(chosen.iter().map(|q| model_v[&q.species]).sum::<usize>() + 64));
    let mut idx: Vec<u32> = Vec::with_capacity(verts.capacity() * 3 / 2);
    let mut missing = 0usize;
    for q in chosen {
        let (x, z) = (q.x - origin.0, q.z - origin.1);
        let gy = w.ground_at(x, z) - 0.15;
        let kind = species_kind(q.species);
        let Some(m) = load_species(q.species) else {
            missing += 1;
            continue;
        };
        // altura real da espécie (m), com variação por indivíduo e o multiplicador global
        let real = enki::terrain::scatter::species_height(q.species)
            * enki::terrain::tuning::tun().scatter_size;
        let s = q.scale * real / m.height();
        let (ca, sa) = (q.rot.cos(), q.rot.sin());
        let base = verts.len() as u32;
        // variação de tom por espécie: árvores de biomas diferentes não ficam
        // todas do mesmo verde
        let hsh = ((q.species as u32).wrapping_mul(0x9e37_79b1) >> 16 & 255) as f32 / 255.0;
        let shade = 0.72 + 0.55 * hsh;
        let (by, col) = (m.base_y(), kind_color(kind).map(|c| (c * shade).min(1.0)));
        for (p, n) in m.pos.iter().zip(m.nrm.iter()) {
            let (px, pz) = (p[0] * s, p[2] * s);
            let (nx, nz) = (n[0], n[2]);
            verts.push(render::Tv {
                pos: [x + px * ca + pz * sa, gy + (p[1] - by) * s, z - px * sa + pz * ca],
                nrm: [nx * ca + nz * sa, n[1], -nx * sa + nz * ca],
                col,
            });
        }
        for i in &m.idx {
            idx.push(base + i);
        }
    }
    if missing > 0 {
        eprintln!("[props] {missing} props sem modelo OBJ (ficaram de fora)");
    }
    if dbg {
        eprintln!(
            "[props] malha em {:.2}s · {} vértices · {} modelos distintos",
            t0.elapsed().as_secs_f32(),
            verts.len(),
            model_cache().lock().unwrap().len()
        );
    }
    (verts, idx)
}

/// origem (canto noroeste em metros) da região em streaming
fn region_origin(st: &StreamInfo, cell: f32) -> (f32, f32) {
    (
        (st.center.0 - st.radius) as f32 * st.span as f32 * cell,
        (st.center.1 - st.radius) as f32 * st.span as f32 * cell,
    )
}

fn run(world: Arc<terrain::World>, o: &Opts, stream: Option<StreamInfo>, props: Vec<client::WireProp>) {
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
    let vis = build_prop_mesh(&world, &props, origin, (cam.eye[0], cam.eye[2]));
    eprintln!("[props] {} vértices no mundo local", vis.0.len());

    let ev = EventLoop::new().expect("event loop");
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
                    self.props = build_prop_mesh(&self.world, &f.props, origin, (self.cam.eye[0], self.cam.eye[2]));
                    eprintln!("[props] {} vértices no mundo local", self.props.0.len());
                    let view = self.current_view();
                    if let Some(g) = self.gpu.as_mut() {
                        // descarta a malha antiga; o render reconstrói sob demanda
                        g.set_world(self.world.clone(), self.mesh, view);
                        g.set_props_mesh(&self.props.0, &self.props.1);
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
    fn walk(&mut self, dt: f32, fwd: [f32; 2], right: [f32; 2]) {
        let w = self.world.clone();
        let lim = w.world - 2.0;

        // direção desejada
        let mut mv = [0.0f32; 2];
        if self.keys.contains(&KeyCode::KeyW) {
            mv[0] += fwd[0];
            mv[1] += fwd[1];
        }
        if self.keys.contains(&KeyCode::KeyS) {
            mv[0] -= fwd[0];
            mv[1] -= fwd[1];
        }
        if self.keys.contains(&KeyCode::KeyD) {
            mv[0] += right[0];
            mv[1] += right[1];
        }
        if self.keys.contains(&KeyCode::KeyA) {
            mv[0] -= right[0];
            mv[1] -= right[1];
        }

        // velocidade: correr com Shift, mais lento dentro d'água
        let (ex, ez) = (self.cam.eye[0], self.cam.eye[2]);
        let depth_here = (w.water_at(ex, ez) - w.ground_at(ex, ez)).max(0.0);
        let mut spd = self.walk_speed * self.speed_mult;
        if self.keys.contains(&KeyCode::ShiftLeft) {
            spd *= 3.0;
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
            mv = [mv[0] / len, mv[1] / len];
            // um eixo por vez: encostar numa encosta íngreme desliza em vez de travar
            for axis in 0..2 {
                let d = mv[axis] * step;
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
        let target = if wl > g + 1.2 { wl + 0.35 } else { g + EYE_H };

        if self.grounded && self.keys.contains(&KeyCode::Space) {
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
                let now = Instant::now();
                let dt = (now - self.last).as_secs_f32().min(0.1);
                self.last = now;

                // eixos horizontais da câmera (normalizados)
                let d = self.cam.dir();
                let flat = (d[0] * d[0] + d[2] * d[2]).sqrt().max(1e-3);
                let fwd = [d[0] / flat, d[2] / flat];
                let right = [-fwd[1], fwd[0]];

                if self.walking {
                    self.walk(dt, fwd, right);
                } else {
                    // voo livre
                    let mut speed = 260.0 * (self.world_size / 4096.0) * dt * self.speed_mult;
                    if self.keys.contains(&KeyCode::ShiftLeft) {
                        speed *= 6.0;
                    }
                    if self.keys.contains(&KeyCode::KeyW) {
                        self.cam.eye[0] += fwd[0] * speed;
                        self.cam.eye[2] += fwd[1] * speed;
                    }
                    if self.keys.contains(&KeyCode::KeyS) {
                        self.cam.eye[0] -= fwd[0] * speed;
                        self.cam.eye[2] -= fwd[1] * speed;
                    }
                    if self.keys.contains(&KeyCode::KeyA) {
                        self.cam.eye[0] -= right[0] * speed;
                        self.cam.eye[2] -= right[1] * speed;
                    }
                    if self.keys.contains(&KeyCode::KeyD) {
                        self.cam.eye[0] += right[0] * speed;
                        self.cam.eye[2] += right[1] * speed;
                    }
                    if self.keys.contains(&KeyCode::Space) {
                        self.cam.eye[1] += speed;
                    }
                    if self.keys.contains(&KeyCode::ControlLeft) {
                        self.cam.eye[1] -= speed;
                    }
                }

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
                    g.render(
                        &view,
                        depth,
                        &self.cam,
                        cfg.width as f32 / cfg.height as f32,
                        self.world_size * 1.8,
                    );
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
