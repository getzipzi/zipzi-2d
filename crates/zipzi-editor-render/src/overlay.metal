#include <metal_stdlib>
using namespace metal;
struct Uniforms {
    float2 viewport; float scale; float padding;
    float2 origin; float2 texture_origin;
};
#define CANVAS_MIX mix
struct CanvasInstance { float4 geometry; float4 parameters; float4 color; float4 border; };
constant bool canvas_bones [[function_constant(0)]];
struct CanvasOut {
    float4 position [[position]];
    float4 color; float4 border [[flat]];
    float2 local; float2 half_size [[flat]];
    float radius [[flat]]; float width [[flat]]; float stroke [[flat]]; uint kind [[flat]];
};
CanvasOut build_canvas_vertex(uint v, CanvasInstance i, bool canvas_bones,
    float2 viewport, float scale, float2 origin, float2 texture_origin);
vertex CanvasOut canvas_vertex(uint v [[vertex_id]], uint id [[instance_id]],
    const device CanvasInstance *instances [[buffer(0)]], constant Uniforms &u [[buffer(1)]]) {
    return build_canvas_vertex(v, instances[id], canvas_bones, u.viewport, u.scale, u.origin, u.texture_origin);
}
float4 canvas_fragment_impl(CanvasOut i, bool canvas_bones);
fragment float4 canvas_fragment(CanvasOut i [[stage_in]]) {
    return canvas_fragment_impl(i, canvas_bones);
}
