// Campo climático de baixa frequência calculado na GPU.
// Espelha Noise::perlin / fbm / unit do CPU. O resultado é comparado com o CPU
// antes de ser usado; se divergir 1 bit, o gerador volta para o caminho CPU.

struct P {
    seed: u32,
    n: u32,
    world: f32,
    gain: f32,
    t_freq: f32,
    t_ox: f32,
    t_oy: f32,
    o_t: u32,
    h_freq: f32,
    h_ox: f32,
    h_oy: f32,
    o_h: u32,
    d_freq: f32,
    d_ox: f32,
    d_oy: f32,
    o_d: u32,
    disc_scale: f32,
    coast_wobble: f32,
    pad0: f32,
    pad1: f32,
};

@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read_write> out_t: array<f32>;
@group(0) @binding(2) var<storage, read_write> out_h: array<f32>;
@group(0) @binding(3) var<storage, read_write> out_w: array<f32>;
// coordenadas já divididas pelo CPU: [t_x][t_y][h_x][h_y][d_x][d_y]
@group(0) @binding(4) var<storage, read> coords: array<f32>;

// força o arredondamento de um produto antes de uma soma, para o driver não
// contrair em FMA e mudar o último bit (mesmos bits do CPU)
fn fix(v: f32) -> f32 {
    return bitcast<f32>(bitcast<u32>(v));
}

fn fade(t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    let inner = fix(t * 6.0) - 15.0;
    let inner2 = fix(t * inner) + 10.0;
    let r = fix(t3 * inner2);
    return r;
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    let d = b - a;
    let dt = fix(d * t);
    let r = a + dt;
    return r;
}

fn hash2(x: i32, y: i32, seed: u32) -> u32 {
    var h = (bitcast<u32>(x) * 0x27d4eb2du)
        ^ (bitcast<u32>(y) * 0x165667b1u)
        ^ (seed * 0x9e3779b9u);
    h = h ^ (h >> 15u);
    h = h * 0x85ebca6bu;
    h = h ^ (h >> 13u);
    h = h * 0xc2b2ae35u;
    h = h ^ (h >> 16u);
    return h;
}

fn grad(ix: i32, iy: i32, fx: f32, fy: f32, seed: u32) -> f32 {
    let h = hash2(ix, iy, seed) & 7u;
    var u = fx;
    var v = fy;
    if (h >= 4u) {
        u = fy;
        v = fx;
    }
    var a = u;
    if ((h & 1u) != 0u) {
        a = -u;
    }
    var b = v;
    if ((h & 2u) != 0u) {
        b = -v;
    }
    let r = a + b;
    return r;
}

fn perlin(x: f32, y: f32, seed: u32) -> f32 {
    let xf = floor(x);
    let yf = floor(y);
    let ix = i32(xf);
    let iy = i32(yf);
    let fx = x - xf;
    let fy = y - yf;
    let u = fade(fx);
    let v = fade(fy);
    let n00 = grad(ix, iy, fx, fy, seed);
    let n10 = grad(ix + 1, iy, fx - 1.0, fy, seed);
    let n01 = grad(ix, iy + 1, fx, fy - 1.0, seed);
    let n11 = grad(ix + 1, iy + 1, fx - 1.0, fy - 1.0, seed);
    return lerp(lerp(n00, n10, u), lerp(n01, n11, u), v);
}

fn fbm(x: f32, y: f32, oct: u32, lac: f32, gain: f32, seed: u32) -> f32 {
    var amp = 1.0;
    var freq = 1.0;
    var sum = 0.0;
    for (var i = 0u; i < oct; i = i + 1u) {
        let nz = perlin(x * freq, y * freq, seed);
        let term = fix(amp * nz);
        let s = sum + term;
        sum = s;
        amp = amp * gain;
        freq = freq * lac;
    }
    // devolve a soma CRUA: a normalização (sum/norm) e o *0.5+0.5 do `unit`
    // ficam no CPU (gpu.rs), onde o arredondamento é o mesmo do gerador
    return sum;
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= p.n || gid.y >= p.n) {
        return;
    }
    let n = p.n;
    let k = gid.y * n + gid.x;
    let tx = coords[gid.x];
    let ty = coords[n + gid.y];
    let hx = coords[2u * n + gid.x];
    let hy = coords[3u * n + gid.y];
    let dx = coords[4u * n + gid.x];
    let dy = coords[5u * n + gid.y];

    out_t[k] = fbm(tx, ty, p.o_t, 2.0, p.gain, p.seed);
    out_h[k] = fbm(hx, hy, p.o_h, 2.0, p.gain, p.seed);

    // a distância ao centro e a combinação (d*escala + ruído*amplitude) ficam
    // no CPU: sqrt/contração FMA do driver mudariam os últimos bits
    out_w[k] = fbm(dx, dy, p.o_d, 2.0, p.gain, p.seed);
}
