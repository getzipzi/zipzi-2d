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

float mask_alpha(RasterVertex vertex) {
    float coverage = 1.0;
    if (options.y != 0.0) {
        float alpha = 0.0;
        if (all(vertex.mask_uv >= 0.0) && all(vertex.mask_uv <= 1.0)) {
            alpha = mask_texture.SampleLevel(mask_sampler, vertex.mask_uv, 0).a;
        }
        coverage = options.z == 0.0 ? alpha : 1.0 - alpha;
    }
    return coverage;
}

float4 ps_draw(RasterVertex vertex) : SV_Target {
    float4 source = source_texture.Sample(source_sampler, vertex.uv);
    float3 multiplied = source.rgb * multiply_color.rgb + dark_color.rgb * (source.a - source.rgb);
    float3 base = modes.x != 0.0 ? source.rgb : multiplied;
    float3 rgb = multiplied + screen_color.rgb * (source.a - base);
    float factor = options.x * mask_alpha(vertex);
    float alpha = source.a * factor;
    if (options.w == 1.0) {
        return float4(rgb * factor, 0.0);
    }
    if (options.w == 2.0) {
        return float4(rgb * factor + (1.0 - alpha), 1.0);
    }
    return float4(rgb * factor, alpha);
}

float4 ps_mask(RasterVertex vertex) : SV_Target {
    return float4(0.0, 0.0, 0.0, source_texture.Sample(source_sampler, vertex.uv).a);
}

float4 ps_extended_draw(RasterVertex vertex) : SV_Target {
    float4 sampled = source_texture.Sample(source_sampler, vertex.uv);
    float factor = options.x * mask_alpha(vertex);
    float4 source;
    if (modes.x != 0.0) {
        float3 rgb = sampled.rgb * multiply_color.rgb + screen_color.rgb * (sampled.a - sampled.rgb);
        source = to_straight(float4(rgb, sampled.a) * factor);
    } else {
        source = to_straight(sampled);
        source.rgb = source.rgb * multiply_color.rgb + dark_color.rgb * (1.0 - source.rgb);
        source.rgb += screen_color.rgb - source.rgb * screen_color.rgb;
        source.a *= factor;
    }
    float4 destination = to_straight(destination_texture.Load(int3(int2(vertex.position.xy), 0)));
    return composite_blend(source, destination, (uint)modes.y, (uint)modes.z);
}
