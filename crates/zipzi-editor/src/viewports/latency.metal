#include <metal_stdlib>
using namespace metal;

struct Vertex {
    float4 position [[position]];
    float2 uv;
};

vertex Vertex fullscreen(uint i [[vertex_id]]) {
    float2 uv = float2((i << 1) & 2, i & 2);
    return {float4(uv.x * 2 - 1, 1 - uv.y * 2, 0, 1), uv};
}

// Both Zipzi textures already carry premultiplied color.
fragment float4 viewport(Vertex in [[stage_in]], texture2d<float> model [[texture(0)]],
                         texture2d<float> handles [[texture(1)]],
                         constant float4& background [[buffer(0)]]) {
    constexpr sampler s(coord::normalized, address::clamp_to_edge, filter::linear);
    float4 color = model.sample(s, in.uv);
    color.rgb += (1 - color.a) * background.rgb;
    if (background.a > 0) {
        float4 overlay = handles.sample(s, in.uv);
        color.rgb = overlay.rgb + (1 - overlay.a) * color.rgb;
    }
    return float4(color.rgb, 1);
}
