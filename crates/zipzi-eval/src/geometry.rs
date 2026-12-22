use zipzi_contract::model::{Status, Vec2};

/// Reduce both coordinates together so the valid case can be vectorized.
/// Consumers keep their own diagnostic and the identity of the failing mesh.
#[inline]
pub fn positions_finite(positions: &[Vec2]) -> bool {
    positions
        .iter()
        .fold(true, |ok, p| ok & p.x.is_finite() & p.y.is_finite())
}

pub fn validate_positions(positions: &[Vec2]) -> Status {
    if !positions_finite(positions) {
        return Status::error("NON_FINITE", "Coordinates must be finite float32 values.");
    }
    Status::ok()
}

pub fn validate_render_mesh(positions: &[Vec2], uvs: &[Vec2], indices: &[u32]) -> Status {
    if positions.len() > (i32::MAX as usize) || positions.len() != uvs.len() {
        return Status::error(
            "INVALID_LENGTH",
            "A mesh needs matching positions and UVs within 32-bit limits.",
        );
    }
    let s = validate_positions(positions);
    if !s.is_ok() {
        return s;
    }
    let s = validate_positions(uvs);
    if !s.is_ok() {
        return s;
    }
    // Zero-triangle mesh: indices are empty; valid geometry without rasterized triangles
    if indices.is_empty() {
        return Status::ok();
    }
    if !indices.len().is_multiple_of(3) || indices.len() > (i32::MAX as usize) {
        return Status::error(
            "INVALID_LENGTH",
            "Triangle indices must be a multiple of three.",
        );
    }
    if positions.len() < 3 {
        return Status::error(
            "INVALID_LENGTH",
            "A mesh with triangles needs at least three vertices.",
        );
    }
    for &chunk in indices.as_chunks::<3>().0 {
        let (a, b, c) = (chunk[0] as usize, chunk[1] as usize, chunk[2] as usize);
        if a >= positions.len() || b >= positions.len() || c >= positions.len() {
            return Status::error(
                "INVALID_INDEX",
                "Triangle index is outside the vertex array.",
            );
        }
        if a == b || b == c || a == c {
            return Status::error(
                "REPEATED_VERTEX",
                "A triangle must reference three distinct vertices.",
            );
        }
    }
    Status::ok()
}
