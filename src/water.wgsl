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
  @location(1) depth: f32,
};

struct VOut {
  @builtin(position) clip: vec4<f32>,
  @location(0) wp: vec3<f32>,
  @location(1) depth: f32,
};

@vertex
fn vs(i: VIn) -> VOut {
  var o: VOut;
  o.clip = cam.view_proj * vec4<f32>(i.pos, 1.0);
  o.wp = i.pos;
  o.depth = i.depth;
  return o;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4<f32> {
  let t = cam.time.x;
  let v = normalize(cam.eye.xyz - i.wp);
  let l = normalize(cam.sun.xyz);

  // ondulação analítica (normal perturbada), atenuada com a distância
  let dcam = distance(i.wp, cam.eye.xyz);
  let lod = exp(-dcam / 2200.0);
  let w1 = sin(i.wp.x * 0.055 + t * 0.9) * cos(i.wp.z * 0.043 + t * 0.7) * lod;
  let w2 = sin((i.wp.x + i.wp.z) * 0.021 + t * 0.5) * lod;
  let n = normalize(vec3<f32>(w1 * 0.045 + w2 * 0.02, 1.0, w2 * 0.045 - w1 * 0.02));

  let fres = pow(1.0 - max(dot(n, v), 0.0), 4.0);
  let depth = clamp(i.depth / 26.0, 0.0, 1.0);

  let shallow = vec3<f32>(0.09, 0.26, 0.28);
  let deep = vec3<f32>(0.017, 0.055, 0.105);
  var col = mix(shallow, deep, depth);

  // reflexo do céu
  let skyc = vec3<f32>(0.30, 0.45, 0.63);
  col = mix(col, skyc, fres * 0.85);

  // sol
  let spec = pow(max(dot(reflect(-l, n), v), 0.0), 180.0) * lod;
  col += vec3<f32>(1.0, 0.92, 0.78) * spec * 2.2;

  // névoa
  let d = distance(i.wp, cam.eye.xyz);
  let fog = 1.0 - exp(-pow(d * cam.fog.x, 1.7));
  col = mix(col, cam.fog.yzw, clamp(fog, 0.0, 0.94));

  // beira suave: água rasa some, esconde o serrilhado da grade
  let edge = smoothstep(0.0, 1.1, i.depth);
  let alpha = edge * clamp(0.60 + fres * 0.28 + depth * 0.22, 0.0, 0.95);
  return vec4<f32>(col, alpha);
}
