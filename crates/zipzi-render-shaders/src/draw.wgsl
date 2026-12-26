// Clamp inside the original texel centers before mapping into the atlas.
fn atlas_uv(uv: vec2<f32>, size: vec2<f32>, region: vec4<f32>) -> vec2<f32> {
    let half_texel = 0.5 / size;
    return region.xy + clamp(uv, half_texel, vec2<f32>(1.0) - half_texel) * region.zw;
}

fn mask_opacity(opacity: f32, coverage: f32, inverted: bool) -> f32 {
    return opacity * select(coverage, 1.0 - coverage, inverted);
}

// Preserve the order of the original D3D11 screen operations.
fn tint_premultiplied(texel: vec4<f32>, multiply: vec3<f32>, screen: vec3<f32>,
                     dark: vec3<f32>, group: bool) -> vec3<f32> {
    let rgb = texel.rgb * multiply + dark * (texel.a - texel.rgb);
    let base = select(rgb, texel.rgb, group);
    if FACTORED_SCREEN { return rgb + screen * (texel.a - base); }
    return rgb + screen * texel.a - base * screen;
}

fn legacy_source(texel: vec4<f32>, multiply: vec3<f32>, screen: vec3<f32>,
                 dark: vec3<f32>, factor: f32, group: bool, mode: u32) -> vec4<f32> {
    let rgb = tint_premultiplied(texel, multiply, screen, dark, group) * factor;
    let alpha = texel.a * factor;
    if mode == 1u { return vec4<f32>(rgb, 0.0); }
    if mode == 2u { return vec4<f32>(rgb + vec3<f32>(1.0 - alpha), 1.0); }
    return vec4<f32>(rgb, alpha);
}

// Groups apply opacity before unpremultiplication. Meshes tint straight RGB.
fn extended_source(texel: vec4<f32>, multiply: vec3<f32>, screen: vec3<f32>,
                   dark: vec3<f32>, factor: f32, group: bool) -> vec4<f32> {
    if group {
        let rgb = tint_premultiplied(texel, multiply, screen, vec3<f32>(0.0), true);
        return to_straight(vec4<f32>(rgb, texel.a) * factor);
    }
    let src = to_straight(texel);
    let rgb = src.rgb * multiply + dark * (vec3<f32>(1.0) - src.rgb);
    if FACTORED_SCREEN {
        return vec4<f32>(rgb + (screen - rgb * screen), src.a * factor);
    }
    return vec4<f32>(rgb + screen - rgb * screen, src.a * factor);
}

// A presentation filter runs once on a flattened premultiplied group.
// The outline measures coverage on either side of a one-pixel alpha edge.
fn filtered_group(texel: vec4<f32>, color: vec3<f32>, mode: u32,
                  neighbors: vec4<f32>, opacity: f32) -> vec4<f32> {
    var alpha = texel.a;
    var intensity = alpha;
    if mode == 1u {
        let luma = dot(texel.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        intensity = 0.35 * alpha + 0.65 * min(alpha, luma);
    } else if mode == 3u {
        let delta = abs(neighbors - vec4<f32>(alpha));
        alpha = max(max(delta.x, delta.y), max(delta.z, delta.w));
        intensity = alpha;
    }
    return vec4<f32>(color * intensity, alpha) * opacity;
}
