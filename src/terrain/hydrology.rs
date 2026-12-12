//! Hidrologia: priority-flood, D-Infinity, lagos, rios e ligação lago-rio.

use super::backends::TerrainGenerator;
use super::tuning::{tun, f2};
use super::noise::{clamp01, Noise};
use super::util::{hash01, mix32};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

// ---------------------------------------------------------------- 3. D-Infinity
/// Roteamento de fluxo multiplo: cada celula divide sua area entre os vizinhos
/// que estao mais baixos na superficie preenchida, com peso proporcional a
/// slope^p (D-Infinity). Onde nao ha declividade (lagos/planicies), usa a arvore
/// do priority flood como unicoescape.
pub(crate) fn dinf_accumulation(
    h: &[f32],
    filled: &[f32],
    parent: &[u32],
    order: &[u32],
    n: usize,
    cell: f32,
    p: f32,
) -> Vec<f32> {
    let nn = n * n;
    let mut acc = vec![1.0f32; nn]; // 1 celula de area (chuva uniforme)
    let ni = n as i32;
    for &kk in order.iter().rev() {
        let k = kk as usize;
        let (i, j) = ((k % n) as i32, (k / n) as i32);
        let level = filled[k];
        let mut ws: [(usize, f32); 8] = [(0, 0.0); 8];
        let mut cnt = 0usize;
        let mut sum = 0.0f32;
        for dj in -1i32..=1 {
            for di in -1i32..=1 {
                if di == 0 && dj == 0 {
                    continue;
                }
                let (ii, jj) = (i + di, j + dj);
                if ii < 0 || jj < 0 || ii >= ni || jj >= ni {
                    continue;
                }
                let nb = (jj as usize) * n + (ii as usize);
                let drop = level - filled[nb];
                if drop <= 0.0 {
                    continue;
                }
                let dist = cell * if di != 0 && dj != 0 { 2.0f32.sqrt() } else { 1.0 };
                let sl = drop / dist;
                let w = sl.powf(p);
                if w > 0.0 {
                    ws[cnt] = (nb, w);
                    cnt += 1;
                    sum += w;
                }
            }
        }
        if cnt == 0 {
            let pa = parent[k];
            if pa != NONE {
                acc[pa as usize] += acc[k];
            }
        } else {
            let share = acc[k] / sum;
            for &(nb, w) in ws[..cnt].iter() {
                acc[nb] += share * w;
            }
        }
    }
    let _ = h;
    acc
}

// ---------------------------------------------------------------- drenagem
const NONE: u32 = u32::MAX;

pub(crate) struct Flood {
    /// superfície com as depressões preenchidas até o nível de transbordo
    pub(crate) filled: Vec<f32>,
    /// célula "a jusante" (por onde a água sai); NONE nas bordas
    pub(crate) parent: Vec<u32>,
    /// células na ordem em que o flood as visitou (montante vem depois de jusante)
    pub(crate) order: Vec<u32>,
}

/// chave ordenável de f32 -> u32 (funciona com valores negativos)
#[inline]
fn fkey(v: f32) -> u32 {
    let b = v.to_bits();
    if b >> 31 == 1 { !b } else { b | 0x8000_0000 }
}

/// Priority-Flood (Barnes et al.) a partir das bordas, com 8 vizinhos. Além da
/// superfície preenchida, guarda a árvore de drenagem: cada célula drena para a
/// célula que a descobriu, então toda água chega a uma borda, sem becos sem saída.
pub(crate) fn priority_flood(h: &[f32], n: usize, sea: f32) -> Flood {
    let nn = n * n;
    let mut filled = vec![f32::NAN; nn];
    let mut parent = vec![NONE; nn];
    let mut order: Vec<u32> = Vec::with_capacity(nn);
    // chave = (nível, desempate aleatório, índice). O desempate aleatório é o que
    // evita rios em linha reta nas bacias planas: células de mesmo nível são
    // visitadas em ordem aleatória, e a árvore de drenagem sai ramificada/sinuosa
    // em vez de em linhas de varredura.
    let mut heap: BinaryHeap<Reverse<(u32, u32, u32)>> = BinaryHeap::with_capacity(8 * n);

    {
        let mut seed = |k: usize| {
            if filled[k].is_nan() {
                let v = h[k].max(sea);
                filled[k] = v;
                heap.push(Reverse((fkey(v), mix32(k as u32), k as u32)));
            }
        };
        for i in 0..n {
            seed(i);
            seed((n - 1) * n + i);
            seed(i * n);
            seed(i * n + n - 1);
        }
    }

    while let Some(Reverse((_, _, kk))) = heap.pop() {
        let k = kk as usize;
        order.push(kk);
        let level = filled[k];
        let (i, j) = ((k % n) as i32, (k / n) as i32);
        for dj in -1i32..=1 {
            for di in -1i32..=1 {
                if di == 0 && dj == 0 {
                    continue;
                }
                let (ni, nj) = (i + di, j + dj);
                if ni < 0 || nj < 0 || ni >= n as i32 || nj >= n as i32 {
                    continue;
                }
                let nb = nj as usize * n + ni as usize;
                if filled[nb].is_nan() {
                    let v = h[nb].max(level);
                    filled[nb] = v;
                    parent[nb] = kk;
                    heap.push(Reverse((fkey(v), mix32(nb as u32), nb as u32)));
                }
            }
        }
    }
    Flood { filled, parent, order }
}

