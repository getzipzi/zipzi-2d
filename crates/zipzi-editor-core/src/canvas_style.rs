//! Logical-pixel geometry shared by viewport painting and picking.
pub const POINT_RADIUS: f32 = 3.;
/// Secondary Warp lattice controls stay smaller than primary editing handles.
pub const WARP_GRID_POINT_RADIUS: f32 = 2.5;
pub const POINT_HIT_RADIUS: f32 = 6.;
/// Fixed outer radius for selected weight vertices, independent of picking.
pub const WEIGHT_RING_RADIUS: f32 = 9.;
pub const LINE_HIT_RADIUS: f32 = 3.;
pub const FRAME_PADDING: f32 = 6.;
pub const IDLE_LINE_WIDTH: f32 = 0.5;
pub const ACTIVE_LINE_WIDTH: f32 = 1.;
pub const WARP_OUTLINE_OPACITY: f32 = 0.1;
pub const ROTATION_IDLE_OPACITY: f32 = 0.2;
/// Hover changes emphasis without changing the silhouette.
pub const POINT_HOVER_COLOR: [f32; 4] = [98. / 255., 200. / 255., 120. / 255., 1.];

pub const fn line_width(selected: bool) -> f32 {
    if selected {
        ACTIVE_LINE_WIDTH
    } else {
        IDLE_LINE_WIDTH
    }
}

/// Logical-pixel radius of the translate pad inside the selected bone rotation ring.
pub const BONE_TRANSLATE_RADIUS: f32 = 17.;

/// Base dimensions at an authored icon size of one.
pub const BONE_HALF_WIDTH: f32 = 1.46;
pub const BONE_JOINT_RADIUS: f32 = 1.35;
const BONE_ICON_SCALE: f32 = 2. / 3.;

/// Screen geometry used by overlay painting, shaft clipping, and picking.
#[derive(Clone, Copy)]
pub struct BoneScreenSize {
    pub shaft_half_width: f32,
    pub joint_radius: f32,
    pub glyph_scale: f32,
    pub cross_scale: f32,
}

impl BoneScreenSize {
    /// `length` is the projected shaft length in logical pixels.
    pub fn new(icon_size: f32, zoom: f32, length: f32) -> Self {
        let joint_size = zoom.hypot(1.15) * icon_size;
        let glyph_size = zoom.hypot(0.95) * icon_size;
        // Improve the base size at low zoom. Scale the extra width from
        // bone length linearly so long bones preserve their proportions.
        let weight = length / (length + 100. * zoom);
        let length_size = zoom * icon_size * weight;
        Self {
            shaft_half_width: BONE_HALF_WIDTH * (joint_size + 2.7 * length_size),
            joint_radius: BONE_JOINT_RADIUS * (joint_size + 1.55 * length_size),
            glyph_scale: BONE_ICON_SCALE * glyph_size,
            cross_scale: BONE_ICON_SCALE * joint_size,
        }
    }

    pub fn for_pose(icon: &str, icon_size: f32, zoom: f32, length: f32, scale_y: f32) -> Self {
        let mut size = Self::new(icon_size, zoom, length);
        size.shaft_half_width *= scale_y.abs();
        if !icon.is_empty() {
            size.glyph_scale *= scale_y.abs();
            size.joint_radius = Self::new(icon_size, zoom, 0.).joint_radius.clamp(2., 4.);
        }
        size
    }

    /// Circular handle radius used to clip a shaft meeting that handle.
    pub fn handle_radius(self, icon: &str) -> f32 {
        match icon {
            "" => self.joint_radius,
            "circle" => 7. * self.glyph_scale,
            _ => 0.,
        }
    }
}

/// The widest station, aperture half-width, and terminal half-width. Distances
/// are in the same units as the input. Packed directly into the shader instance.
pub fn bone_profile(length: f32, width: f32, constrained: bool) -> [f32; 3] {
    let shoulder = (width * 1.08).min(length * 0.5);
    if constrained {
        [shoulder, width * 0.59, width * 0.10]
    } else {
        [shoulder, 0., width * 0.048]
    }
}

/// The opening starts, widens, and closes at these axial distances.
pub fn bone_aperture_stations(length: f32, width: f32, shoulder: f32) -> [f32; 3] {
    let stop = shoulder + 0.50 * (length - shoulder);
    [
        0.94 * shoulder,
        (shoulder + 0.19 * width).min((shoulder + stop) * 0.5),
        stop,
    ]
}

/// Outer and inner half-widths at the pointer, matching bone_shaft.shader.
pub fn bone_cross_section(
    length: f32,
    width: f32,
    x: f32,
    [shoulder, opening, nose]: [f32; 3],
    has_seat: bool,
) -> (f32, f32) {
    let heel = if has_seat { shoulder * 0.42 } else { 0. };
    let outer = if x < shoulder {
        width * ((x - heel) / (shoulder - heel)).max(0.)
    } else {
        let t = ((x - shoulder) / (length - shoulder)).clamp(0., 1.);
        nose + (width - nose) * (1. - t) * (1. - 0.16 * t)
    };
    let [start, peak, stop] = bone_aperture_stations(length, width, shoulder);
    let inner = opening
        * ((x - start) / (peak - start))
            .min((stop - x) / (stop - peak))
            .max(0.);
    (outer, inner)
}

pub const BONE_CROSS_ARM_RADIUS: f32 = 0.70;

/// Endpoints of the four directional ticks on a zero-length bone, in joint-local model units.
pub const BONE_CROSS_ARMS: [([f32; 2], [f32; 2]); 4] = [
    ([3.7, 0.], [10.8, 0.]),
    ([-3.7, 0.], [-6.8, 0.]),
    ([0., -3.7], [0., -6.8]),
    ([0., 3.7], [0., 6.8]),
];
