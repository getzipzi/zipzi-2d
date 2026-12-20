// The grid is a comparison fixture. Keep actors in disjoint tiles so
// back-to-front layers can be instanced without inter-actor sorting.
struct Out {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    @location(1) light: vec4f,
    @location(2) screen: vec3f,
    @location(3) dark: vec3f,
    @location(4) tile: vec2f,
}
@group(1) @binding(0) var img: texture_2d<f32>;
@group(1) @binding(1) var smp: sampler;
override columns: u32;
override rows: u32;
override cx: f32;
override cy: f32;
override sx: f32;
override sy: f32;

@vertex fn vs(
    @builtin(instance_index) actor: u32,
    @location(0) uv: vec2f, @location(1) index: u32,
    @location(2) light: vec4f, @location(3) screen: vec3f, @location(4) dark: vec3f
) -> Out {
    let p = skinned_position(actor, index);
    let tile = (p - vec2f(cx, cy)) * vec2f(sx, sy);
    let cell = vec2f(f32(actor % columns), f32(actor / columns));
    let clip = (cell + 0.5 + tile * vec2f(0.5, -0.5)) / vec2f(f32(columns), f32(rows));
    var out: Out;
    out.pos = vec4f(clip * vec2f(2., -2.) + vec2f(-1., 1.), 0., 1.);
    out.uv = vec2f(uv.x, 1. - uv.y);
    out.light = light;
    out.screen = screen;
    out.dark = dark;
    out.tile = tile;
    return out;
}

override multiply: bool = false;

@fragment fn fs(v: Out) -> @location(0) vec4f {
    let texel = textureSample(img, smp, v.uv);
    if any(abs(v.tile) > vec2f(1.)) { discard; }
    let lit = texel.rgb * v.light.rgb + v.dark * (texel.a - texel.rgb);
    let rgb = (lit + v.screen * (texel.a - lit)) * v.light.a;
    let a = texel.a * v.light.a;
    if multiply { return vec4f(rgb + (1. - a), 1.); }
    return vec4f(rgb, a);
}
