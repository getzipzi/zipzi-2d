use crate::types::{Appearance, RotationPose, Status};

pub fn validate_appearance(a: &Appearance, id: &str) -> Status {
    // MOC3 keyform opacity can exceed 1 (e.g. authored 1.00005).
    // Core interpolates it without clamping; retain that value for roundtrips.
    if !a.opacity.is_finite() || a.opacity < 0.0 {
        return Status::error("INVALID_OPACITY", id);
    }
    for &c in a.multiply.iter().chain(a.screen.iter()) {
        if !c.is_finite() || c < 0.0 || c > 1.0 {
            return Status::error("INVALID_COLOR", id);
        }
    }
    Status::ok()
}

pub fn validate_draw_order(order: f32, id: &str) -> Status {
    if !order.is_finite() || order < -32768.0 || order > 32767.0 {
        return Status::error(
            "INVALID_DRAW_ORDER",
            format!("{}: supported order range -32768..32767", id),
        );
    }
    Status::ok()
}

pub fn pose_valid(p: &RotationPose, id: &str) -> Status {
    // Cubism interpolates rotation scale as a signed scalar.
    if !p.origin.x.is_finite()
        || !p.origin.y.is_finite()
        || !p.angle.is_finite()
        || !p.scale.is_finite()
    {
        return Status::error("INVALID_ROTATION", id);
    }
    Status::ok()
}
