// Analytic coverage in physical pixels, with the notch aligned to local X.
float4 bone_circle_color(float2 local, float outer_radius, float face_radius, float4 rim, float4 face) {
    float radial = length(local);
    float outer = clamp(0.5 + outer_radius - radial, 0.0, 1.0);
    float inner = clamp(0.5 + face_radius - radial, 0.0, 1.0);
    // The notch widens from 0.6 to 1 artwork unit at the inner circle.
    float art_scale = outer_radius / 7.0;
    float from_tip = local.x - 0.8 * art_scale;
    const float slope = 0.4 / (5.6116 - 0.8);
    float side = (0.6 * art_scale + from_tip * slope - abs(local.y)) * rsqrt(1.0 + slope * slope);
    float notch = inner * clamp(0.5 + min(from_tip, side), 0.0, 1.0);
    return rim * (outer - inner) + face * inner + (rim - face * rim.a) * notch;
}
