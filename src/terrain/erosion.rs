//! Erosão: Stream Power Law, difusão de talude, talude térmico e gotas.

use super::backends::TerrainGenerator;
use super::tuning::tun;
use super::util::{par_rows, progress, Rng};
use std::thread;


// ---------------------------------------------------------------- 2. erosao
/// Stream Power Law (E = K A^m S^n) em varias iteracoes. A area A vem do D-Infinity.
pub(crate) fn stream_power(h: &mut [f32], acc: &[f32], n: usize, cell: f32) {
    let nn = n * n;
    let mut prev = vec![0.0f32; nn];
    let mut delta = vec![0.0f32; nn];
    for _ in 0..tun().spl_iters {
        prev.copy_from_slice(h);
        par_rows(&mut delta, n, |j, row| {
            let (j0, j1) = (j.saturating_sub(1), (j + 1).min(n - 1));
            for (i, d) in row.iter_mut().enumerate() {
                let (i0, i1) = (i.saturating_sub(1), (i + 1).min(n - 1));
                let k = j * n + i;
                let dx = (prev[j * n + i1] - prev[j * n + i0]) / ((i1 - i0) as f32 * cell);
                let dz = (prev[j1 * n + i] - prev[j0 * n + i]) / ((j1 - j0) as f32 * cell);
                let s = (dx * dx + dz * dz).sqrt();
                let a_km2 = acc[k] * cell * cell * 1.0e-6;
                let e = tun().spl_k * a_km2.powf(tun().spl_m) * s.powf(tun().spl_n);
                *d = -e.min(prev[k].max(0.0) * 0.02);
            }
        });
        for k in 0..nn {
            h[k] += delta[k];
        }
    }
}

/// Difusao nao-linear de talude: D cresce muito quando |grad z| passa do angulo
/// de repouso. Relaxacao local (duas buffers) equivale a um passo explicito de
/// div(D grad z), com taxa limitada para estabilidade.
pub(crate) fn nonlinear_diffuse(h: &mut [f32], n: usize, cell: f32, backend: &dyn TerrainGenerator) {
    let mut a = h.to_vec();
    let mut b = vec![0.0f32; nn_of(n)];
    for _ in 0..tun().diff_iters {
        backend.diffuse(&a, &mut b, n, cell);
        std::mem::swap(&mut a, &mut b);
    }
    h.copy_from_slice(&a);
}

#[inline]
fn nn_of(n: usize) -> usize {
    n * n
}

// ---------------------------------------------------------------- talude
/// Move material de células mais inclinadas que `talus` (m por célula) para
/// os vizinhos mais baixos. Simula desmoronamento, corta picos em agulha.
pub(crate) fn thermal_erode(h: &mut [f32], n: usize, iters: usize, talus: f32, rate: f32) {
    let ni = n as isize;
    let off: [isize; 8] = [-ni - 1, -ni, -ni + 1, -1, 1, ni - 1, ni, ni + 1];
    let mut delta = vec![0.0f32; n * n];
    for _ in 0..iters {
        for j in 1..n - 1 {
            for i in 1..n - 1 {
                let k = j * n + i;
                let hk = h[k];
                let mut low = hk;
                for o in off {
                    let hv = h[(k as isize + o) as usize];
                    if hv < low {
                        low = hv;
                    }
                }
                let d = hk - low;
                if d <= talus {
                    continue;
                }
                let share = (d - talus) * rate / 8.0;
                for o in off {
                    let x = (k as isize + o) as usize;
                    if h[x] < hk {
                        delta[x] += share;
                        delta[k] -= share;
                    }
                }
            }
        }
        for (hv, dv) in h.iter_mut().zip(delta.iter_mut()) {
            *hv += *dv;
            *dv = 0.0;
        }
    }
}

// ---------------------------------------------------------------- erosão
/// Erosão por partículas (gotas que descem o gradiente e escavam/depositam).
/// `WORLDGEN_SERIAL_ERODE=1` reproduz o algoritmo antigo, gota a gota.
pub(crate) fn erode(h: &mut [f32], n: usize, count: u32, seed: u32, sea: f32, cell: f32) {
    if std::env::var_os("WORLDGEN_SERIAL_ERODE").is_some() {
        erode_serial(h, n, count, seed, sea, cell);
    } else {
        erode_parallel(h, n, count, seed, sea, cell);
    }
}

