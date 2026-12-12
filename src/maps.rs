//! Mapas 2D (biomas, relevo, água) em PPM, uma pasta por mundo.


use crate::terrain::scatter::{self, Kind};
use crate::terrain::{Params, World};
use std::io::Write;
use std::path::Path;

/// Grava uma imagem PPM (P6, RGB) em `path`, criando a pasta se preciso.
pub fn write_ppm(path: &str, w: usize, h: usize, rgb: &[u8]) -> std::io::Result<()> {
    if let Some(pos) = path.rfind('/') {
        let _ = std::fs::create_dir_all(&path[..pos]);
    }
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    write!(f, "P6\n{w} {h}\n255\n")?;
    f.write_all(rgb)?;
    Ok(())
}

/// Grava os mapas 2D do mundo (biomas, relevo, água, ...) em PPM em `out`.
pub fn dump_maps(
    w: &World,
    p: &Params,
    out: &str,
    cache: &str,
    world_file: Option<&str>,
) {
    let n = w.n;
    // uma pasta por mundo: os mapas não se misturam nem se sobrescrevem entre
    // mundos diferentes, e o nome da pasta identifica o mundo
    let id = match &world_file {
        Some(f) => Path::new(f)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "mundo".into()),
        None => Path::new(&crate::persist::path_for(cache, p))
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "mundo".into()),
    };
    let out = format!("{}/{}", out.trim_end_matches('/'), id);
    std::fs::create_dir_all(&out).unwrap();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let info = format!(
        "mundo: {id}\nseed: {}\ngrade: {}\ntamanho: {:.0} m\nmar: {:.0} m\ntemperatura: {:.1} °C\nforma: {}\ncelula: {:.2} m\ngerado_unix: {stamp}\n",
        p.seed, p.n, p.world, p.sea, p.temp, p.shape.name(), w.cell_size()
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
    for &h in &w.height {
        hmin = hmin.min(h);
        hmax = hmax.max(h);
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
    // props (vegetação/animais) da mesma seed: texto com o modelo de cada
    // espécie + um mapa 2D com os marcadores, para conferir a olho
    let t0 = std::time::Instant::now();
    let props = scatter::scatter(w, p);
    let mut ids: Vec<u16> = props.iter().map(|q| q.species).collect();
    ids.sort_unstable();
    ids.dedup();
    let mut txt = String::with_capacity(props.len() * 40);
    for &id in &ids {
        let name = scatter::species_name(id);
        match scatter::model_for(name) {
            Some(path) => txt.push_str(&format!("# {name} -> {}\n", path.display())),
            None => {
                txt.push_str(&format!("# {name} -> (modelo não encontrado)\n"));
                eprintln!("[props] sem modelo para {name} em assets/nature");
            }
        }
    }
    for q in &props {
        let name = scatter::species_name(q.species);
        txt.push_str(&format!("{name} {:.1} {:.1} {:.1} {:.2} {:.3}\n", q.x, q.z, q.y, q.scale, q.rot));
    }
    std::fs::write(format!("{out}/props.txt"), txt).unwrap();

    let mut img = vec![0u8; n * n * 3];
    for q in &props {
        let col: [u8; 3] = match scatter::species_kind(q.species) {
            Kind::Tree => [30, 140, 60],
            Kind::Bush => [120, 160, 70],
            Kind::Grass => [180, 200, 110],
            Kind::Rock => [150, 150, 150],
            Kind::Animal => [230, 130, 40],
        };
        let cs = w.cell_size();
        let i = ((q.x / cs).round() as usize).min(n - 1);
        let j = ((q.z / cs).round() as usize).min(n - 1);
        for dj in 0..2 {
            for di in 0..2 {
                let k = (j + dj).min(n - 1) * n + (i + di).min(n - 1);
                img[k * 3..k * 3 + 3].copy_from_slice(&col);
            }
        }
    }
    write_ppm(&format!("{out}/props.ppm"), n, n, &img).unwrap();
    eprintln!(
        "[props] {} objetos em {} espécies · {:.2}s",
        props.len(),
        ids.len(),
        t0.elapsed().as_secs_f32()
    );
    eprintln!("[enki] mapas em {out}/{{biomas,relevo,agua,props}}.ppm + props.txt");
}

