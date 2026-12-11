// Props instanciados: o modelo da espécie vem uma vez (vértice) e cada
// instância só manda posição, rotação/escala e cor.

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
  // por instância
  @location(2) ipos: vec3<f32>,
  @location(3) irot_scale: vec2<f32>,
  @location(4) icol: vec3<f32>,
};

struct VOut {
  @builtin(position) clip: vec4<f32>,
  @location(0) col: vec3<f32>,
  @location(1) nrm: vec3<f32>,
  @location(2) wp: vec3<f32>,
};

@vertex
fn vs(i: VIn) -> VOut {
  let a = i.irot_scale.x;
  let s = i.irot_scale.y;
  let ca = cos(a);
  let sa = sin(a);
  let p = vec3<f32>(i.pos.x * ca + i.pos.z * sa, i.pos.y, -i.pos.x * sa + i.pos.z * ca) * s + i.ipos;
  let n = vec3<f32>(i.nrm.x * ca + i.nrm.z * sa, i.nrm.y, -i.nrm.x * sa + i.nrm.z * ca);
  var o: VOut;
  o.clip = cam.view_proj * vec4<f32>(p, 1.0);
  o.col = i.icol;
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