// ---------------------------------------------------------------- rios
/// Suaviza um campo com box blur 3x3 separável (tira o serrilhado de grade).
fn blur3(a: &mut [f32], n: usize, backend: &dyn TerrainGenerator) {
    let mut tmp = vec![0.0f32; n * n];
    backend.blur_rows(a, &mut tmp, n);
    backend.blur_cols(&tmp, a, n);
}
/// Rios nascem do acúmulo de fluxo: onde a área de drenagem passa de
/// `RIVER_MIN_KM2` a célula vira rio. Segue os vales, forma afluentes sozinho e
/// engrossa rio abaixo (largura ~ sqrt da bacia). O centro de cada carimbo é
/// deslocado por um campo de ruído suave (meandros), e a máscara/leito são
/// suavizados no fim, então o traçado não fica preso à grade de células.
/// Devolve a intensidade do rio (0..1) e escava `h` no leito.
///
/// Liga cada lago ao rio mais próximo por um canal curto. A busca é em largura
/// limitada (algumas centenas de metros): o canal segue o caminho de menor
/// esforço e só é escavado se o divisor não for alto demais. O nível d'água do
/// canal interpola entre o lago e o rio, então as duas massas se encontram.
pub(crate) fn connect_water(
    h: &mut [f32],
    lake: &[f32],
    river: &mut [f32],
    n: usize,
    cell: f32,
    world: f32,
    sea: f32,
) {
    let nn = n * n;
    // 1 = lago não processado, 2 = lago já processado, 3 = terra visitada
    let mut mark = vec![0u8; nn];
    for k in 0..nn {
        if lake[k] > sea {
            mark[k] = 1;
        }
    }

    // alcance proporcional ao mundo, não um valor fixo em metros: o mesmo
    // "perto" vale num mundo pequeno e num grande. A busca é em largura, então
    // o custo cresce com o alcance; o orçamento evita travar em grades enormes.
    let max_cells = (world * tun().river_link_frac / cell).clamp(16.0, 4096.0) as i32;
    let budget: usize = 600_000; // células expandidas por lago, no máximo
    let mut comp: Vec<u32> = Vec::new();
    let mut stack: Vec<u32> = Vec::new();
    // (célula, posição do pai na fila, célula-semente do lago, distância)
    let mut q: Vec<(u32, u32, u32, i32)> = Vec::new();

    let (mut links, mut comps, mut tries, mut cuts) = (0usize, 0usize, 0usize, 0usize);
    for k0 in 0..nn {
        if mark[k0] != 1 {
            continue;
        }
        // componente conexa do lago
        comps += 1;
        comp.clear();
        stack.clear();
        stack.push(k0 as u32);
        mark[k0] = 2;
        while let Some(c) = stack.pop() {
            comp.push(c);
            let ci = c as usize;
            let (i, j) = (ci % n, ci / n);
            let nb = [
                (i > 0).then(|| ci - 1),
                (i + 1 < n).then(|| ci + 1),
                (j > 0).then(|| ci - n),
                (j + 1 < n).then(|| ci + n),
            ];
            for x in nb.into_iter().flatten() {
                if mark[x] == 1 {
                    mark[x] = 2;
                    stack.push(x as u32);
                }
            }
        }

        // BFS da borda do lago para fora, procurando um rio
        q.clear();
        for &c in comp.iter() {
            let ci = c as usize;
            let (i, j) = (ci % n, ci / n);
            let nb = [
                (i > 0).then(|| ci - 1),
                (i + 1 < n).then(|| ci + 1),
                (j > 0).then(|| ci - n),
                (j + 1 < n).then(|| ci + n),
            ];
            for x in nb.into_iter().flatten() {
                if mark[x] == 0 {
                    mark[x] = 3;
                    q.push((x as u32, u32::MAX, c, 1));
                }
            }
        }
        let mut head = 0usize;
        let mut hit: Option<usize> = None;
        while head < q.len() {
            let (c, _, _, d) = q[head];
            if d > max_cells || q.len() > budget {
                break;
            }
            head += 1;
            let ci = c as usize;
            if river[ci] >= 0.06 && h[ci] > sea {
                hit = Some(head - 1);
                break;
            }
            if d == max_cells {
                continue;
            }
            let (i, j) = (ci % n, ci / n);
            let nb = [
                (i > 0).then(|| ci - 1),
                (i + 1 < n).then(|| ci + 1),
                (j > 0).then(|| ci - n),
                (j + 1 < n).then(|| ci + n),
            ];
            for x in nb.into_iter().flatten() {
                if mark[x] == 0 {
                    mark[x] = 3;
                    q.push((x as u32, (head - 1) as u32, q[head - 1].2, d + 1));
                }
            }
        }

        if let Some(p) = hit {
            tries += 1;
            // reconstrói o caminho rio -> lago
            let mut path: Vec<u32> = Vec::new();
            let mut pos = p;
            let mut lake_cell;
            loop {
                let (c, pp, seed, _) = q[pos];
                path.push(c);
                lake_cell = seed;
                if pp == u32::MAX {
                    break;
                }
                pos = pp as usize;
            }
            path.push(lake_cell);
            path.reverse(); // lago -> rio

            let ci_r = *path.last().unwrap() as usize;
            let lw = lake[lake_cell as usize];
            let rw = h[ci_r] + 0.8 + 2.5 * river[ci_r];
            let rim = path[1..path.len() - 1]
                .iter()
                .map(|&c| h[c as usize])
                .fold(f32::NEG_INFINITY, f32::max);
            let over = (rim - lw.min(rw)).max(0.0);
            if over > tun().river_link_cut {
                cuts += 1;
            } else {
                links += 1;
                if std::env::var_os("DBG_LINK").is_some() {
                    let li = lake_cell as usize;
                    eprintln!(
                        "[link] lago ({:.0},{:.0}) -> rio a {:.0} m · divisor {:.0} m · {:.0} m de desnível",
                        (li % n) as f32 * cell,
                        (li / n) as f32 * cell,
                        (path.len() as f32 - 1.0) * cell,
                        over,
                        (lw - rw).abs(),
                    );
                }
                let m = path.len();
                for (t, &c) in path.iter().enumerate() {
                    let ci = c as usize;
                    if lake[ci] > sea {
                        continue;
                    }
                    let f = t as f32 / (m.max(2) - 1) as f32;
                    let ws = lw + (rw - lw) * f;
                    let inten = 0.55f32;
                    river[ci] = river[ci].max(inten);
                    let bed = ws - (0.8 + 2.5 * inten);
                    if h[ci] > bed {
                        h[ci] = bed;
                    }
                    // alarga o canal em 1 célula para não virar um risco de 1 pixel
                    let (i, j) = (ci % n, ci / n);
                    let nb = [
                        (i > 0).then(|| ci - 1),
                        (i + 1 < n).then(|| ci + 1),
                        (j > 0).then(|| ci - n),
                        (j + 1 < n).then(|| ci + n),
                    ];
                    for x in nb.into_iter().flatten() {
                        if lake[x] > sea {
                            continue;
                        }
                        river[x] = river[x].max(0.30);
                        let bed = ws - (0.8 + 2.5 * 0.30);
                        if h[x] > bed {
                            h[x] = bed;
                        }
                    }
                }
            }
        }

        // libera a marca da terra visitada (lagos ficam como processados)
        for e in q.iter() {
            mark[e.0 as usize] = 0;
        }
    }
    if std::env::var_os("DBG_LINK").is_some() {
        eprintln!(
            "[link] {comps} lago(s) · {tries} acharam rio · {cuts} barrados pelo divisor · {links} ligados"
        );
    }
}

