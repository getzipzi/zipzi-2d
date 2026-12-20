// The pose palette is two axis columns followed by the origin (24 bytes).
struct Bone {
    x: vec2f,
    y: vec2f,
    origin: vec2f,
}
struct Vertex {
    local: vec2f,
    index: u32,  // rigid bone or first influence
    count: u32,  // zero for rigid
}
struct Influence {
    local: vec2f,
    bone: u32,
    weight: f32,
}
@group(0) @binding(0) var<storage, read> vertices: array<Vertex>;
@group(0) @binding(1) var<storage, read> influences: array<Influence>;
@group(0) @binding(2) var<storage, read> poses: array<Bone>;
override bones_per_actor: u32;

fn transform(index: u32, p: vec2f) -> vec2f {
    let m = poses[index];
    return m.origin + m.x * p.x + m.y * p.y;
}

fn skinned_position(actor: u32, index: u32) -> vec2f {
    let base = actor * bones_per_actor;
    let v = vertices[index];
    var p = vec2f(0.);
    if v.count == 0u {
        p = transform(base + v.index, v.local);
    } else {
        for (var i = 0u; i < v.count; i++) {
            let w = influences[v.index + i];
            p += transform(base + w.bone, w.local) * w.weight;
        }
    }
    return p;
}
