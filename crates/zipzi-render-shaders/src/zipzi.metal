#include <metal_stdlib>
using namespace metal;

struct Vertex {
    float2 position;
    float2 uv;
    float2 mask_point;
};

struct Uniform {
    float4 target_size;
    float4 multiply_color;
    float4 screen_color;
    float4 dark_color;
    float4 mask_bounds;
    float4 opacity;
    uint4 flags;
    uint4 modes;
    float4 view_a;
    float4 view_b;
    float4 view_origin;
    float4 mask_a;
    float4 mask_b;
    float4 mask_origin;
    float4 mask_region;
};

struct Varying {
    float4 position [[position]];
    float2 uv;
    float2 mask_point;
};

vertex Varying vs_main(uint id [[vertex_id]],
                       const device Vertex* vertices [[buffer(0)]],
                       constant Uniform& u [[buffer(1)]]) {
    Vertex v = vertices[id];
    float2 pixel = v.position.x * u.view_a.xy
                 + v.position.y * u.view_b.xy + u.view_origin.xy;
    Varying out;
    out.position = float4(pixel.x / u.target_size.x * 2.0 - 1.0,
                          1.0 - pixel.y / u.target_size.y * 2.0, 0.0, 1.0);
    out.uv = v.uv;
    out.mask_point = v.mask_point.x * u.mask_a.xy
                   + v.mask_point.y * u.mask_b.xy + u.mask_origin.xy;
    return out;
}

float draw_opacity(Varying in, constant Uniform& u,
                 texture2d<float> mask, sampler mask_sampler) {
    if (u.flags.x == 0) return u.opacity.x;
    float2 uv = (in.mask_point - u.mask_bounds.xy) / u.mask_bounds.zw;
    if (any(uv < 0.0) || any(uv > 1.0)) return mask_opacity(u.opacity.x, 0.0, u.flags.y != 0);
    float2 size = float2(mask.get_width(), mask.get_height()) * u.mask_region.zw;
    float alpha = mask.sample(mask_sampler, atlas_uv(uv, size, u.mask_region)).a;
    return mask_opacity(u.opacity.x, alpha, u.flags.y != 0);
}

fragment float4 fs_draw(Varying in [[stage_in]],
                        constant Uniform& u [[buffer(1)]],
                        texture2d<float> source [[texture(0)]],
                        texture2d<float> mask [[texture(1)]],
                        sampler source_sampler [[sampler(0)]],
                        sampler mask_sampler [[sampler(1)]]) {
    float4 sampled = source.sample(source_sampler, in.uv);
    float factor = draw_opacity(in, u, mask, mask_sampler);
    return legacy_source(sampled, u.multiply_color.rgb,
                         u.screen_color.rgb, u.dark_color.rgb, factor, false, u.flags.z);
}

fragment float4 fs_composite(Varying in [[stage_in]],
                             constant Uniform& u [[buffer(1)]],
                             texture2d<float> source [[texture(0)]],
                             texture2d<float> mask [[texture(1)]],
                             sampler source_sampler [[sampler(0)]],
                             sampler mask_sampler [[sampler(1)]]) {
    float4 sampled = source.sample(source_sampler, in.uv);
    float factor = draw_opacity(in, u, mask, mask_sampler);
    if (u.flags.w != 0) {
        float4 neighbors = 0.0;
        if (u.flags.w == 3) {
            neighbors = float4(source.sample(source_sampler, in.uv, int2(-1,0)).a,
                                source.sample(source_sampler, in.uv, int2(1,0)).a,
                                source.sample(source_sampler, in.uv, int2(0,-1)).a,
                                source.sample(source_sampler, in.uv, int2(0,1)).a);
        }
        return filtered_group(sampled, u.multiply_color.rgb, u.flags.w, neighbors, factor);
    }
    return legacy_source(sampled, u.multiply_color.rgb,
                         u.screen_color.rgb, float3(0.0), factor, true, 0u);
}

fragment float4 fs_mask(Varying in [[stage_in]],
                        texture2d<float> source [[texture(0)]],
                        sampler source_sampler [[sampler(0)]]) {
    return float4(0.0, 0.0, 0.0, source.sample(source_sampler, in.uv).a);
}

fragment float4 fs_present(Varying in [[stage_in]],
                           texture2d<float> source [[texture(0)]],
                           sampler source_sampler [[sampler(0)]]) {
    return source.sample(source_sampler, in.uv);
}

fragment float4 fs_extended_draw(Varying in [[stage_in]],
                                 constant Uniform& u [[buffer(1)]],
                                 texture2d<float> source_tex [[texture(0)]],
                                 texture2d<float> mask [[texture(1)]],
                                 texture2d<float> destination_tex [[texture(2)]],
                                 sampler source_sampler [[sampler(0)]],
                                 sampler mask_sampler [[sampler(1)]],
                                 sampler destination_sampler [[sampler(2)]]) {
    float4 sampled = source_tex.sample(source_sampler, in.uv);
    float factor = draw_opacity(in, u, mask, mask_sampler);
    float4 source = extended_source(sampled, u.multiply_color.rgb,
                                    u.screen_color.rgb, u.dark_color.rgb, factor, false);
    float2 destination_uv = in.position.xy / u.target_size.xy;
    float4 destination = to_straight(destination_tex.sample(destination_sampler, destination_uv));
    return composite_blend(source, destination, u.modes.x, u.modes.y);
}

fragment float4 fs_extended_composite(Varying in [[stage_in]],
                                      constant Uniform& u [[buffer(1)]],
                                      texture2d<float> source_tex [[texture(0)]],
                                      texture2d<float> mask [[texture(1)]],
                                      texture2d<float> destination_tex [[texture(2)]],
                                      sampler source_sampler [[sampler(0)]],
                                      sampler mask_sampler [[sampler(1)]],
                                      sampler destination_sampler [[sampler(2)]]) {
    float4 sampled = source_tex.sample(source_sampler, in.uv);
    float factor = draw_opacity(in, u, mask, mask_sampler);
    float4 source = extended_source(sampled, u.multiply_color.rgb,
                                    u.screen_color.rgb, float3(0.0), factor, true);
    float2 destination_uv = in.position.xy / u.target_size.xy;
    float4 destination = to_straight(destination_tex.sample(destination_sampler, destination_uv));
    return composite_blend(source, destination, u.modes.x, u.modes.y);
}
