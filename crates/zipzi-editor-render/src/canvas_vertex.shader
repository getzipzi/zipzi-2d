// Shared physical pixel and coverage inputs for the native overlay shaders.
CanvasOut build_canvas_vertex(uint v, CanvasInstance i, bool canvas_bones,
    float2 viewport, float scale, float2 origin, float2 texture_origin) {
    uint kind = uint(i.parameters.x);
    float2 a = (i.geometry.xy+origin)*scale-texture_origin;
    float2 b = (i.geometry.zw+origin)*scale-texture_origin;
    float stroke = canvas_bones ? 0.50 * scale : 0.0;
    float2 local = float2(0,0), half_size = i.geometry.zw*scale;
    float2 position;
    if (kind == 0) {
        float2 d = b-a;
        float2 n = float2(-d.y,d.x)/max(length(d),1e-20)*(i.parameters.y*scale*0.5);
        const uint endpoint[6] = {0,0,1,1,0,1};
        const float side[6] = {1,-1,1,1,-1,-1};
        position = (endpoint[v] ? b : a)+side[v]*n;
    } else if (kind == 1 || (canvas_bones && (kind == 7 || kind == 9))) {
        const float2 corner[6] = {float2(-1,-1),float2(1,-1),float2(-1,1),float2(-1,1),float2(1,-1),float2(1,1)};
        local = corner[v] * (half_size + 1.0 + (kind == 1 ? 0.0 : stroke));
        position = a+local;
        if (canvas_bones && kind == 9) {
            float2 axis = i.parameters.yz;
            local = float2(dot(local, axis), dot(local, float2(-axis.y, axis.x)));
        }
    } else if (canvas_bones && (kind == 5 || kind == 6)) {
        // Shaft and capsule share a quad aligned to the segment in physical pixels.
        float2 delta = b-a;
        float len = length(delta);
        float2 axis = len > 0.0 ? delta/len : float2(1.0, 0.0);
        half_size = float2(len, i.parameters.y*scale);
        const float2 corner[6] = {float2(0,-1),float2(1,-1),float2(0,1),float2(0,1),float2(1,-1),float2(1,1)};
        float pad = 1.0 + stroke + (kind == 6 ? half_size.y : 0.0);
        local = float2(corner[v].x*(len+2.0*pad)-pad, corner[v].y*(half_size.y+stroke+1.0));
        position = a + axis*local.x + float2(-axis.y,axis.x)*local.y;
    } else {
        float2 c = (i.parameters.yz+origin)*scale-texture_origin;
        position = v == 0 ? a : v == 1 ? b : c;
    }
    float4 color=i.color;
    if (kind==3) color.a *= v==0 ? i.border.x : v==1 ? i.border.y : i.border.z;
    if (kind==4) {
        uint rgb=uint(i.border.w);
        float3 other=float3((rgb>>16)&255,(rgb>>8)&255,rgb&255)/255.0;
        float weight=v==0 ? i.border.x : v==1 ? i.border.y : i.border.z;
        color.rgb=CANVAS_MIX(other,color.rgb,saturate(weight));
    }
    if (kind == 10) {
        uint corner = min(v, 2u);
        uint rgb = uint(i.border[corner]);
        color = float4(float3((rgb >> 16) & 255, (rgb >> 8) & 255, rgb & 255) / 255.0, i.color[corner]);
    }
    CanvasOut o;
    o.position = float4(position / viewport * float2(2,-2) + float2(-1,1), 0, 1);
    o.color = float4(color.rgb * color.a, color.a);
    o.border=canvas_bones && kind == 5 ? i.border*scale : float4(i.border.rgb*i.border.a,i.border.a);
    o.local=local; o.half_size=half_size;
    o.radius=(canvas_bones && (kind == 5 || kind == 9) ? i.parameters.w : i.parameters.y)*scale;
    o.width=i.parameters.z*scale; o.stroke=stroke; o.kind=kind;
    return o;
}
