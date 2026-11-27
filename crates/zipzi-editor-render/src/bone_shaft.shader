// Physical-pixel coverage shared by the Metal and HLSL fragment shaders.
// Subtract the second edge's coverage to retain subpixel tips.
float2 bone_band(float y, float half_width, float normal, float expansion) {
    float2 width = max(float2(half_width, half_width + expansion), float2(0.0, 0.0));
    float2 top = (width - y) * normal;
    float2 bottom = (-width - y) * normal;
    return clamp(0.5 + top, 0.0, 1.0) - clamp(0.5 + bottom, 0.0, 1.0);
}

float4 bone_outline(float fill_alpha, float coverage) {
    return float4(0.0, 0.0, 0.0, 0.60 * fill_alpha * max(0.0, coverage));
}

float2 bone_shaft_coverage(float2 local, float2 size, float shoulder, float opening, float4 ends, float stroke) {
    float x = local.x, y = abs(local.y), len = size.x, w = size.y;
    float tip_trim = ends.x, seat = ends.y, nose = ends.z;
    float heel = seat > 0.0 ? shoulder * 0.42 : 0.0;
    float h, slope;
    if (x < shoulder) {
        slope = w / max(shoulder - heel, 1e-8);
        h = max(0.0, x - heel) * slope;
    } else {
        float run = max(len - shoulder, 1e-8);
        float t = clamp((x - shoulder) / run, 0.0, 1.0);
        // Keep the middle readable while tapering continuously to the nose.
        const float curvature = 0.16;
        h = nose + (w - nose) * (1.0 - t) * (1.0 - curvature * t);
        slope = (w - nose) * (2.0 * curvature * t - 1.0 - curvature) / run;
    }
    float normal = rsqrt(1.0 + slope * slope);
    // Ease the rim in at the collar and carry its full width to the tip.
    float collar = clamp((x - heel) / max(shoulder - heel, 1e-8), 0.0, 1.0);
    float rim = stroke * collar / normal;
    float2 coverage = bone_band(y, h, normal, rim);
    if (opening > 0.0) {
        // The aperture flares behind the collar, then closes halfway down the shaft.
        float start = 0.94 * shoulder;
        float stop = shoulder + 0.50 * (len - shoulder);
        float peak = min(shoulder + 0.19 * w, (shoulder + stop) * 0.5);
        float rise = x < peak ? x - start : stop - x;
        float run = x < peak ? peak - start : stop - peak;
        float edge = opening / max(run, 1e-8);
        float gap = max(0.0, rise) * edge;
        float normal = rsqrt(1.0 + edge * edge);
        // Leave the narrow end of the opening clear.
        coverage = max(float2(0.0, 0.0), coverage - bone_band(y, gap, normal, -min(stroke / normal, gap * 0.45)));
    }
    // Fit the collar to the circular pivot, even at the two side corners.
    if (seat > 0.0)
        coverage *= clamp(0.5 + length(local) - seat, 0.0, 1.0);
    // Close the outline around a free tip. A neighboring joint already caps a trimmed shaft.
    float cap = tip_trim > 0.0 ? 0.0 : stroke;
    float2 end = 0.5 + len - tip_trim - x + float2(0.0, cap);
    return coverage * clamp(0.5 + x, 0.0, 1.0) * clamp(end, 0.0, 1.0);
}
