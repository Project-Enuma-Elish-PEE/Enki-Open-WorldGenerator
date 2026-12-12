//! Leitor mínimo de OBJ (v + f), sem dependências: serve para os modelos de
//! `assets/nature` (Blender exporta OBJ simples). Normais são calculadas pela
//! média das faces; polígonos são triangulados em leque.

use std::io::{BufRead, BufReader};
use std::path::Path;

/// Malha carregada: vértices, normais (paralelas) e índices de triângulos.
pub struct Mesh {
    /// Posições dos vértices.
    pub pos: Vec<[f32; 3]>,
    /// Normais (uma por vértice, paralela a `pos`).
    pub nrm: Vec<[f32; 3]>,
    /// Índices dos triângulos (em `pos`/`nrm`).
    pub idx: Vec<u32>,
}

impl Mesh {
    /// altura do modelo (máximo - mínimo em Y)
    pub fn height(&self) -> f32 {
        let mut lo = f32::MAX;
        let mut hi = f32::MIN;
        for p in &self.pos {
            lo = lo.min(p[1]);
            hi = hi.max(p[1]);
        }
        if self.pos.is_empty() {
            1.0
        } else {
            (hi - lo).max(1e-4)
        }
    }

    /// base do modelo em Y (para apoiar no chão)
    pub fn base_y(&self) -> f32 {
        self.pos.iter().map(|p| p[1]).fold(f32::MAX, f32::min)
    }
}

/// Índice de um token "v", "v/vt", "v//vn" ou "v/vt/vn" (1-based, aceita negativo).
fn vertex_index(tok: &str, count: usize) -> Option<u32> {
    let first = tok.split('/').next()?;
    let i: i64 = first.parse().ok()?;
    let k = if i > 0 { i - 1 } else { count as i64 + i };
    (k >= 0 && (k as usize) < count).then_some(k as u32)
}

/// Grava a malha em OBJ (v/vn/f) - formato que o launcher lê para o preview.
/// Os primeiros `wood` índices viram `usemtl wood`; o resto, `usemtl leaf`.
pub fn write(path: &Path, m: &Mesh, wood: usize) -> std::io::Result<()> {
    let mut s = String::with_capacity(m.pos.len() * 60);
    s.push_str("# Enki plant\n");
    for p in &m.pos {
        s.push_str(&format!("v {} {} {}\n", p[0], p[1], p[2]));
    }
    for n in &m.nrm {
        s.push_str(&format!("vn {} {} {}\n", n[0], n[1], n[2]));
    }
    let mut mat = "";
    for (i, t) in m.idx.chunks(3).enumerate() {
        let want = if i * 3 < wood { "wood" } else { "leaf" };
        if want != mat {
            s.push_str(&format!("usemtl {want}\n"));
            mat = want;
        }
        s.push_str(&format!(
            "f {0}//{0} {1}//{1} {2}//{2}\n",
            t[0] + 1,
            t[1] + 1,
            t[2] + 1
        ));
    }
    std::fs::write(path, s)
}

/// Lê um OBJ (`v`/`f`), triangula em leque e calcula as normais pela média das faces.
pub fn load(path: &Path) -> std::io::Result<Mesh> {
    let f = std::fs::File::open(path)?;
    let mut pos: Vec<[f32; 3]> = Vec::new();
    let mut idx: Vec<u32> = Vec::new();
    for line in BufReader::new(f).lines() {
        let line = line?;
        let mut it = line.split_whitespace();
        match it.next() {
            Some("v") => {
                let v: Vec<f32> = it.take(3).filter_map(|s| s.parse().ok()).collect();
                if v.len() == 3 {
                    pos.push([v[0], v[1], v[2]]);
                }
            }
            Some("f") => {
                let poly: Vec<u32> = it.filter_map(|tok| vertex_index(tok, pos.len())).collect();
                for k in 1..poly.len().saturating_sub(0) {
                    if k + 1 < poly.len() {
                        idx.extend_from_slice(&[poly[0], poly[k], poly[k + 1]]);
                    }
                }
            }
            _ => {}
        }
    }
    // normais por vértice: média das normais das faces que o usam
    let mut nrm = vec![[0.0f32; 3]; pos.len()];
    for t in idx.chunks(3) {
        let (a, b, c) = (pos[t[0] as usize], pos[t[1] as usize], pos[t[2] as usize]);
        let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        for &k in t {
            let o = &mut nrm[k as usize];
            o[0] += n[0];
            o[1] += n[1];
            o[2] += n[2];
        }
    }
    for n in nrm.iter_mut() {
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-6);
        *n = [n[0] / l, n[1] / l, n[2] / l];
    }
    Ok(Mesh { pos, nrm, idx })
}