pub(crate) fn erode_serial(h: &mut [f32], n: usize, count: u32, seed: u32, sea: f32, cell: f32) {
    let mut rng = Rng::new(seed.wrapping_add(12345));
    let inertia = 0.055f32;
    let capacity_factor = tun().kc;
    let min_slope = tun().eps_slope;
    let deposit_speed = 0.28f32;
    let erode_speed = 0.35f32;
    let evaporate = 0.015f32;
    let gravity = 5.0f32;
    let max_steps = 42;
    let nm1 = n - 1;
    // raio do pincel em células (BRUSH_M metros), entre 1.5 e 6
    let rb = (tun().brush_m / cell).clamp(1.5, 6.0);
    let mut bi = [0usize; 196];
    let mut bw = [0.0f32; 196];

    for _ in 0..count {
        let mut px = rng.f32() * (n as f32 - 3.0) + 1.0;
        let mut pz = rng.f32() * (n as f32 - 3.0) + 1.0;
        let mut dx = 0.0f32;
        let mut dz = 0.0f32;
        let mut speed = 1.0f32;
        let mut water = 1.0f32;
        let mut sediment = 0.0f32;

        for _ in 0..max_steps {
            let ix = px as usize;
            let iz = pz as usize;
            if ix >= nm1 || iz >= nm1 {
                break;
            }
            let u = px - ix as f32;
            let v = pz - iz as f32;
            let k = iz * n + ix;
            let h00 = h[k];
            let h10 = h[k + 1];
            let h01 = h[k + n];
            let h11 = h[k + n + 1];

            let gx = (h10 - h00) * (1.0 - v) + (h11 - h01) * v;
            let gz = (h01 - h00) * (1.0 - u) + (h11 - h10) * u;
            let hh = h00 * (1.0 - u) * (1.0 - v) + h10 * u * (1.0 - v) + h01 * (1.0 - u) * v + h11 * u * v;
            // gota que chega ao mar não erode mais nada (poupa passos e não fura o fundo)
            if hh <= sea {
                break;
            }

            dx = dx * inertia - gx * (1.0 - inertia);
            dz = dz * inertia - gz * (1.0 - inertia);
            let len = (dx * dx + dz * dz).sqrt();
            if len < 1e-6 {
                break;
            }
            dx /= len;
            dz /= len;
            px += dx;
            pz += dz;
            if px < 0.0 || pz < 0.0 || px >= nm1 as f32 || pz >= nm1 as f32 {
                break;
            }

            let nix = px as usize;
            let niz = pz as usize;
            let nu = px - nix as f32;
            let nv = pz - niz as f32;
            let nk = niz * n + nix;
            let nh = h[nk] * (1.0 - nu) * (1.0 - nv)
                + h[nk + 1] * nu * (1.0 - nv)
                + h[nk + n] * (1.0 - nu) * nv
                + h[nk + n + 1] * nu * nv;

            let dh = nh - hh;
            let cap = (-dh * speed * water * capacity_factor).max(min_slope);

            if sediment > cap || dh > 0.0 {
                let amount = if dh > 0.0 { dh.min(sediment) } else { (sediment - cap) * deposit_speed };
                sediment -= amount;
                h[k] += amount * (1.0 - u) * (1.0 - v);
                h[k + 1] += amount * u * (1.0 - v);
                h[k + n] += amount * (1.0 - u) * v;
                h[k + n + 1] += amount * u * v;
            } else {
                let amount = ((cap - sediment) * erode_speed).min(-dh);
                // pincel circular: o desgaste se espalha em volta da gota, em vez de
                // cavar só as 4 células vizinhas (isso deixava um furo de 1 célula)
                let (fx, fz) = (ix as f32 + u, iz as f32 + v);
                let x0 = (fx - rb).floor().max(0.0) as usize;
                let x1 = ((fx + rb).ceil() as usize).min(nm1);
                let z0 = (fz - rb).floor().max(0.0) as usize;
                let z1 = ((fz + rb).ceil() as usize).min(nm1);
                let mut bn = 0usize;
                let mut wsum = 0.0f32;
                for cz in z0..=z1 {
                    for cx in x0..=x1 {
                        let ddx = cx as f32 - fx;
                        let ddz = cz as f32 - fz;
                        let wgt = 1.0 - (ddx * ddx + ddz * ddz).sqrt() / rb;
                        if wgt > 0.0 && bn < bi.len() {
                            bi[bn] = cz * n + cx;
                            bw[bn] = wgt;
                            wsum += wgt;
                            bn += 1;
                        }
                    }
                }
                if wsum > 0.0 {
                    let mut taken = 0.0f32;
                    for q in 0..bn {
                        let a = (amount * bw[q] / wsum).min(h[bi[q]].max(0.0));
                        h[bi[q]] -= a;
                        taken += a;
                    }
                    sediment += taken;
                }
            }
            speed = (speed * speed + dh.abs() * gravity).sqrt().min(8.0);
            water *= 1.0 - evaporate;
        }
    }
}

// ---------------- gotas em paralelo determinístico ----------------
// Cada gota modifica o terreno; para paralelizar sem depender da ordem de
// execução, processamos blocos fixos de gotas. Todas leem a mesma base
// (imutável) do início do bloco e guardam suas alterações num overlay privado.
// Depois os deltas são aplicados na ordem fixa dos índices das gotas. Assim o
// resultado não depende do nº de threads nem da máquina.
const ERODE_BLOCK: usize = 1024;
const OV_CAP: usize = 16384; // > pincel máximo (42 passos × 196 células)

