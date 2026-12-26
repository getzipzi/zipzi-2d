cbuffer DrawConstants : register(b0) {
    float4 clip_x;
    float4 clip_y;
    float4 multiply_color;
    float4 screen_color;
    float4 mask_x;
    float4 mask_y;
    float4 options; // opacity, masked, inverted, legacy blend mode
    float4 modes; // group composite, raw color mode, raw alpha mode
    float4 dark_color;
};

Texture2D source_texture : register(t0);
Texture2D mask_texture : register(t1);
Texture2D destination_texture : register(t2);
SamplerState source_sampler : register(s0);
SamplerState mask_sampler : register(s1);

struct RasterVertex {
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
    float2 mask_uv : TEXCOORD1;
};

RasterVertex vs_draw(float2 position : POSITION, float2 uv : TEXCOORD0) {
    RasterVertex vertex;
    vertex.position = float4(dot(clip_x.xy, position) + clip_x.w,
                             dot(clip_y.xy, position) + clip_y.w, 0.0, 1.0);
    vertex.uv = uv;
    vertex.mask_uv = float2(dot(mask_x.xy, position) + mask_x.z,
                            dot(mask_y.xy, position) + mask_y.z);
    return vertex;
}

float draw_opacity(RasterVertex vertex) {
    if (options.y == 0.0) return options.x;
    float alpha = 0.0;
    if (all(vertex.mask_uv >= 0.0) && all(vertex.mask_uv <= 1.0)) {
        alpha = mask_texture.SampleLevel(mask_sampler, vertex.mask_uv, 0).a;
    }
    return mask_opacity(options.x, alpha, options.z != 0.0);
}

float4 ps_draw(RasterVertex vertex) : SV_Target {
    float4 sampled = source_texture.Sample(source_sampler, vertex.uv);
    if (modes.w != 0.0) {
        float4 neighbors = 0.0;
        if (modes.w == 3.0) {
            neighbors = float4(source_texture.SampleLevel(source_sampler, vertex.uv, 0, int2(-1,0)).a,
                               source_texture.SampleLevel(source_sampler, vertex.uv, 0, int2(1,0)).a,
                               source_texture.SampleLevel(source_sampler, vertex.uv, 0, int2(0,-1)).a,
                               source_texture.SampleLevel(source_sampler, vertex.uv, 0, int2(0,1)).a);
        }
        return filtered_group(sampled, multiply_color.rgb, (uint)modes.w, neighbors, draw_opacity(vertex));
    }
    return legacy_source(sampled, multiply_color.rgb,
                         screen_color.rgb, dark_color.rgb, draw_opacity(vertex), modes.x != 0.0, (uint)options.w);
}

float4 ps_mask(RasterVertex vertex) : SV_Target {
    return float4(0.0, 0.0, 0.0, source_texture.Sample(source_sampler, vertex.uv).a);
}

float4 ps_extended_draw(RasterVertex vertex) : SV_Target {
    float4 source = extended_source(source_texture.Sample(source_sampler, vertex.uv), multiply_color.rgb,
                                    screen_color.rgb, dark_color.rgb, draw_opacity(vertex), modes.x != 0.0);
    float4 destination = to_straight(destination_texture.Load(int3(int2(vertex.position.xy), 0)));
    return composite_blend(source, destination, (uint)modes.y, (uint)modes.z);
}
