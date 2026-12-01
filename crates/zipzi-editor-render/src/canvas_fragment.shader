// Premultiplied canvas coverage for both native backends. Each pipeline specializes canvas_bones.
float4 canvas_fragment_impl(CanvasOut i, bool canvas_bones) {
    if (canvas_bones && i.kind == 5) {
        float2 coverage = bone_shaft_coverage(i.local, i.half_size, i.radius, i.width, i.border, i.stroke);
        return i.color * coverage.x + bone_outline(i.color.a, coverage.y - coverage.x);
    }
    if (canvas_bones && i.kind == 9) {
        float edge = 0.5 + i.half_size.x - length(i.local);
        float outline = clamp(edge + i.stroke, 0.0, 1.0) - clamp(edge, 0.0, 1.0);
        return bone_circle_color(i.local, i.half_size.x, i.radius, i.color, i.border)
            + bone_outline(i.color.a, outline);
    }
    if (canvas_bones && i.kind == 6) {
        float2 nearest = float2(clamp(i.local.x, 0.0, i.half_size.x), 0.0);
        float edge = 0.5 + i.half_size.y - length(i.local-nearest);
        float coverage = clamp(edge, 0.0, 1.0);
        float outline = clamp(edge + i.stroke, 0.0, 1.0) - coverage;
        return i.color * coverage + bone_outline(i.color.a, outline);
    }
    if (i.kind != 1 && (!canvas_bones || i.kind != 7)) return i.color;
    float radius = min(i.radius,min(i.half_size.x,i.half_size.y));
    float2 q = abs(i.local) - (i.half_size-radius);
    float d = length(max(q,float2(0.0, 0.0))) + min(max(q.x,q.y),0.0)-radius;
    float coverage = clamp(0.5-d,0.0,1.0);
    float inner = clamp(0.5-d-i.width,0.0,1.0);
    // Bone joints partition coverage between the center and the colored ring.
    if (canvas_bones && i.kind == 7) {
        float outline = clamp(0.5 - d + i.stroke, 0.0, 1.0) - coverage;
        return i.color*inner + i.border*(coverage-inner) + bone_outline(i.border.a, outline);
    }
    // GPUI composites a translucent border over the marker's background fill.
    float4 blended_border = i.border + i.color*(1.0-i.border.a);
    return i.color*inner + blended_border*(coverage-inner);
}
