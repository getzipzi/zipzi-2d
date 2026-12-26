struct Uniform {
    view_a: vec4<f32>,
    view_b: vec4<f32>,
    mask_a: vec4<f32>,
    mask_b: vec4<f32>,
    mask_region: vec4<f32>,
    base_color: vec4<f32>,
    multiply_color: vec4<f32>,
    screen_color: vec4<f32>,
    dark_color: vec4<f32>,
    opacity: vec4<f32>,
    flags: vec4<u32>,
    blend_mode: vec4<u32>,
    alpha_mode: vec4<u32>,
};

@group(0) @binding(0) var<uniform> u: Uniform;
@group(0) @binding(1) var source_tex: texture_2d<f32>;
@group(0) @binding(2) var source_sampler: sampler;
@group(0) @binding(3) var mask_tex: texture_2d<f32>;
@group(0) @binding(4) var mask_sampler: sampler;
@group(0) @binding(5) var destination_tex: texture_2d<f32>;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) mask_uv: vec2<f32>,
};

@vertex
fn vs_draw(
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
) -> VertexOut {
    var out: VertexOut;
    let clip = vec2<f32>(
        dot(u.view_a.xy, pos) + u.view_a.w,
        dot(u.view_b.xy, pos) + u.view_b.w,
    );
    out.position = vec4<f32>(clip, 0.0, 1.0);
    out.uv = uv;
    out.mask_uv = vec2<f32>(
        dot(u.mask_a.xy, pos) + u.mask_a.w,
        dot(u.mask_b.xy, pos) + u.mask_b.w,
    );
    return out;
}

fn draw_opacity(in: VertexOut) -> f32 {
    if u.flags.x == 0u { return u.opacity.x; }
    var coverage = 0.0;
    if all(in.mask_uv >= vec2<f32>(0.0)) && all(in.mask_uv <= vec2<f32>(1.0)) {
        let size = vec2<f32>(textureDimensions(mask_tex)) * u.mask_region.zw;
        let uv = atlas_uv(in.mask_uv, max(size, vec2<f32>(1.0)), u.mask_region);
        coverage = textureSampleLevel(mask_tex, mask_sampler, uv, 0.0).a;
    }
    return mask_opacity(u.opacity.x, coverage, u.flags.z != 0u);
}

@fragment
fn fs_draw(in: VertexOut) -> @location(0) vec4<f32> {
    let sampled = textureSample(source_tex, source_sampler, in.uv);
    if u.flags.w != 0u {
        var neighbors = vec4<f32>(0.0);
        if u.flags.w == 3u {
            neighbors = vec4<f32>(
                textureSampleLevel(source_tex, source_sampler, in.uv, 0.0, vec2<i32>(-1, 0)).a,
                textureSampleLevel(source_tex, source_sampler, in.uv, 0.0, vec2<i32>(1, 0)).a,
                textureSampleLevel(source_tex, source_sampler, in.uv, 0.0, vec2<i32>(0, -1)).a,
                textureSampleLevel(source_tex, source_sampler, in.uv, 0.0, vec2<i32>(0, 1)).a);
        }
        return filtered_group(sampled, u.multiply_color.rgb, u.flags.w, neighbors, draw_opacity(in));
    }
    return legacy_source(sampled, u.multiply_color.rgb,
                         u.screen_color.rgb, u.dark_color.rgb, draw_opacity(in), u.flags.y != 0u, u.blend_mode.x);
}

@fragment
fn fs_extended_draw(in: VertexOut) -> @location(0) vec4<f32> {
    let source = extended_source(textureSample(source_tex, source_sampler, in.uv), u.multiply_color.rgb,
                                 u.screen_color.rgb, u.dark_color.rgb, draw_opacity(in), u.flags.y != 0u);
    let dims = textureDimensions(destination_tex);
    let pixel = min(vec2<u32>(in.position.xy), dims - vec2<u32>(1u, 1u));
    let destination = to_straight(textureLoad(destination_tex, pixel, 0));
    return composite_blend(source, destination, u.blend_mode.x, u.alpha_mode.x);
}

@fragment
fn fs_mask(in: VertexOut) -> @location(0) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, textureSample(source_tex, source_sampler, in.uv).a);
}

@fragment
fn fs_present(in: VertexOut) -> @location(0) vec4<f32> {
    return textureSample(source_tex, source_sampler, in.uv);
}