#[allow(clippy::too_many_arguments)] // etapas do rio recebem cada campo por referência
pub(crate) fn carve_rivers(
    h: &mut [f32],
    flood: &Flood,
    lake: &[f32],
    landm: &[f32],
    acc: &[f32],
    n: usize,
    cell: f32,
    sea: f32,
    density: f32,
    noise: &Noise,
    backend: &dyn TerrainGenerator,
) -> Vec<f32> {
    let nn = n * n;

    // maior altitude a montante de cada célula: rio só existe se a bacia
    // alcança as partes altas (RIVER_SRC_H)
    let mut up: Vec<f32> = h.to_vec();
    for &k in flood.order.iter().rev() {
        let p = flood.parent[k as usize];
        if p != NONE && up[k as usize] > up[p as usize] {
            up[p as usize] = up[k as usize];
        }
    }

    // "leva a um lago": algum lago na cadeia de jusante da célula
    let mut to_lake = vec![false; nn];
    for &k in flood.order.iter() {
        let k = k as usize;
        let p = flood.parent[k];
        to_lake[k] = lake[k] > sea || (p != NONE && to_lake[p as usize]);
    }

    // densidade > 1 baixa o limiar de área (mais rios e afluentes)
    if std::env::var_os("DBG_RIVER").is_some() {
        let mx = acc.iter().cloned().fold(0.0f32, f32::max) * cell * cell * 1.0e-6;
        let upmx = up.iter().cloned().fold(f32::MIN, f32::max);
        eprintln!("[river] maior bacia {mx:.1} km² · maior altitude a montante {upmx:.0} m · célula {cell:.1} m");
    }
    let world = cell * (n - 1) as f32;
    let min_km2 = world * world * 1.0e-6 * tun().river_min_frac / density.clamp(0.2, 8.0);
    let min_acc = ((min_km2 * 1.0e6) / (cell * cell)).max(1.0);
    let mut river = vec![0.0f32; nn];
    let mut carved = vec![0.0f32; nn]; // profundidade alvo (máximo, não soma)
    let n_i = n as i32;
    let sec_year = 31_557_600.0f32;
    let rain = tun().rain_mm_yr * 0.001;

    for k in 0..nn {
        if up[k] < tun().river_src_h || h[k] <= sea || lake[k] > sea || landm[k] < 0.9 {
            continue;
        }
        // montanha: rios e afluentes normais. Planície: só o trecho que leva a um
        // lago, e só rio grande (afluentes pequenos não entram).
        let plain = h[k] < tun().plain_h;
        if plain && !to_lake[k] {
            continue;
        }
        if acc[k] < if plain { min_acc * 4.0 } else { min_acc } {
            continue;
        }

        // --- 3. hidrologia: vazão, Manning e Lei de Hack ---
        let a_km2 = acc[k] * cell * cell * 1.0e-6;
        let q = a_km2 * 1.0e6 * rain / sec_year; // m³/s
        let width = (tun().w_coeff * q.sqrt()).max(2.0 * cell);
        let (ci, cj) = ((k % n) as i32, (k / n) as i32);
        let (i0, i1) = ((ci.saturating_sub(1)) as usize, ((ci + 1).min(n_i - 1)) as usize);
        let (j0, j1) = ((cj.saturating_sub(1)) as usize, ((cj + 1).min(n_i - 1)) as usize);
        let dx = (h[k - ci as usize + i1] - h[k - ci as usize + i0]) / ((i1 - i0) as f32 * cell);
        let dz = (h[j1 * n + ci as usize] - h[j0 * n + ci as usize]) / ((j1 - j0) as f32 * cell);
        let s = (dx * dx + dz * dz).sqrt().max(0.002);
        // v = R^(2/3) S^(1/2)/n,  Q = v W d  ->  d = (Q n / (W S^1/2))^(3/5)
        let depth = ((q * tun().manning_n / (width * s.sqrt())).powf(0.6) * tun().depth_scale)
            .clamp(1.0, 42.0);
        // L = c A^h (Hack): controla o comprimento/meandro do canal
        let l_km = tun().hack_c * a_km2.powf(tun().hack_h);
        let sigma = (width / cell * tun().river_brush).max(tun().river_brush_min);
        let intensity = 0.35 + 0.65 * clamp01(a_km2 / (60.0 / density.clamp(0.2, 8.0)));

        // meandro: desloca o centro por um campo suave (coerente entre vizinhos)
        let (wx, wz) = (ci as f32 * cell, cj as f32 * cell);
        let amp = ((l_km * 15.0) / cell).clamp(0.5, 8.0);
        let cx = ci as f32 + amp * noise.fbm(wx / 380.0 + 7.0, wz / 380.0 + 3.0, f2());
        let cz = cj as f32 + amp * noise.fbm(wx / 380.0 + 19.0, wz / 380.0 + 29.0, f2());

        let rad = (sigma * 2.6).ceil() as i32 + 1;
        let inv2s2 = 1.0 / (2.0 * sigma * sigma);
        let (xi, zj) = (cx.round() as i32, cz.round() as i32);

        for dj in -rad..=rad {
            let j = zj + dj;
            if j < 0 || j >= n_i {
                continue;
            }
            for di in -rad..=rad {
                let i = xi + di;
                if i < 0 || i >= n_i {
                    continue;
                }
                let (ddx, ddz) = (i as f32 - cx, j as f32 - cz);
                let g = (-(ddx * ddx + ddz * ddz) * inv2s2).exp();
                if g < 0.02 {
                    continue;
                }
                let kk = j as usize * n + i as usize;
                // não escava mar nem lago
                if h[kk] <= sea || lake[kk] > sea {
                    continue;
                }
                if depth * g > carved[kk] {
                    carved[kk] = depth * g;
                }
                if g * intensity > river[kk] {
                    river[kk] = g * intensity;
                }
            }
        }
    }

    drop(up);
    drop(to_lake);

    // suaviza leito e máscara (tira o degrau de 1 célula)
    blur3(&mut carved, n, backend);
    blur3(&mut river, n, backend);
    for r in river.iter_mut() {
        *r = (*r * 1.35).min(1.0); // o blur reduz o pico; compensa
    }

    for k in 0..nn {
        if carved[k] > 0.0 {
            // nunca inunda o interior: só a foz pode ir abaixo do mar
            let floor = if h[k] < sea + 3.0 { sea - 1.0 } else { sea + 1.5 };
            h[k] = (h[k] - carved[k]).max(floor.min(h[k]));
        }
    }
    river
}