struct Overlay {
    keys: Vec<u32>,
    vals: Vec<f32>,
    tags: Vec<u32>,
    gen: u32,
    touched: Vec<u32>,
}

impl Overlay {
    fn new() -> Self {
        Self {
            keys: vec![0; OV_CAP],
            vals: vec![0.0; OV_CAP],
            tags: vec![0; OV_CAP],
            gen: 0,
            touched: Vec::with_capacity(1024),
        }
    }

    #[inline]
    fn clear(&mut self) {
        self.touched.clear();
        self.gen = self.gen.wrapping_add(1);
        if self.gen == 0 {
            self.tags.fill(0);
            self.gen = 1;
        }
    }

    #[inline]
    fn slot(cell: u32) -> usize {
        let h = cell.wrapping_mul(0x9e37_79b1);
        (h ^ (h >> 16)) as usize & (OV_CAP - 1)
    }

    #[inline]
    fn get(&self, cell: u32, base: &[f32]) -> f32 {
        let mut i = Self::slot(cell);
        loop {
            if self.tags[i] != self.gen {
                return base[cell as usize];
            }
            if self.keys[i] == cell {
                return self.vals[i];
            }
            i = (i + 1) & (OV_CAP - 1);
        }
    }

    #[inline]
    fn add(&mut self, cell: u32, d: f32, base: &[f32]) {
        let mut i = Self::slot(cell);
        loop {
            if self.tags[i] != self.gen {
                self.tags[i] = self.gen;
                self.keys[i] = cell;
                self.vals[i] = base[cell as usize] + d;
                self.touched.push(i as u32);
                return;
            }
            if self.keys[i] == cell {
                self.vals[i] += d;
                return;
            }
            i = (i + 1) & (OV_CAP - 1);
        }
    }

    fn journal(&self, base: &[f32]) -> Vec<(u32, f32)> {
        let mut out = Vec::with_capacity(self.touched.len());
        for &i in self.touched.iter() {
            let i = i as usize;
            let c = self.keys[i];
            let d = self.vals[i] - base[c as usize];
            if d != 0.0 {
                out.push((c, d));
            }
        }
        out
    }
}

#[allow(clippy::too_many_arguments)]
fn sim_drop(
    px0: f32,
    pz0: f32,
    base: &[f32],
    n: usize,
    sea: f32,
    rb: f32,
    ov: &mut Overlay,
) -> Vec<(u32, f32)> {
    let inertia = 0.055f32;
    let capacity_factor = tun().kc;
    let min_slope = tun().eps_slope;
    let deposit_speed = 0.28f32;
    let erode_speed = 0.35f32;
    let evaporate = 0.015f32;
    let gravity = 5.0f32;
    let max_steps = 42;
    let nm1 = n - 1;
    let mut bi = [0u32; 196];
    let mut bw = [0.0f32; 196];

    let mut px = px0;
    let mut pz = pz0;
    let mut dx = 0.0f32;
    let mut dz = 0.0f32;
    let mut speed = 1.0f32;
    let mut water = 1.0f32;
    let mut sediment = 0.0f32;

    for _ in 0..max_steps {
        let ix = px as usize;
        let iz = pz as usize;
        if ix >= nm1 || iz >= nm1 {
            break;
        }
        let u = px - ix as f32;
        let v = pz - iz as f32;
        let k = iz * n + ix;
        let h00 = ov.get(k as u32, base);
        let h10 = ov.get((k + 1) as u32, base);
        let h01 = ov.get((k + n) as u32, base);
        let h11 = ov.get((k + n + 1) as u32, base);

        let gx = (h10 - h00) * (1.0 - v) + (h11 - h01) * v;
        let gz = (h01 - h00) * (1.0 - u) + (h11 - h10) * u;
        let hh = h00 * (1.0 - u) * (1.0 - v) + h10 * u * (1.0 - v) + h01 * (1.0 - u) * v + h11 * u * v;
        if hh <= sea {
            break;
        }

        dx = dx * inertia - gx * (1.0 - inertia);
        dz = dz * inertia - gz * (1.0 - inertia);
        let len = (dx * dx + dz * dz).sqrt();
        if len < 1e-6 {
            break;
        }
        dx /= len;
        dz /= len;
        px += dx;
        pz += dz;
        if px < 0.0 || pz < 0.0 || px >= nm1 as f32 || pz >= nm1 as f32 {
            break;
        }

        let nix = px as usize;
        let niz = pz as usize;
        let nu = px - nix as f32;
        let nv = pz - niz as f32;
        let nk = niz * n + nix;
        let nh = ov.get(nk as u32, base) * (1.0 - nu) * (1.0 - nv)
            + ov.get((nk + 1) as u32, base) * nu * (1.0 - nv)
            + ov.get((nk + n) as u32, base) * (1.0 - nu) * nv
            + ov.get((nk + n + 1) as u32, base) * nu * nv;

        let dh = nh - hh;
        let cap = (-dh * speed * water * capacity_factor).max(min_slope);

        if sediment > cap || dh > 0.0 {
            let amount = if dh > 0.0 { dh.min(sediment) } else { (sediment - cap) * deposit_speed };
            sediment -= amount;
            ov.add(k as u32, amount * (1.0 - u) * (1.0 - v), base);
            ov.add((k + 1) as u32, amount * u * (1.0 - v), base);
            ov.add((k + n) as u32, amount * (1.0 - u) * v, base);
            ov.add((k + n + 1) as u32, amount * u * v, base);
        } else {
            let amount = ((cap - sediment) * erode_speed).min(-dh);
            let (fx, fz) = (ix as f32 + u, iz as f32 + v);
            let x0 = (fx - rb).floor().max(0.0) as usize;
            let x1 = ((fx + rb).ceil() as usize).min(nm1);
            let z0 = (fz - rb).floor().max(0.0) as usize;
            let z1 = ((fz + rb).ceil() as usize).min(nm1);
            let mut bn = 0usize;
            let mut wsum = 0.0f32;
            for cz in z0..=z1 {
                for cx in x0..=x1 {
                    let ddx = cx as f32 - fx;
                    let ddz = cz as f32 - fz;
                    let wgt = 1.0 - (ddx * ddx + ddz * ddz).sqrt() / rb;
                    if wgt > 0.0 && bn < bi.len() {
                        bi[bn] = (cz * n + cx) as u32;
                        bw[bn] = wgt;
                        wsum += wgt;
                        bn += 1;
                    }
                }
            }
            if wsum > 0.0 {
                let mut taken = 0.0f32;
                for q in 0..bn {
                    let cur = ov.get(bi[q], base).max(0.0);
                    let a = (amount * bw[q] / wsum).min(cur);
                    ov.add(bi[q], -a, base);
                    taken += a;
                }
                sediment += taken;
            }
        }
        speed = (speed * speed + dh.abs() * gravity).sqrt().min(8.0);
        water *= 1.0 - evaporate;
    }
    ov.journal(base)
}

