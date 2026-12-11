struct Cam {
  view_proj: mat4x4<f32>,
  eye: vec4<f32>,
  sun: vec4<f32>,
  fog: vec4<f32>,
  time: vec4<f32>,
  fwd: vec4<f32>,
  up: vec4<f32>,
};
@group(0) @binding(0) var<uniform> cam: Cam;

struct VIn {
  @location(0) pos: vec3<f32>,
  @location(1) nrm: vec3<f32>,
  @location(2) col: vec3<f32>,
};

struct VOut {
  @builtin(position) clip: vec4<f32>,
  @location(0) wp: vec3<f32>,
  @location(1) nrm: vec3<f32>,
  @location(2) col: vec3<f32>,
};

@vertex
fn vs(i: VIn) -> VOut {
  var o: VOut;
  o.clip = cam.view_proj * vec4<f32>(i.pos, 1.0);
  o.wp = i.pos;
  o.nrm = i.nrm;
  o.col = i.col;
  return o;
}

fn hash2(p: vec2<f32>) -> f32 {
  return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

fn noise2(p: vec2<f32>) -> f32 {
  let i = floor(p);
  let f = fract(p);
  let u = f * f * (3.0 - 2.0 * f);
  let a = hash2(i);
  let b = hash2(i + vec2<f32>(1.0, 0.0));
  let c = hash2(i + vec2<f32>(0.0, 1.0));
  let d = hash2(i + vec2<f32>(1.0, 1.0));
  return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
  let lo = c / 12.92;
  let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
  return select(hi, lo, c <= vec3<f32>(0.04045));
}

@fragment
fn fs(i: VOut) -> @location(0) vec4<f32> {
  // detalhe procedural: quebra o aspecto de argila lisa
  let p = i.wp.xz;
  let d1 = noise2(p * 0.55);
  let d2 = noise2(p * 2.7 + vec2<f32>(13.0, 7.0));
  let d3 = noise2(p * 9.0 + vec2<f32>(3.0, 11.0));
  let dcam = distance(i.wp, cam.eye.xyz);
  let dlod = exp(-dcam / 5000.0);
  let det = mix(0.5, d1 * 0.55 + d2 * 0.3 + d3 * 0.15, dlod);
  let dn = vec3<f32>((d2 - 0.5) * 0.35, 0.0, (d3 - 0.5) * 0.35) * dlod;

  let n = normalize(i.nrm + dn);
  let l = normalize(cam.sun.xyz);
  var base = srgb_to_linear(i.col);
  base *= 0.84 + 0.34 * det;
  // variação sutil de tom: verde -> musgo/terra
  base = mix(base, base * vec3<f32>(1.06, 0.98, 0.88), clamp((d1 - 0.45) * 1.6, 0.0, 1.0) * 0.5);

  let ndl = max(dot(n, l), 0.0);
  // luz hemisférica: céu em cima, rebatida no chão
  let sky = vec3<f32>(0.30, 0.42, 0.58);
  let ground = vec3<f32>(0.14, 0.13, 0.11);
  let hemi = mix(ground, sky, n.y * 0.5 + 0.5);

  var col = base * (hemi * 0.62 + vec3<f32>(1.0, 0.94, 0.82) * ndl * 0.95);

  // realce em encostas viradas pro sol (neve/rocha brilham)
  let spec = pow(max(dot(reflect(-l, n), normalize(cam.eye.xyz - i.wp)), 0.0), 24.0);
  col += spec * 0.05 * ndl;

  // névoa atmosférica
  let d = distance(i.wp, cam.eye.xyz);
  let fog = 1.0 - exp(-pow(d * cam.fog.x, 1.7));
  col = mix(col, cam.fog.yzw, clamp(fog, 0.0, 0.92));

  return vec4<f32>(col, 1.0);
}
