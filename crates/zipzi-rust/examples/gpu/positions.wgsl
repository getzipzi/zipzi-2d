@group(0) @binding(0) var<storage, read> xy: array<vec2f>;
override stride: u32;

fn skinned_position(actor: u32, index: u32) -> vec2f {
    return xy[actor * stride + index];
}
