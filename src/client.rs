//! Cliente do Temenanki server: conecta, baixa os chunks ao redor do spawn e
//! monta um `World` local para o visualizador renderizar.
//!
//! Protocolo v1 (ver `temenanki/server/src/main.rs`): HELLO, WORLD, REQ, CHUNK.

use std::io::{Read, Write};
use std::net::TcpStream;

use crate::terrain::World;

const PROTO: u16 = 1;
const CMD_REQ: u8 = 1;
const CMD_QUIT: u8 = 2;
const MSG_WORLD: u8 = 10;
const MSG_CHUNK: u8 = 11;
const MSG_PROPS: u8 = 12;
const MSG_ERR: u8 = 255;

/// Cabeçalho do mundo enviado pelo servidor.
pub struct WorldInfo {
    /// células por lado do mundo completo
    pub n: usize,
    /// lado do mundo em metros
    pub world: f32,
    /// nível do mar (metros)
    pub sea: f32,
    /// células por lado de um chunk (passo 1)
    pub chunk: usize,
    /// spawn no mundo completo (metros)
    pub spawn: (f32, f32),
}

/// Prop recebido do servidor (coordenadas do mundo completo).
#[derive(Clone, Copy, Debug)]
pub struct WireProp {
    /// Índice da espécie (ver `scatter::SPECIES`).
    pub species: u16,
    /// Posição X no mundo completo (metros).
    pub x: f32,
    /// Altura Y (metros).
    pub y: f32,
    /// Posição Z (metros).
    pub z: f32,
    /// Escala em relação ao modelo base.
    pub scale: f32,
    /// Rotação em torno do eixo Y (radianos).
    pub rot: f32,
}

/// Região baixada: mundo local + metadados + props.
pub struct Fetched {
    /// Mundo local da região (já recortado para a área pedida).
    pub world: World,
    /// Metadados da região.
    pub info: RegionInfo,
    /// Props dentro da região.
    pub props: Vec<WireProp>,
}

/// Chunk de terreno recebido do servidor.
pub struct Chunk {
    /// Coordenada X do chunk (em chunks).
    pub cx: i32,
    /// Coordenada Z do chunk.
    pub cz: i32,
    /// Passo em células (LOD do chunk).
    pub step: u16,
    /// Lado do chunk em células.
    pub g: usize,
    /// Alturas (`g×g`).
    pub height: Vec<f32>,
    /// Nível de água (`g×g`).
    pub water: Vec<f32>,
    /// Intensidade de rio (`g×g`).
    pub river: Vec<f32>,
    /// Cor RGB (`g×g×3`).
    pub color: Vec<u8>,
    /// Máscara do mundo (`g×g`).
    pub mask: Vec<u8>,
}

fn read_exact(s: &mut TcpStream, buf: &mut [u8]) -> std::io::Result<()> {
    s.read_exact(buf)
}

/// Lê o texto de uma mensagem ERR que começou em `hdr` (tipo + 2 bytes de tamanho).
fn read_error(s: &mut TcpStream, hdr: &[u8]) -> std::io::Error {
    let len = u16_at(hdr, 1) as usize;
    let mut msg = vec![0u8; len];
    let text = match read_exact(s, &mut msg) {
        Ok(()) => String::from_utf8_lossy(&msg).into_owned(),
        Err(e) => format!("erro do servidor (leitura falhou: {e})"),
    };
    std::io::Error::other(text)
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap())
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

fn f32_at(b: &[u8], o: usize) -> f32 {
    f32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

/// Abre a conexão e faz o handshake. Devolve o stream e as informações do mundo.
pub fn connect(addr: &str) -> std::io::Result<(TcpStream, WorldInfo)> {
    let mut s = TcpStream::connect(addr)?;
    s.set_nodelay(true)?;
    s.write_all(b"TMNK")?;
    s.write_all(&PROTO.to_le_bytes())?;

    let mut hdr = [0u8; 27];
    read_exact(&mut s, &mut hdr)?;
    if hdr[0] == MSG_ERR {
        return Err(read_error(&mut s, &hdr));
    }
    if hdr[0] != MSG_WORLD {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "resposta inesperada"));
    }
    let ver = u16_at(&hdr, 1);
    if ver != PROTO {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("protocolo {ver} não suportado"),
        ));
    }
    let info = WorldInfo {
        n: u32_at(&hdr, 3) as usize,
        world: f32_at(&hdr, 7),
        sea: f32_at(&hdr, 11),
        chunk: u32_at(&hdr, 15) as usize,
        spawn: (f32_at(&hdr, 19), f32_at(&hdr, 23)),
    };
    Ok((s, info))
}

