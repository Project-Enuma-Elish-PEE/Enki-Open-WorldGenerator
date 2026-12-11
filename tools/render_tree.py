#!/usr/bin/env python3
"""Rasterizador mínimo de OBJ (madeira/folha) para conferir silhueta."""
import sys, math
import numpy as np
from PIL import Image

def load(path):
    V, F, mat = [], [], 'wood'
    for ln in open(path):
        if ln.startswith('v '):
            V.append([float(x) for x in ln.split()[1:4]])
        elif ln.startswith('usemtl'):
            mat = ln.split()[1]
        elif ln.startswith('f '):
            ids = [int(t.split('/')[0]) - 1 for t in ln.split()[1:]]
            for k in range(1, len(ids) - 1):
                F.append((ids[0], ids[k], ids[k + 1], mat))
    return np.array(V, dtype=np.float64), F

WOOD = np.array([112, 82, 58], dtype=float)
LEAF = np.array([74, 124, 58], dtype=float)
LEAF2 = np.array([92, 146, 66], dtype=float)
BG = np.array([236, 240, 234], dtype=float)

def render(V, F, yaw, pitch, W, H, ss=2):
    W, H = W * ss, H * ss
    c, s = math.cos(yaw), math.sin(yaw)
    cp, sp = math.cos(pitch), math.sin(pitch)
    Rz = np.array([[c, 0, s], [0, 1, 0], [-s, 0, c]])
    Rx = np.array([[1, 0, 0], [0, cp, -sp], [0, sp, cp]])
    P = V @ Rz.T @ Rx.T
    lo, hi = P.min(0), P.max(0)
    ctr = (lo + hi) / 2
    span = max(hi - lo)
    sc = 0.92 * min(W, H) / max(span, 1e-6)
    X = (P[:, 0] - ctr[0]) * sc + W / 2
    Y = -(P[:, 1] - ctr[1]) * sc + H / 2
    Z = P[:, 2]
    light = np.array([0.45, 0.75, 0.5]); light /= np.linalg.norm(light)
    img = np.tile(BG, (H * W, 1))
    zbuf = np.full(H * W, 1e18)
    for a, b, d, mat in F:
        x0, x1, x2 = X[a], X[b], X[d]
        y0, y1, y2 = Y[a], Y[b], Y[d]
        area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0)
        if abs(area) < 1e-9:
            continue
        n = np.cross(V[b] - V[a], V[d] - V[a])
        nl = np.linalg.norm(n)
        if nl < 1e-12:
            continue
        n /= nl
        lam = abs(float(n @ light))
        base = WOOD if mat == 'wood' else (LEAF if lam > 0.55 else LEAF2)
        col = np.clip(base * (0.55 + 0.75 * lam) + 26 * lam, 0, 255)
        minx = max(int(np.floor(min(x0, x1, x2))), 0)
        maxx = min(int(np.ceil(max(x0, x1, x2))), W - 1)
        miny = max(int(np.floor(min(y0, y1, y2))), 0)
        maxy = min(int(np.ceil(max(y0, y1, y2))), H - 1)
        if minx > maxx or miny > maxy:
            continue
        xs = np.arange(minx, maxx + 1) + 0.5
        ys = np.arange(miny, maxy + 1) + 0.5
        gx, gy = np.meshgrid(xs, ys)
        w0 = ((x1 - gx) * (y2 - gy) - (x2 - gx) * (y1 - gy)) / area
        w1 = ((x2 - gx) * (y0 - gy) - (x0 - gx) * (y2 - gy)) / area
        w2 = 1 - w0 - w1
        m = (w0 >= -1e-6) & (w1 >= -1e-6) & (w2 >= -1e-6)
        if not m.any():
            continue
        zz = w0 * Z[a] + w1 * Z[b] + w2 * Z[d]
        idx = (gy[m].astype(int) * W + gx[m].astype(int))
        zz = zz[m]
        better = zz < zbuf[idx]
        idx = idx[better]
        zbuf[idx] = zz[better]
        img[idx] = col
    img = img.reshape(H, W, 3).astype(np.uint8)
    im = Image.fromarray(img).resize((W // ss, H // ss), Image.LANCZOS)
    return im

if __name__ == '__main__':
    path, out = sys.argv[1], sys.argv[2]
    V, F = load(path)
    yaws = [0.6, 2.1, 3.8, 5.2]
    ims = [render(V, F, y, 0.18, 380, 560) for y in yaws]
    sheet = Image.new('RGB', (380 * len(ims), 560), (255, 255, 255))
    for i, im in enumerate(ims):
        sheet.paste(im, (380 * i, 0))
    sheet.save(out)
    print(out)
