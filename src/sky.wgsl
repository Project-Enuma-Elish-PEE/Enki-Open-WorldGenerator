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
// panorama equiretangular do céu (2:1)
@group(0) @binding(1) var sky_tex: texture_2d<f32>;
@group(0) @binding(2) var sky_smp: sampler;

struct VOut {
  @builtin(position) clip: vec4<f32>,
  @location(0) ndc: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) i: u32) -> VOut {
  var p = array<vec2<f32>, 3>(
    vec2<f32>(-1.0, -1.0),
    vec2<f32>( 3.0, -1.0),
    vec2<f32>(-1.0,  3.0),
  );
  var o: VOut;
  let q = p[i];
  o.clip = vec4<f32>(q, 1.0, 1.0);
  o.ndc = q;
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

fn fbm(p0: vec2<f32>) -> f32 {
  var p = p0;
  var s = 0.0;
  var a = 0.5;
  for (var i = 0; i < 4; i++) {
    s += a * noise2(p);
    p = p * 2.1 + vec2<f32>(11.3, 7.7);
    a *= 0.5;
  }
  return s;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4<f32> {
  let tan_half = cam.time.z;
  let aspect = cam.time.y;
  let fwd = normalize(cam.fwd.xyz);
  let up = normalize(cam.up.xyz);
  let right = normalize(cross(fwd, up));
  let dir = normalize(fwd + right * (i.ndc.x * tan_half * aspect) + up * (i.ndc.y * tan_half));

  let y = clamp(dir.y, -1.0, 1.0);

  // céu de verdade quando o panorama está carregado (flag em time.w)
  if (cam.time.w > 0.5) {
    let u = atan2(dir.z, dir.x) / (2.0 * 3.14159265) + 0.5;
    let v = acos(clamp(dir.y, -1.0, 1.0)) / 3.14159265;
    var col = textureSample(sky_tex, sky_smp, vec2<f32>(u, v)).rgb;
    // névoa no horizonte, igual ao resto da cena
    let hz = 1.0 - smoothstep(-0.02, 0.22, y);
    col = mix(col, cam.fog.yzw, hz * 0.55);
    return vec4<f32>(col, 1.0);
  }

  // gradiente do céu
  let zenith = vec3<f32>(0.055, 0.115, 0.26);
  let horizon = vec3<f32>(0.55, 0.66, 0.78);
  var col = mix(horizon, zenith, pow(clamp(y, 0.0, 1.0), 0.55));

  // sol
  let l = normalize(cam.sun.xyz);
  let sd = max(dot(dir, l), 0.0);
  col += vec3<f32>(1.0, 0.75, 0.45) * pow(sd, 5.0) * 0.35;
  col += vec3<f32>(1.0, 0.93, 0.80) * smoothstep(0.9990, 0.9996, sd) * 3.0;

  // nuvens: projeta o raio num plano alto
  if (y > 0.01) {
    let t = 900.0 / y;
    let cp = dir.xz * t * 0.0016 + vec2<f32>(cam.time.x * 0.004, cam.time.x * 0.0015);
    let c = fbm(cp);
    let cover = smoothstep(0.52, 0.78, c);
    let fade = smoothstep(0.01, 0.20, y);
    let shade = 0.75 + 0.35 * fbm(cp * 3.1);
    col = mix(col, vec3<f32>(0.95, 0.96, 0.99) * shade, cover * fade * 0.85);
  }

  // névoa no horizonte
  let hz = 1.0 - smoothstep(-0.02, 0.22, y);
  col = mix(col, cam.fog.yzw, hz * 0.85);

  // abaixo do horizonte: continua o horizonte sem emenda
  if (y < 0.0) {
    col = mix(cam.fog.yzw * 0.62, horizon, smoothstep(-0.30, 0.0, y));
  }

  return vec4<f32>(col, 1.0);
}
