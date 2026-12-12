//! Desenha uma UI do egui num alvo offscreen e grava um PPM - serve para
//! conferir o painter (e a fonte) sem aparelho.
//!
//! `cargo run --release --example egui_paint` grava
//! `/tmp/opencode/egui_paint.ppm`. Variáveis: `PPP=2.75` simula a densidade do
//! celular, `LINEAR=1` usa um alvo sem sRGB (como alguns aparelhos) e
//! `ATLAS=1` grava também o atlas da fonte em `/tmp/opencode/atlas.ppm`.

use enki::egui_painter::EguiPainter;

fn main() {
    let (w, h) = (768u32, 450u32);
    let ppp: f32 = std::env::var("PPP").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
    let linear = std::env::var("LINEAR").is_ok();
    let format = if linear { wgpu::TextureFormat::Rgba8Unorm } else { wgpu::TextureFormat::Rgba8UnormSrgb };

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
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

    // a UI do egui (três quadros: a fonte entra no atlas no primeiro)
    let ctx = egui::Context::default();
    let raw = || {
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32 / ppp, h as f32 / ppp))),
            ..Default::default()
        };
        let vp = egui::ViewportInfo { native_pixels_per_point: Some(ppp), ..Default::default() };
        raw.viewports.insert(egui::ViewportId::ROOT, vp);
        raw
    };
    let mut deltas = Vec::new();
    let mut prims = Vec::new();
    let mut ppp_out = 1.0;
    for _ in 0..3 {
        let out = ctx.run_ui(raw(), |ui| {
            ui.heading("Enki OWG - Mundo 3D");
            ui.separator();
            ui.label("Voar / Andar · Pular / Subir · Abaixar / Descer");
            ui.horizontal(|ui| {
                let _ = ui.button("Aplicar e gerar mundo");
                let _ = ui.button("Fechar");
            });
            ui.label("Espécie: CommonTree   Idade: 40 anos");
            ui.label("não cresce com esse clima · gerando o mundo...");
            ui.label("abcdefghijklmnopqrstuvwxyz ABCDEFGHIJKLMNOPQRSTUVWXYZ 0123456789 áãéêçÁÃÉÊÇ");
        });
        prims = ctx.tessellate(out.shapes, out.pixels_per_point);
        ppp_out = out.pixels_per_point;
        deltas.push(out.textures_delta);
    }

    if std::env::var("ATLAS").is_ok() {
        let atlas = ctx.fonts(|f| f.image());
        let [aw, ah] = atlas.resolution();
        let mut ppm = format!("P6\n{aw} {ah}\n255\n").into_bytes();
        for c in atlas.pixels() {
            let [r, g, b, _] = c.to_array();
            ppm.extend_from_slice(&[r, g, b]);
        }
        std::fs::write("/tmp/opencode/atlas.ppm", ppm).unwrap();
        eprintln!("[atlas] {aw}x{ah}");
    }

    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("alvo"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = tex.create_view(&Default::default());

    let mut painter = EguiPainter::new(&device, format);
    for d in &deltas {
        painter.update_textures(&device, &queue, d);
    }
    let free = deltas.iter().flat_map(|d| d.free.iter().copied()).collect::<Vec<_>>();

    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("egui") });
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("egui"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.12, g: 0.14, b: 0.16, a: 1.0 }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        painter.paint(&device, &queue, &mut pass, &prims, [w, h], ppp_out, &free);
    }

    // cópia para a CPU (bytes_per_row alinhado a 256)
    let bpr = (w * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("leitura"),
        size: (bpr * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: Some(h) },
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);

    let slice = buf.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).expect("poll");
    let data = slice.get_mapped_range().expect("mapa");

    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    for y in 0..h as usize {
        for x in 0..w as usize {
            let o = y * bpr as usize + x * 4;
            ppm.extend_from_slice(&data[o..o + 3]);
        }
    }
    std::fs::write("/tmp/opencode/egui_paint.ppm", ppm).unwrap();
    eprintln!("[ok] /tmp/opencode/egui_paint.ppm");
}
