@group(0) @binding(3) var<storage, read_write> positions: array<vec2f>;
@compute @workgroup_size(64)
fn skin(@builtin(global_invocation_id) id: vec3u) {
    let stride = arrayLength(&vertices);
    if id.x >= stride { return; }
    positions[id.y * stride + id.x] = skinned_position(id.y, id.x);
}
