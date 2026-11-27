use super::{OverlayBone, style};

pub(super) struct BoneGeometry<'a> {
    pub bone: &'a OverlayBone,
    pub length: f32,
    pub width: f32,
    pub icon_scale: f32,
    pub glyph: Option<&'static crate::bone_icons::BoneIcon>,
    pub joint_radius: f32,
    pub seat_radius: f32,
    /// Axial distance to trim when the tip ends inside a circular handle.
    pub tip_trim: f32,
}

impl<'a> BoneGeometry<'a> {
    pub fn prepare(bones: &'a [OverlayBone]) -> Vec<Self> {
        let mut shapes = Vec::with_capacity(bones.len());
        let mut handles = Vec::new();
        let mut max_radius = 0_f32;
        for bone in bones {
            if bone.icon_size <= 0. || bone.color.is_some_and(|c| c as u8 == 0) {
                continue;
            }
            let length = (bone.tip.x - bone.origin.x).hypot(bone.tip.y - bone.origin.y);
            let size = style::BoneScreenSize::for_pose(
                &bone.icon,
                bone.icon_size,
                bone.zoom,
                length,
                bone.scale_y,
            );
            let glyph = crate::bone_icons::get(&bone.icon);
            let handle_radius = size.handle_radius(if glyph.is_some() { &bone.icon } else { "" });
            if handle_radius > 0. {
                handles.push((bone.origin, handle_radius));
                max_radius = max_radius.max(handle_radius);
            }
            shapes.push(Self {
                bone,
                length,
                width: size.shaft_half_width,
                icon_scale: if glyph.is_some() {
                    size.glyph_scale
                } else {
                    size.cross_scale
                },
                glyph,
                joint_radius: size.joint_radius,
                seat_radius: handle_radius,
                tip_trim: 0.,
            });
        }
        handles.sort_unstable_by(|a, b| a.0.x.total_cmp(&b.0.x));
        for shape in shapes.iter_mut().filter(|s| s.length > 0.) {
            let b = shape.bone;
            let dx = (b.tip.x - b.origin.x) / shape.length;
            let dy = (b.tip.y - b.origin.y) / shape.length;
            // The shaft starts at its own seat. Nearby unrelated handles can
            // overlap that seat, and painter order determines what covers it.
            let first = handles.partition_point(|h| h.0.x < b.tip.x - max_radius);
            for &(center, radius) in handles[first..]
                .iter()
                .take_while(|h| h.0.x <= b.tip.x + max_radius)
            {
                let (x, y) = (center.x - b.tip.x, center.y - b.tip.y);
                if x * x + y * y <= radius * radius {
                    // Furthest extent of the disk back into the shaft's width.
                    let across = ((x * dy - y * dx).abs() - shape.width).max(0.);
                    let chord = (radius * radius - across * across).max(0.).sqrt();
                    shape.tip_trim = shape.tip_trim.max(chord - (x * dx + y * dy));
                }
            }
        }
        shapes
    }
}
