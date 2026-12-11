// Tufos instanciados: uma única malha de tufo desenhada muitas vezes.
// instance_index -> (árvore, tufo): a matriz local do tufo vem do storage e a
// transformação da árvore (posição/rotação/escala no chão) completa a instância.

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

struct Tree {
  pos_rot: vec4<f32>,   // xyz = posição, w = rotação em Y
  scale_col: vec4<f32>, // x = escala, yzw = cor
};
@group(1) @binding(0) var<storage, read> trees: array<Tree>;

struct Tuft {
  m: mat4x4<f32>,
};
@group(1) @binding(1) var<storage, read> tufts: array<Tuft>;

struct VIn {
  @location(0) pos: vec3<f32>,
  @location(1) nrm: vec3<f32>,
};

struct VOut {
  @builtin(position) clip: vec4<f32>,
  @location(0) col: vec3<f32>,
  @location(1) nrm: vec3<f32>,
  @location(2) wp: vec3<f32>,
};

@vertex
fn vs(i: VIn, @builtin(instance_index) ii: u32) -> VOut {
  let nt = arrayLength(&tufts);
  let tr = trees[ii / nt];
  let m = tufts[ii % nt].m;
  // tufo local (matriz) e depois a árvore: rotação em Y, escala e posição
  let lp = (m * vec4<f32>(i.pos, 1.0)).xyz;
  let ln = (m * vec4<f32>(i.nrm, 0.0)).xyz;
  let ang = tr.pos_rot.w;
  let ca = cos(ang);
  let sa = sin(ang);
  let p = vec3<f32>(lp.x * ca + lp.z * sa, lp.y, -lp.x * sa + lp.z * ca) * tr.scale_col.x + tr.pos_rot.xyz;
  let n = vec3<f32>(ln.x * ca + ln.z * sa, ln.y, -ln.x * sa + ln.z * ca);
  var o: VOut;
  o.clip = cam.view_proj * vec4<f32>(p, 1.0);
  o.col = tr.scale_col.yzw;
  o.nrm = n;
  o.wp = p;
  return o;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4<f32> {
  let n = normalize(i.nrm);
  let l = normalize(cam.sun.xyz);
  let ndl = max(dot(n, l), 0.0);
  // luz hemisférica igual à do terreno
  let sky = vec3<f32>(0.30, 0.42, 0.58);
  let ground = vec3<f32>(0.14, 0.13, 0.11);
  let hemi = mix(ground, sky, n.y * 0.5 + 0.5);
  var col = i.col * (hemi * 0.62 + vec3<f32>(1.0, 0.94, 0.82) * ndl * 0.95);

  // névoa atmosférica
  let d = distance(i.wp, cam.eye.xyz);
  let fog = 1.0 - exp(-pow(d * cam.fog.x, 1.7));
  col = mix(col, cam.fog.yzw, clamp(fog, 0.0, 0.92));
  return vec4<f32>(col, 1.0);
}
