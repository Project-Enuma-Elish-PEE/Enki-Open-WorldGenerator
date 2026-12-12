// Desenho das malhas do egui: posição em pontos, uv normalizada e cor sRGBA
// premultiplicada empacotada num u32 (poucos bytes por vértice).
//
// A superfície é sRGB, então o fragmento devolve cor linear (o hardware faz
// a conversão para sRGB na escrita).

struct Locals {
  /// tela em pontos (pixels físicos / pixels_por_ponto)
  screen_size: vec2<f32>,
  _pad: vec2<f32>,
};
@group(0) @binding(0) var<uniform> locals: Locals;

@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct VOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) uv: vec2<f32>,
  @location(1) col: vec4<f32>,
};

fn unpack(color: u32) -> vec4<f32> {
  return vec4<f32>(
    f32(color & 255u),
    f32((color >> 8u) & 255u),
    f32((color >> 16u) & 255u),
    f32((color >> 24u) & 255u),
  ) / 255.0;
}

// 0-1 sRGB -> 0-1 linear
fn linear_from_gamma(srgb: vec3<f32>) -> vec3<f32> {
  let cutoff = srgb < vec3<f32>(0.04045);
  let lower = srgb / vec3<f32>(12.92);
  let higher = pow((srgb + vec3<f32>(0.055)) / vec3<f32>(1.055), vec3<f32>(2.4));
  return select(higher, lower, cutoff);
}

@vertex
fn vs(
  @location(0) pos: vec2<f32>,
  @location(1) uv: vec2<f32>,
  @location(2) color: u32,
) -> VOut {
  var o: VOut;
  o.pos = vec4<f32>(
    2.0 * pos.x / locals.screen_size.x - 1.0,
    1.0 - 2.0 * pos.y / locals.screen_size.y,
    0.0,
    1.0,
  );
  o.uv = uv;
  o.col = unpack(color);
  return o;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4<f32> {
  // textura e cor vêm em sRGB premultiplicado; só o rgb precisa virar linear
  let c = i.col * textureSample(tex, samp, i.uv);
  return vec4<f32>(linear_from_gamma(c.rgb), c.a);
}