/// Pede um chunk (passo = LOD) e lê a resposta. No passo 1 vem também a
/// mensagem PROPS com a natureza/animais da mesma área.
pub fn fetch_chunk(s: &mut TcpStream, cx: i32, cz: i32, step: u16) -> std::io::Result<(Chunk, Vec<WireProp>)> {
    let mut req = Vec::with_capacity(11);
    req.push(CMD_REQ);
    req.extend(cx.to_le_bytes());
    req.extend(cz.to_le_bytes());
    req.extend(step.to_le_bytes());
    s.write_all(&req)?;

    let mut hdr = [0u8; 13];
    read_exact(s, &mut hdr)?;
    if hdr[0] == MSG_ERR {
        return Err(read_error(s, &hdr));
    }
    if hdr[0] != MSG_CHUNK {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "resposta inesperada"));
    }
    let g = u16_at(&hdr, 11) as usize;
    let cnt = g * g;
    let mut f = vec![0u8; 4 * cnt];
    let mut height = vec![0.0f32; cnt];
    let mut water = vec![0.0f32; cnt];
    let mut river = vec![0.0f32; cnt];
    read_exact(s, &mut f)?;
    for (k, h) in height.iter_mut().enumerate() {
        *h = f32_at(&f, k * 4);
    }
    read_exact(s, &mut f)?;
    for (k, w) in water.iter_mut().enumerate() {
        *w = f32_at(&f, k * 4);
    }
    read_exact(s, &mut f)?;
    for (k, r) in river.iter_mut().enumerate() {
        *r = f32_at(&f, k * 4);
    }
    let mut color = vec![0u8; cnt * 3];
    read_exact(s, &mut color)?;
    let mut mask = vec![0u8; cnt];
    read_exact(s, &mut mask)?;

    // props (só no passo 1): sempre vem a mensagem, mesmo com lista vazia
    let mut props = Vec::new();
    if step == 1 {
        let mut h = [0u8; 13];
        read_exact(s, &mut h)?;
        if h[0] == MSG_ERR {
            return Err(read_error(s, &h));
        }
        if h[0] != MSG_PROPS {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "mensagem inesperada"));
        }
        let count = u32_at(&h, 9) as usize;
        let mut b = vec![0u8; count * 22];
        read_exact(s, &mut b)?;
        for k in 0..count {
            let o = k * 22;
            props.push(WireProp {
                species: u16_at(&b, o),
                x: f32_at(&b, o + 2),
                z: f32_at(&b, o + 6),
                y: f32_at(&b, o + 10),
                scale: f32_at(&b, o + 14),
                rot: f32_at(&b, o + 18),
            });
        }
    }

    Ok((
        Chunk { cx, cz, step, g, height, water, river, color, mask },
        props,
    ))
}

/// Metadados da região baixada.
#[derive(Clone, Copy, Debug)]
pub struct RegionInfo {
    /// células por chunk (passo 1)
    pub span: usize,
    /// chunk no centro da região
    pub center: (i32, i32),
    /// metros por célula
    pub cell: f32,
}

/// Baixa a região ao redor do spawn do mundo.
pub fn fetch_region(addr: &str, radius: i32) -> std::io::Result<Fetched> {
    let (_s, info) = connect(addr)?;
    let cell = info.world / (info.n as f32 - 1.0);
    let span = info.chunk;
    let ccx = (info.spawn.0 / (span as f32 * cell)).round() as i32;
    let ccz = (info.spawn.1 / (span as f32 * cell)).round() as i32;
    fetch_region_around(addr, ccx, ccz, radius)
}

/// Baixa a região quadrada de chunks (passo 1) ao redor de (cx, cz), limitada
/// ao mundo, e monta um mundo local. `radius` = chunks para cada lado.
pub fn fetch_region_around(
    addr: &str,
    cx: i32,
    cz: i32,
    radius: i32,
) -> std::io::Result<Fetched> {
    let (mut s, info) = connect(addr)?;
    let cell = info.world / (info.n as f32 - 1.0);
    let span = info.chunk; // células por chunk no passo 1
    let max_c = ((info.n - 1) as f32 / span as f32).ceil() as i32;
    // não pedir chunk fora do mundo: encolhe o raio até caber (região quadrada)
    let radius = radius.max(0).min((max_c - 1) / 2);
    let cx = cx.clamp(radius, max_c - 1 - radius);
    let cz = cz.clamp(radius, max_c - 1 - radius);

    let span_i = span as i32;
    let side = ((2 * radius + 1) * span_i) as usize + 1;
    let nn = side * side;
    let mut w = World {
        n: side,
        world: (side - 1) as f32 * cell,
        sea: info.sea,
        height: vec![0.0; nn],
        water: vec![0.0; nn],
        river: vec![0.0; nn],
        temp: vec![0.0; nn],
        humid: vec![0.0; nn],
        color: vec![[0, 0, 0]; nn],
        mask: vec![0; nn],
    };

    eprintln!(
        "[client] mundo {}² · chunk {} · buscando {} chunks ao redor de ({cx}, {cz}) · raio {radius}",
        info.n,
        span,
        (2 * radius + 1) * (2 * radius + 1)
    );
    let mut props = Vec::new();
    for dz in -radius..=radius {
        for dx in -radius..=radius {
            let (c, mut pr) = fetch_chunk(&mut s, cx + dx, cz + dz, 1)?;
            props.append(&mut pr);
            let g = c.g;
            for b in 0..g {
                for a in 0..g {
                    let i = (dx + radius) as usize * span + a;
                    let j = (dz + radius) as usize * span + b;
                    if i >= side || j >= side {
                        continue;
                    }
                    let dst = j * side + i;
                    let src = b * g + a;
                    w.height[dst] = c.height[src];
                    w.water[dst] = c.water[src];
                    w.river[dst] = c.river[src];
                    w.color[dst] = [c.color[src * 3], c.color[src * 3 + 1], c.color[src * 3 + 2]];
                    w.mask[dst] = c.mask[src];
                }
            }
        }
    }
    let _ = s.write_all(&[CMD_QUIT]);
    Ok(Fetched { world: w, info: RegionInfo { span, center: (cx, cz), cell }, props })
}
