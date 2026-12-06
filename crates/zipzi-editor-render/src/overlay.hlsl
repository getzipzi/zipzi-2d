cbuffer Uniforms : register(b0) {
    float2 viewport; float scale; float padding;
    float2 origin; float2 texture_origin;
};
#define CANVAS_MIX lerp
struct CanvasInstance { float4 geometry; float4 parameters; float4 color; float4 border; };
StructuredBuffer<CanvasInstance> canvas_instances : register(t0);
struct CanvasOut {
    float4 position : SV_Position;
    float4 color : COLOR0; nointerpolation float4 border : COLOR1;
    float2 local : TEXCOORD0; nointerpolation float2 half_size : TEXCOORD1;
    nointerpolation float radius : TEXCOORD2; nointerpolation float width : TEXCOORD3;
    nointerpolation uint kind : TEXCOORD4;
    nointerpolation float stroke : TEXCOORD5;
};
CanvasOut build_canvas_vertex(uint v, CanvasInstance i, bool canvas_bones,
    float2 target_extent, float dpi, float2 view_origin, float2 pixel_origin);
float4 canvas_fragment_impl(CanvasOut i, bool canvas_bones);

CanvasOut canvas_vertex(uint v : SV_VertexID, uint id : SV_InstanceID) {
    return build_canvas_vertex(v, canvas_instances[id], true, viewport, scale, origin, texture_origin);
}
float4 canvas_fragment(CanvasOut i) : SV_Target { return canvas_fragment_impl(i, true); }

CanvasOut mesh_canvas_vertex(uint v : SV_VertexID, uint id : SV_InstanceID) {
    return build_canvas_vertex(v, canvas_instances[id], false, viewport, scale, origin, texture_origin);
}
float4 mesh_canvas_fragment(CanvasOut i) : SV_Target { return canvas_fragment_impl(i, false); }