pub(crate) fn erode_parallel(h: &mut [f32], n: usize, count: u32, seed: u32, sea: f32, cell: f32) {
    // mesmas gotas da versão serial, sorteadas na mesma ordem
    let mut rng = Rng::new(seed.wrapping_add(12345));
    let count = count as usize;
    let mut params: Vec<[f32; 2]> = Vec::with_capacity(count);
    for _ in 0..count {
        let px = rng.f32() * (n as f32 - 3.0) + 1.0;
        let pz = rng.f32() * (n as f32 - 3.0) + 1.0;
        params.push([px, pz]);
    }

    let rb = (tun().brush_m / cell).clamp(1.5, 6.0);
    let threads = std::env::var("WORLDGEN_ERODE_THREADS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or_else(|| thread::available_parallelism().map_or(1, |v| v.get()))
        .clamp(1, 64);

    let mut start = 0usize;
    while start < count {
        // a erosão por gotas é a etapa mais longa: progresso a cada 32 blocos
        if start.is_multiple_of(ERODE_BLOCK * 32) {
            progress(0.40 + 0.30 * start as f32 / count.max(1) as f32, "erosao");
        }
        let end = (start + ERODE_BLOCK).min(count);
        let cnt = end - start;
        let nt = threads.min(cnt).max(1);
        let mut results: Vec<(usize, Vec<(u32, f32)>)> = Vec::with_capacity(cnt);
        let base: &[f32] = h;
        thread::scope(|s| {
            let mut handles = Vec::with_capacity(nt);
            for t in 0..nt {
                let params = &params;
                handles.push(s.spawn(move || {
                    let mut ov = Overlay::new();
                    let mut out: Vec<(usize, Vec<(u32, f32)>)> =
                        Vec::with_capacity(cnt.div_ceil(nt));
                    let mut idx = start + t;
                    while idx < end {
                        ov.clear();
                        let [px, pz] = params[idx];
                        out.push((idx, sim_drop(px, pz, base, n, sea, rb, &mut ov)));
                        idx += nt;
                    }
                    out
                }));
            }
            for hd in handles {
                results.extend(hd.join().unwrap());
            }
        });
        // ordem fixa: aplica os deltas na ordem dos índices das gotas
        results.sort_unstable_by_key(|x| x.0);
        for (_, j) in results {
            for (c, d) in j {
                h[c as usize] += d;
            }
        }
        start = end;
    }
}
