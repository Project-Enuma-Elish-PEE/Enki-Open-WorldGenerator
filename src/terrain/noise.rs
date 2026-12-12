//! Ruído de gradiente (Perlin 2D) + fBm / ridged multifractal / domain warp.
//! Sem dependências: tudo hash-based, determinístico por seed.

#[inline]
fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
/// Smoothstep de Hermite: 0 até `e0`, 1 a partir de `e1`, suave no meio.
pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
/// Prende `x` no intervalo 0..1.
pub fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

#[derive(Clone, Copy)]
/// Parâmetros de fBm (fractal brownian motion).
pub struct Fbm {
    /// Número de oitavas somadas.
    pub octaves: u32,
    /// Fator de frequência entre oitavas (2 = dobra a frequência).
    pub lacunarity: f32,
    /// Amplitude de cada oitava em relação à anterior.
    pub gain: f32,
}

impl Default for Fbm {
    fn default() -> Self {
        Self { octaves: 5, lacunarity: 2.0, gain: 0.5 }
    }
}

/// Ruído de gradiente determinístico por seed (Perlin 2D e variantes).
pub struct Noise {
    seed: u32,
}

impl Noise {
    /// Cria o ruído com a `seed` dada: mesma seed, mesmo resultado.
    pub fn new(seed: u32) -> Self {
        Self { seed }
    }

    #[inline]
    fn hash(&self, x: i32, y: i32) -> u32 {
        let mut h = (x as u32).wrapping_mul(0x27d4_eb2d)
            ^ (y as u32).wrapping_mul(0x1656_67b1)
            ^ self.seed.wrapping_mul(0x9e37_79b9);
        h ^= h >> 15;
        h = h.wrapping_mul(0x85eb_ca6b);
        h ^= h >> 13;
        h = h.wrapping_mul(0xc2b2_ae35);
        h ^= h >> 16;
        h
    }

    #[inline]
    fn grad(&self, ix: i32, iy: i32, fx: f32, fy: f32) -> f32 {
        let h = self.hash(ix, iy) & 7;
        let (u, v) = if h < 4 { (fx, fy) } else { (fy, fx) };
        let a = if h & 1 == 0 { u } else { -u };
        let b = if h & 2 == 0 { v } else { -v };
        a + b
    }

    /// Perlin 2D, saída ~[-1, 1]
    /// Perlin 2D, em `-1..1`.
    pub fn perlin(&self, x: f32, y: f32) -> f32 {
        let xf = x.floor();
        let yf = y.floor();
        let (ix, iy) = (xf as i32, yf as i32);
        let fx = x - xf;
        let fy = y - yf;
        let u = fade(fx);
        let v = fade(fy);
        let n00 = self.grad(ix, iy, fx, fy);
        let n10 = self.grad(ix + 1, iy, fx - 1.0, fy);
        let n01 = self.grad(ix, iy + 1, fx, fy - 1.0);
        let n11 = self.grad(ix + 1, iy + 1, fx - 1.0, fy - 1.0);
        lerp(lerp(n00, n10, u), lerp(n01, n11, u), v)
    }

    /// fBm clássico, saída ~[-1, 1]
    /// Soma de oitavas de Perlin, normalizada para `-1..1`.
    pub fn fbm(&self, x: f32, y: f32, f: Fbm) -> f32 {
        let mut amp = 1.0;
        let mut freq = 1.0;
        let mut sum = 0.0;
        let mut norm = 0.0;
        for _ in 0..f.octaves {
            sum += amp * self.perlin(x * freq, y * freq);
            norm += amp;
            amp *= f.gain;
            freq *= f.lacunarity;
        }
        sum / norm
    }

    /// Ridged multifractal: sum 1/2^i * (1 - |noise|)^2  -> 0..1
    /// Vales suaves do Perlin viram cristas afiadas.
    /// Multifractal *ridged*: cristas afiadas (`1 - |perlin|`) somadas por oitava.
    pub fn ridged(&self, x: f32, y: f32, f: Fbm) -> f32 {
        let mut amp = 1.0;
        let mut freq = 1.0;
        let mut sum = 0.0;
        let mut norm = 0.0;
        for _ in 0..f.octaves {
            let n = 1.0 - self.perlin(x * freq, y * freq).abs();
            sum += amp * n * n;
            norm += amp;
            amp *= f.gain;
            freq *= f.lacunarity;
        }
        sum / norm
    }

    /// Domain warping: distorce a coordenada com outro ruído.
    /// Domain warp: deslocamento `(dx, dy)` para distorcer as coordenadas.
    pub fn warp(&self, x: f32, y: f32, freq: f32, strength: f32) -> (f32, f32) {
        let f = Fbm { octaves: 3, lacunarity: 2.0, gain: 0.707 }; // H=0.5 (warp)
        let qx = self.fbm(x * freq, y * freq, f);
        let qy = self.fbm(x * freq + 5.2, y * freq + 1.3, f);
        (x + strength * qx, y + strength * qy)
    }

    /// valor 0..1
    /// fBm reescalado para `0..1`.
    pub fn unit(&self, x: f32, y: f32, f: Fbm) -> f32 {
        self.fbm(x, y, f) * 0.5 + 0.5
    }
}
