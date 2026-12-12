//! Cache em disco do mundo gerado: gerou uma vez, nas próximas execuções só carrega.
//!
//! O arquivo só vale se tudo bater: parâmetros (seed, tamanho, mundo, gotas, mar)
//! e o próprio código do gerador. O hash de `terrain/` inteiro entra na
//! chave, então editar o gerador invalida o cache sozinho (sem versão manual).
//!
//! Leitura e escrita em streaming: cada vetor vai direto do/para o arquivo, sem
//! cópia intermediária. Antes o arquivo inteiro era lido para a RAM e copiado de
//! novo (2x o tamanho do mundo), o que estourava a memória em grades grandes.
//! Formato: little-endian cru, escrita atômica (tmp + rename).

use crate::terrain::{Params, World};
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};

#[cfg(not(target_endian = "little"))]
compile_error!("o cache grava os f32 como estão na memória e assume little-endian");

const MAGIC: &[u8; 8] = b"TMNKWRLD";
const FORMAT: u32 = 2;
const HEADER: usize = 8 + 4 + 8 + 8 + 4 + 4; // magic, formato, chave, n, world, sea

fn fnv1a(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// muda sempre que o código do gerador muda (todos os módulos + shader)
fn gen_hash() -> u64 {
    let mut h = fnv1a(0xcbf2_9ce4_8422_2325, include_bytes!("terrain/mod.rs"));
    for src in [
        include_bytes!("terrain/tuning.rs").as_slice(),
        include_bytes!("terrain/util.rs").as_slice(),
        include_bytes!("terrain/noise.rs").as_slice(),
        include_bytes!("terrain/relief.rs").as_slice(),
        include_bytes!("terrain/tectonics.rs").as_slice(),
        include_bytes!("terrain/erosion.rs").as_slice(),
        include_bytes!("terrain/hydrology.rs").as_slice(),
        include_bytes!("terrain/climate.rs").as_slice(),
        include_bytes!("terrain/biomes.rs").as_slice(),
        include_bytes!("terrain/backends/mod.rs").as_slice(),
        include_bytes!("terrain/backends/cpu.rs").as_slice(),
        include_bytes!("terrain/backends/simd.rs").as_slice(),
        include_bytes!("terrain/backends/gpu.rs").as_slice(),
        include_bytes!("terrain/backends/climate.wgsl").as_slice(),
    ] {
        h = fnv1a(h, src);
    }
    h
}

/// chave de tudo que influencia o resultado
fn key(p: &Params) -> u64 {
    let mut h = gen_hash();
    h = fnv1a(h, &p.seed.to_le_bytes());
    h = fnv1a(h, &(p.n as u64).to_le_bytes());
    h = fnv1a(h, &p.world.to_bits().to_le_bytes());
    h = fnv1a(h, &p.sea.to_bits().to_le_bytes());
    h = fnv1a(h, &p.droplets.to_le_bytes());
    h = fnv1a(h, &p.river.to_bits().to_le_bytes());
    h = fnv1a(h, &p.temp.to_bits().to_le_bytes());
    h = fnv1a(h, &p.shape.code().to_le_bytes());
    h = fnv1a(h, &p.aspect.to_bits().to_le_bytes());
    h = fnv1a(h, &p.sides.to_le_bytes());
    h = fnv1a(h, &p.round.to_bits().to_le_bytes());
    // ajustes finos (todos os parâmetros de Tuning)
    h = fnv1a(h, &crate::terrain::tuning::tun().fingerprint().to_le_bytes());
    // modos que mudam o resultado do gerador
    fnv1a(
        h,
        &[
            std::env::var_os("NO_ERODE").is_some() as u8,
            std::env::var_os("WORLDGEN_SERIAL_ERODE").is_some() as u8,
            std::env::var_os("WORLDGEN_GPU_FORCE").is_some() as u8,
        ],
    )
}

/// Caminho do arquivo de cache para estes parâmetros (a chave do gerador,
/// que muda com o código e com os ajustes, entra no nome).
pub fn path_for(dir: &str, p: &Params) -> String {
    let k = key(p);
    format!(
        "{}/world_s{}_n{}_d{}_r{}_{:08x}.bin",
        dir.trim_end_matches('/'),
        p.seed,
        p.n,
        p.droplets,
        (p.river * 100.0).round() as i32,
        (k >> 32) as u32 ^ k as u32
    )
}

/// grava o mundo; devolve o caminho do arquivo
pub fn save(dir: &str, p: &Params, w: &World) -> io::Result<String> {
    std::fs::create_dir_all(dir)?;
    let path = path_for(dir, p);
    let tmp = format!("{path}.tmp");
    {
        let mut f = BufWriter::with_capacity(1 << 20, File::create(&tmp)?);
        f.write_all(MAGIC)?;
        f.write_all(&FORMAT.to_le_bytes())?;
        f.write_all(&key(p).to_le_bytes())?;
        f.write_all(&(w.n as u64).to_le_bytes())?;
        f.write_all(&w.world.to_le_bytes())?;
        f.write_all(&w.sea.to_le_bytes())?;
        for arr in [&w.height, &w.water, &w.river, &w.temp, &w.humid] {
            f.write_all(bytemuck::cast_slice(arr))?;
        }
        f.write_all(bytemuck::cast_slice(&w.color))?;
        f.write_all(&w.mask)?;
        f.flush()?;
    }
    std::fs::rename(&tmp, &path)?;
    Ok(path)
}

fn read_f32s(f: &mut File, count: usize) -> io::Result<Vec<f32>> {
    let mut v = vec![0.0f32; count];
    f.read_exact(bytemuck::cast_slice_mut(&mut v))?;
    Ok(v)
}

fn bad(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

fn u32_at(h: &[u8; HEADER], o: usize) -> u32 {
    u32::from_le_bytes([h[o], h[o + 1], h[o + 2], h[o + 3]])
}

fn u64_at(h: &[u8; HEADER], o: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&h[o..o + 8]);
    u64::from_le_bytes(a)
}

/// o que vem depois do cabeçalho: 5 vetores f32 + cor RGB
fn read_body(f: &mut File, n: usize, world: f32, sea: f32) -> io::Result<World> {
    let nn = n * n;
    let height = read_f32s(f, nn)?;
    let water = read_f32s(f, nn)?;
    let river = read_f32s(f, nn)?;
    let temp = read_f32s(f, nn)?;
    let humid = read_f32s(f, nn)?;
    let mut color = vec![[0u8; 3]; nn];
    f.read_exact(bytemuck::cast_slice_mut(&mut color))?;
    let mut mask = vec![0u8; nn];
    f.read_exact(&mut mask)?;
    Ok(World { n, world, sea, height, water, river, temp, humid, color, mask })
}

/// Some(mundo) se existe cache válido para estes parâmetros; None se não existe
/// ou não confere (outro gerador, outros parâmetros, arquivo truncado).
pub fn load(dir: &str, p: &Params) -> io::Result<Option<World>> {
    let path = path_for(dir, p);
    let mut f = match File::open(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let n = p.n;
    let nn = n * n;
    if f.metadata()?.len() != (HEADER + nn * 4 * 5 + nn * 3 + nn) as u64 {
        return Ok(None);
    }
    let mut head = [0u8; HEADER];
    f.read_exact(&mut head)?;
    if &head[0..8] != MAGIC || u32_at(&head, 8) != FORMAT || u64_at(&head, 12) != key(p) || u64_at(&head, 20) as usize != n {
        return Ok(None);
    }
    let world = f32::from_bits(u32_at(&head, 28));
    let sea = f32::from_bits(u32_at(&head, 32));
    read_body(&mut f, n, world, sea).map(Some)
}

/// Carrega um .bin ESPECÍFICO (escolhido pelo usuário), sem exigir que bata com
/// os parâmetros nem com o gerador atuais: a grade, o tamanho do mundo e o nível
/// do mar vêm do próprio cabeçalho. Só valida o necessário para ler com segurança
/// (assinatura, formato e tamanho do arquivo contra a grade declarada).
pub fn load_file(path: &str) -> io::Result<World> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    let mut head = [0u8; HEADER];
    f.read_exact(&mut head).map_err(|_| bad("arquivo menor que o cabeçalho"))?;
    if &head[0..8] != MAGIC {
        return Err(bad("não é um mundo do Enki (assinatura inválida)"));
    }
    let fmt = u32_at(&head, 8);
    if fmt != FORMAT {
        return Err(bad(format!("formato {fmt} não suportado (esperado {FORMAT})")));
    }
    let n = u64_at(&head, 20) as usize;
    if !(2..=65_535).contains(&n) {
        return Err(bad(format!("grade inválida no cabeçalho: {n}")));
    }
    let nn = n * n;
    if len != (HEADER + nn * 4 * 5 + nn * 3 + nn) as u64 {
        return Err(bad(format!("tamanho do arquivo não confere com a grade {n}x{n} (truncado ou de outra versão)")));
    }
    let world = f32::from_bits(u32_at(&head, 28));
    let sea = f32::from_bits(u32_at(&head, 32));
    read_body(&mut f, n, world, sea)
}
