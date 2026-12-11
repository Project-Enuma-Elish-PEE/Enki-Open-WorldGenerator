mod persist;
mod render;
mod terrain;

use render::{Camera, Renderer};
use std::collections::HashSet;
use std::io::Write;
use std::path::Path;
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

fn write_ppm(path: &str, w: usize, h: usize, rgb: &[u8]) -> std::io::Result<()> {
    if let Some(pos) = path.rfind('/') {
        let _ = std::fs::create_dir_all(&path[..pos]);
    }
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    write!(f, "P6\n{w} {h}\n255\n")?;
    f.write_all(rgb)?;
    Ok(())
}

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
fn load_or_generate(o: &Opts) -> terrain::World {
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
                return w;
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
                return w;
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
    world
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
    let world = Arc::new(load_or_generate(&o));

    match o.cmd.as_str() {
        "gen" => {} // só gera/atualiza o cache
        "map" => dump_maps(&world, &o),
        "shot" => shot(world, &o),
        "run" => run(world, &o),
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
fn dump_maps(w: &terrain::World, o: &Opts) {
    let n = w.n;
    // uma pasta por mundo: os mapas não se misturam nem se sobrescrevem entre
    // mundos diferentes, e o nome da pasta identifica o mundo
    let id = match &o.world_file {
        Some(f) => Path::new(f)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "mundo".into()),
        None => Path::new(&persist::path_for(&o.cache, &o.p))
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "mundo".into()),
    };
    let out = format!("{}/{}", o.out.trim_end_matches('/'), id);
    std::fs::create_dir_all(&out).unwrap();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let info = format!(
        "mundo: {id}\nseed: {}\ngrade: {}\ntamanho: {:.0} m\nmar: {:.0} m\ntemperatura: {:.1} °C\nforma: {}\ncelula: {:.2} m\ngerado_unix: {stamp}\n",
        o.p.seed, o.p.n, o.p.world, o.p.sea, o.p.temp, o.p.shape.name(), w.cell_size()
    );
    std::fs::write(format!("{out}/info.txt"), info).unwrap();
    let mut color = Vec::with_capacity(n * n * 3);
    for c in &w.color {
        color.extend_from_slice(c);
    }
    write_ppm(&format!("{out}/biomas.ppm"), n, n, &color).unwrap();

    let mut relief = Vec::with_capacity(n * n * 3);
    let lx = -0.55f32;
    let lz = -0.55f32;
    let ly = 0.62f32;
    for j in 0..n {
        for i in 0..n {
            let nrm = w.normal(i, j);
            let ndl = (nrm[0] * lx + nrm[1] * ly + nrm[2] * lz).max(0.0);
            let shade = 0.34 + 0.78 * ndl;
            let c = w.color[w.idx(i, j)];
            relief.push((c[0] as f32 * shade).clamp(0.0, 255.0) as u8);
            relief.push((c[1] as f32 * shade).clamp(0.0, 255.0) as u8);
            relief.push((c[2] as f32 * shade).clamp(0.0, 255.0) as u8);
        }
    }
    write_ppm(&format!("{out}/relevo.ppm"), n, n, &relief).unwrap();

    let (mut hmin, mut hmax) = (f32::MAX, f32::MIN);
    for k in 0..n * n {
        hmin = hmin.min(w.height[k]);
        hmax = hmax.max(w.height[k]);
    }
    let mut mask = Vec::with_capacity(n * n * 3);
    for k in 0..n * n {
        if w.mask[k] == 0 {
            mask.extend_from_slice(&[0, 0, 0]);
        } else if w.water[k] > w.height[k] + 0.05 {
            mask.extend_from_slice(&[70, 130, 170]);
        } else {
            let v = ((w.height[k] - hmin) / (hmax - hmin).max(1.0) * 255.0) as u8;
            mask.extend_from_slice(&[v, v, v]);
        }
    }
    write_ppm(&format!("{out}/agua.ppm"), n, n, &mask).unwrap();
    {
        let mut hs: Vec<f32> = w.height.clone();
        hs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        // índice em f64: com 8000² o f32 não representa len-1 exato e estourava
        let q = |p: f32| hs[(((hs.len() - 1) as f64 * p as f64) as usize).min(hs.len() - 1)];
        let water = (0..n * n).filter(|&k| w.water[k] > w.height[k] + 0.05).count() as f32 / (n * n) as f32;
        eprintln!(
            "[stats] h p1={:.0} p10={:.0} p50={:.0} p90={:.0} p99={:.0} max={:.0} · água {:.1}%",
            q(0.01), q(0.10), q(0.50), q(0.90), q(0.99), q(1.0), water * 100.0
        );
    }
    let mut mx = 0.0f32;
    let mut cnt = 0usize;
    for j in 1..n - 1 {
        for i in 1..n - 1 {
            let s = w.slope(i, j);
            if s > 3.0 {
                cnt += 1;
            }
            mx = mx.max(s);
        }
    }
    eprintln!("[stats] inclinação máx {mx:.1} m/m · células >3 m/m: {cnt}");
    eprintln!("[enki] mapas em {out}/{{biomas,relevo,agua}}.ppm");
}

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
fn find_spawn(w: &terrain::World) -> (f32, f32) {
    let c = w.world * 0.5;
    let cs = w.cell_size();
    let max_r = w.world * 0.45;
    let mut r = 0.0f32;
    while r <= max_r {
        let steps = if r == 0.0 { 1 } else { ((r / (cs * 3.0)).ceil() as usize * 6).max(8) };
        for s in 0..steps {
            let a = s as f32 / steps as f32 * std::f32::consts::TAU;
            let (x, z) = (c + r * a.cos(), c + r * a.sin());
            let i = ((x / cs).round() as usize).min(w.n - 1);
            let j = ((z / cs).round() as usize).min(w.n - 1);
            let k = w.idx(i, j);
            let h = w.height[k];
            if w.mask[k] == 1 && h > w.sea + 3.0 && h < 250.0 && w.water[k] <= h + 0.05 && w.river[k] < 0.02 && w.slope(i, j) < 0.25 {
                return (x, z);
            }
        }
        r += cs * 6.0;
    }
    (c, c)
}

// ---------------------------------------------------------------- shot
fn shot(world: Arc<terrain::World>, o: &Opts) {
    let fmt = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut r = init_gpu(fmt, None);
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
    write_ppm(&path, w as usize, h as usize, &rgb).unwrap();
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
}

fn run(world: Arc<terrain::World>, o: &Opts) {
    let world_size = world.world;
    let mut cam = overview_cam(world_size, max_height(&world));

    let walk_view = if o.view > 0.0 { o.view } else { 9_000.0 };
    let fly_view = if o.view > 0.0 { o.view } else { world_size * 1.5 };

    if o.walk {
        let (x, z) = find_spawn(&world);
        let c = world_size * 0.5;
        cam.eye = [x, world.ground_at(x, z) + EYE_H, z];
        cam.yaw = (c - x).atan2(-(c - z));
        cam.pitch = -0.05;
    }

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
    };
    ev.run_app(&mut app).expect("run");
}

impl App {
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