/// Bacias fechadas viram lagos (medidos ANTES de escavar os rios, para um canal
/// de rio nunca ser confundido com lago). Bacias pequenas/rasas ficam; as
/// grandes/fundas demais viram planície com relevo suave. Ajusta `h` nos dois
/// casos e devolve o nível d'água por célula (`== sea` = sem lago).
pub(crate) fn find_lakes(
    h: &mut [f32],
    filled: &[f32],
    n: usize,
    cell: f32,
    sea: f32,
    noise: &Noise,
) -> Vec<f32> {
    let nn = n * n;
    let mut lake = vec![sea; nn];
    let is_pit = |k: usize, h: &[f32]| filled[k] > sea + 0.05 && filled[k] > h[k] + 0.5;
    let mut seen = vec![false; nn];
    let mut stack: Vec<usize> = Vec::new();
    let mut comp: Vec<usize> = Vec::new();
    let mut fills: Vec<(usize, f32)> = Vec::new();
    for k0 in 0..nn {
        if seen[k0] || !is_pit(k0, h) {
            continue;
        }
        let level = filled[k0];
        seen[k0] = true;
        stack.clear();
        comp.clear();
        stack.push(k0);
        comp.push(k0);
        let mut bed = h[k0];
        while let Some(c) = stack.pop() {
            let (i, j) = (c % n, c / n);
            let nb = [
                (i > 0).then(|| c - 1),
                (i + 1 < n).then(|| c + 1),
                (j > 0).then(|| c - n),
                (j + 1 < n).then(|| c + n),
            ];
            for x in nb.into_iter().flatten() {
                if seen[x] || !is_pit(x, h) || (filled[x] - level).abs() > 6.0 {
                    continue;
                }
                seen[x] = true;
                stack.push(x);
                comp.push(x);
                bed = bed.min(h[x]);
            }
        }
        // lagos pequenos: sempre nas montanhas, só alguns poucos nas planícies;
        // o resto vira terra plana
        let alpine = level >= tun().lake_alpine_h;
        let lucky = alpine || hash01(k0 as u32 ^ 0xa5a5_1f1f) < tun().lake_plain_keep;
        let area = comp.len() as f32 * cell * cell; // m²: o critério não depende da grade
        let max_area = if alpine { tun().lake_max_alpine_m2 } else { tun().lake_max_plain_m2 };
        let keep = area >= tun().lake_min_m2 && area <= max_area && (level - bed) <= tun().lake_max_depth && lucky;
        for &c in comp.iter() {
            if keep {
                lake[c] = level;
            } else {
                fills.push((c, level));
            }
        }
    }
    // bacia grande demais/funda demais: vira planície, mas com relevo suave
    // (um plano perfeito fica artificial e faz o rio correr em linha reta)
    for (c, level) in fills {
        let x = (c % n) as f32 * cell;
        let y = (c / n) as f32 * cell;
        let undul = clamp01(0.5 + 0.5 * noise.fbm(x / 450.0 + 41.0, y / 450.0 + 23.0, f2()));
        h[c] = h[c].max(level + 1.4 * undul);
    }
    lake
}
