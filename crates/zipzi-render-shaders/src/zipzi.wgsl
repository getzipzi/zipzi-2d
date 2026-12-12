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
    out.uv = vec2<f32>(uv.x, 1.0 - uv.y);
    out.mask_uv = vec2<f32>(
        dot(u.mask_a.xy, pos) + u.mask_a.w,
        dot(u.mask_b.xy, pos) + u.mask_b.w,
    );
    return out;
}

fn mask_alpha(in: VertexOut) -> f32 {
    if u.flags.x == 0u {
        return 1.0;
    }
    if any(in.mask_uv < vec2<f32>(0.0)) || any(in.mask_uv > vec2<f32>(1.0)) {
        return select(0.0, 1.0, u.flags.z != 0u);
    }
    let texture_size = vec2<f32>(textureDimensions(mask_tex));
    let half_texel = 0.5 / max(texture_size * u.mask_region.zw, vec2<f32>(1.0));
    let uv = clamp(in.mask_uv, half_texel, vec2<f32>(1.0) - half_texel);
    let alpha = textureSampleLevel(mask_tex, mask_sampler, u.mask_region.xy + uv * u.mask_region.zw, 0.0).a;
    return select(alpha, 1.0 - alpha, u.flags.z != 0u);
}

@fragment
fn fs_draw(in: VertexOut) -> @location(0) vec4<f32> {
    let sampled = textureSample(source_tex, source_sampler, in.uv);
    let multiplied = sampled.rgb * u.multiply_color.rgb + u.dark_color.rgb * (sampled.a - sampled.rgb);
    let base = select(multiplied, sampled.rgb, u.flags.y != 0u);
    let rgb = multiplied + u.screen_color.rgb * sampled.a - base * u.screen_color.rgb;
    let factor = u.opacity.x * mask_alpha(in);
    let alpha = sampled.a * factor;
    if u.blend_mode.x == 1u {
        return vec4<f32>(rgb * factor, 0.0);
    }
    if u.blend_mode.x == 2u {
        return vec4<f32>(rgb * factor + vec3<f32>(1.0 - alpha), 1.0);
    }
    return vec4<f32>(rgb * factor, alpha);
}

@fragment
fn fs_extended_draw(in: VertexOut) -> @location(0) vec4<f32> {
    let raw_sample = textureSample(source_tex, source_sampler, in.uv);
    var source: vec4<f32>;
    if u.flags.y != 0u {
        var composited = vec4<f32>(
            raw_sample.rgb * u.multiply_color.rgb
                + u.screen_color.rgb * raw_sample.a
                - raw_sample.rgb * u.screen_color.rgb,
            raw_sample.a,
        );
        composited *= u.opacity.x * mask_alpha(in);
        source = to_straight(composited);
    } else {
        source = to_straight(raw_sample);
        source = vec4<f32>(
            source.rgb * u.multiply_color.rgb + u.dark_color.rgb * (vec3<f32>(1.0) - source.rgb),
            source.a,
        );
        source = vec4<f32>(
            source.rgb + u.screen_color.rgb - source.rgb * u.screen_color.rgb,
            source.a,
        );
        source.a *= u.opacity.x * mask_alpha(in);
    }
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
