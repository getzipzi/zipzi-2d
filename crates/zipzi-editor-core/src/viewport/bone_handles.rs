//! Viewport-space bone grips and their inverse FK calculations.
use crate::canvas_style::BONE_TRANSLATE_RADIUS;
use crate::picking::{CanvasBone, CanvasSkeleton, distance2, segment_distance2};
use crate::property::bone;
use crate::*;
use anyhow::{Result, anyhow, ensure};
use zipzi_core::skeleton::{Bone, BoneChannel, BoneRotationBasis, BoneWorld};

const ROTATION_RING: f32 = 22.;
const RING_OUTER_RADIUS: f32 = 28.;
const SCALE_START: f32 = RING_OUTER_RADIUS + 4.;
const SCALE_HIT_RADIUS: f32 = 5.;
const SHEAR_RADIUS: f32 = ROTATION_RING + 8.;
const SHEAR_HIT_RADIUS: f32 = 7.;
const DRAG_THRESHOLD: f32 = 2.;

pub(super) enum BoneGizmo {
    Full,
    Shear { captured_radius: Option<f32> },
}

struct AngleDrag {
    cursor_point: ViewportPoint,
    origin: ViewportPoint,
    basis: BoneRotationBasis,
    start_pointer: f64,
    delta: f64,
    shear_y_radius: Option<f32>,
}

impl AngleDrag {
    fn direction(origin: ViewportPoint, point: ViewportPoint) -> [f64; 2] {
        [f64::from(point.x - origin.x), f64::from(origin.y - point.y)]
    }

    fn new(
        handle: BoneHandle,
        point: ViewportPoint,
        transform: ViewportTransform,
        bone: &CanvasBone,
        skeleton: &CanvasSkeleton,
        record: &Bone,
    ) -> Result<Self> {
        let name = &record.name;
        let basis = bone.angle_basis(skeleton, record, handle)?;
        let origin = transform.to_viewport(bone.origin);
        let start_pointer = basis
            .angle(Self::direction(origin, point))
            .ok_or_else(|| anyhow!("{name}: drag away from the joint"))?;
        Ok(Self {
            cursor_point: point,
            origin,
            basis,
            start_pointer,
            delta: 0.,
            // Keep both grips on their starting sides throughout the drag.
            shear_y_radius: handle.is_shear().then(|| {
                let frame = ScaleFrame::new(bone, transform);
                frame.shear_y_radius(frame.shear_directions(skeleton.worlds[&bone.object.id]))
            }),
        })
    }

    fn value(&mut self, start: f64, point: ViewportPoint, snap: Option<f64>) -> Result<f64> {
        if distance2(point, self.origin) >= 1.
            && let Some(angle) = self.basis.angle(Self::direction(self.origin, point))
        {
            self.cursor_point = point;
            let delta = angle - self.start_pointer;
            self.delta = delta + ((self.delta - delta) / 360.).round() * 360.;
        }
        let delta = snap.map_or(self.delta, |step| (self.delta / step).round() * step);
        let value = (start + delta) as f32;
        ensure!(value.is_finite(), "Invalid bone angle");
        Ok(if self.delta.abs() < 1e-4 {
            start
        } else {
            f64::from(value)
        })
    }
}

/// Three draggable sides of the selected bone's local scale frame.
struct ScaleFrame {
    edges: [(ViewportPoint, ViewportPoint); 3],
    x_direction: [f32; 2],
    y_direction: [f32; 2],
    x_unit: f32,
    y_unit: f32,
}

impl ScaleFrame {
    fn new(bone: &CanvasBone, transform: ViewportTransform) -> Self {
        let root = transform.to_viewport(bone.origin);
        let tip = transform.to_viewport(bone.tip);
        let dx = tip.x - root.x;
        let dy = tip.y - root.y;
        let length = dx.hypot(dy);
        let direction = if bone.handles_follow_icon() {
            bone.icon_angle
        } else {
            bone.icon_angle + bone.display.icon_rotation.to_radians()
        };
        let x_direction = if length > 0. {
            [dx / length, dy / length]
        } else {
            let sign = if bone.display.icon.is_empty() {
                bone.length.signum()
            } else {
                bone.local.scale_x.signum() * bone.length.signum()
            };
            [direction.cos() * sign, direction.sin() * sign]
        };
        let y_direction = [x_direction[1], -x_direction[0]];
        let x_unit = if bone.local.scale_x.abs() > 0. {
            length / bone.local.scale_x.abs()
        } else {
            bone.length.abs() * transform.scale
        }
        .max(24.);
        let y_unit = 14.;
        // Leave room for the ring and setup-length grip, including collapsed bones.
        let end = 48. + x_unit * bone.local.scale_x.abs();
        let half_width = 13. + y_unit * bone.local.scale_y.abs();
        let at = |x: f32, y: f32| ViewportPoint {
            x: root.x + x * x_direction[0] + y * y_direction[0],
            y: root.y + x * x_direction[1] + y * y_direction[1],
        };
        Self {
            edges: [
                (at(end, half_width), at(end, -half_width)),
                (at(SCALE_START, half_width), at(end, half_width)),
                (at(SCALE_START, -half_width), at(end, -half_width)),
            ],
            x_direction,
            y_direction,
            x_unit,
            y_unit,
        }
    }

    // The shear plane follows the deformed grid. A pivot's icon rotation
    // affects the scale frame, but must never rotate the grid's axes.
    fn shear_directions(&self, world: BoneWorld) -> [[f32; 2]; 2] {
        let screen = |[x, y]: [f64; 2], fallback| {
            let length = x.hypot(y);
            if length > 0. {
                [(x / length) as f32, (-y / length) as f32]
            } else {
                fallback
            }
        };
        let x = screen(world.x_axis, self.x_direction);
        let y = screen(world.y_axis, [x[1], -x[0]]);
        let back = x.map(|v| -v);
        [if self.covers_scale(back) { x } else { back }, y]
    }

    fn covers_scale(&self, [x, y]: [f32; 2]) -> bool {
        let dot = x * self.x_direction[0] + y * self.x_direction[1];
        SHEAR_RADIUS * dot + SHEAR_HIT_RADIUS >= SCALE_START - SCALE_HIT_RADIUS
    }

    // Stagger only grips that land on the same side of nearly parallel axes.
    fn shear_y_radius(&self, [x, y]: [[f32; 2]; 2]) -> f32 {
        let sign = if self.covers_scale(y) { -1. } else { 1. };
        let dot = sign * (x[0] * y[0] + x[1] * y[1]);
        let spacing = 2. * SHEAR_HIT_RADIUS + 2.;
        let separation2 = 2. * SHEAR_RADIUS.powi(2) * (1. - dot);
        let extra = if separation2 < spacing.powi(2) {
            spacing
        } else {
            0.
        };
        (SHEAR_RADIUS + extra) * sign
    }

    fn shear_handles(
        &self,
        origin: ViewportPoint,
        world: BoneWorld,
        captured_radius: Option<f32>,
    ) -> BoneShearHandles {
        let at = |[x, y]: [f32; 2], r: f32| ViewportPoint {
            x: origin.x + r * x,
            y: origin.y + r * y,
        };
        let [x, y] = self.shear_directions(world);
        BoneShearHandles {
            origin,
            x: at(x, SHEAR_RADIUS),
            y: at(
                y,
                captured_radius.unwrap_or_else(|| self.shear_y_radius([x, y])),
            ),
        }
    }

    fn hit(&self, point: ViewportPoint) -> Option<BoneHandle> {
        self.edges
            .iter()
            .zip([
                BoneHandle::ScaleX,
                BoneHandle::ScaleY(1),
                BoneHandle::ScaleY(-1),
            ])
            .map(|(&(a, b), handle)| (segment_distance2(point, a, b), handle))
            .filter(|(distance, _)| *distance <= SCALE_HIT_RADIUS.powi(2))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, handle)| handle)
    }
}

impl CanvasBone {
    // A standard pivot has no shaft, so its ring and scale frame follow the cross.
    // Custom glyphs rotate independently of the transform handles.
    fn handles_follow_icon(&self) -> bool {
        self.length == 0. && self.display.icon.is_empty()
    }

    fn ring_world(&self, skeleton: &CanvasSkeleton) -> BoneWorld {
        let mut world = skeleton.worlds[&self.object.id];
        if self.handles_follow_icon() && self.display.icon_rotation != 0. {
            // Apply the same display offset as icon_angle when inverting ring motion.
            let (sin, cos) = f64::from(self.display.icon_rotation).to_radians().sin_cos();
            let rotate = |[x, y]: [f64; 2]| [cos * x - sin * y, sin * x + cos * y];
            world.x_axis = rotate(world.x_axis);
            world.y_axis = rotate(world.y_axis);
        }
        world
    }

    fn angle_basis(
        &self,
        skeleton: &CanvasSkeleton,
        record: &Bone,
        handle: BoneHandle,
    ) -> Result<BoneRotationBasis> {
        let parent = match record.parent_bone() {
            Some(id) => Some(
                *skeleton
                    .worlds
                    .get(id)
                    .ok_or_else(|| anyhow!("Missing parent bone {id}"))?,
            ),
            None => None,
        };
        if handle.is_shear() {
            BoneRotationBasis::for_shear(
                self.local,
                parent,
                record.inherit,
                skeleton.worlds[&self.object.id],
                handle.channels()[0],
            )
            .ok_or_else(|| {
                anyhow!(
                    "{}: cannot recover {} from the displayed bone basis",
                    record.name,
                    handle.label()
                )
            })
        } else {
            BoneRotationBasis::new(
                self.local,
                parent,
                record.inherit,
                self.ring_world(skeleton),
            )
            .ok_or_else(|| {
                anyhow!(
                    "{}: cannot recover rotation from the displayed bone basis",
                    record.name
                )
            })
        }
    }

    pub(super) fn scale_axis(
        &self,
        transform: ViewportTransform,
        press: ViewportPoint,
        point: ViewportPoint,
    ) -> BoneHandle {
        let frame = ScaleFrame::new(self, transform);
        let project = |[x, y]: [f32; 2]| (point.x - press.x) * x + (point.y - press.y) * y;
        if project(frame.x_direction).abs() >= project(frame.y_direction).abs() {
            BoneHandle::ScaleX
        } else {
            BoneHandle::ScaleY(1)
        }
    }

    pub(super) fn transform_hit(
        &self,
        frame: &CanvasFrame,
        point: ViewportPoint,
        mode: Option<BoneTransform>,
    ) -> Option<BoneHandle> {
        let origin = frame.transform.to_viewport(self.origin);
        let d = distance2(origin, point);
        let shear_only = mode == Some(BoneTransform::Shear);
        if d <= BONE_TRANSLATE_RADIUS.powi(2) {
            return (!shear_only).then_some(BoneHandle::Joint);
        }
        // Split the gap between the rotation ring and the shear grips evenly.
        if !shear_only && d <= ((ROTATION_RING + SHEAR_RADIUS) * 0.5).powi(2) {
            return Some(BoneHandle::Rotation);
        }
        let axes = ScaleFrame::new(self, frame.transform);
        let handles = axes.shear_handles(
            origin,
            frame.geometry.skeleton.worlds[&self.object.id],
            None,
        );
        if distance2(handles.x, point) <= SHEAR_HIT_RADIUS.powi(2) {
            Some(BoneHandle::ShearX)
        } else if distance2(handles.y, point) <= SHEAR_HIT_RADIUS.powi(2) {
            Some(BoneHandle::ShearY)
        } else if shear_only {
            None
        } else if d <= RING_OUTER_RADIUS.powi(2) {
            Some(BoneHandle::Rotation)
        } else {
            axes.hit(point)
        }
    }

    pub(super) fn handle_access<'a>(
        &'a self,
        skeleton: &'a CanvasSkeleton,
        document: &Document,
    ) -> impl Fn(BoneHandle) -> Result<()> + 'a {
        self.transform_access(skeleton, document, true)
    }

    pub(super) fn transform_access<'a>(
        &'a self,
        skeleton: &'a CanvasSkeleton,
        document: &Document,
        pointer: bool,
    ) -> impl Fn(BoneHandle) -> Result<()> + 'a {
        let model = document.model();
        let locked = document.object_state_index().is_locked(&self.object);
        move |handle| {
            let record = model
                .bone(&self.object.id)
                .ok_or_else(|| anyhow!("Bone no longer exists"))?;
            ensure!(!locked, "{} is locked", record.name);
            handle.check_constraint(self, &record.name)?;
            let world = skeleton.worlds[&self.object.id];
            match handle {
                // Keyboard shear edits local values even when an axis has collapsed.
                BoneHandle::ShearX | BoneHandle::ShearY if !pointer => {}
                BoneHandle::Rotation | BoneHandle::ShearX | BoneHandle::ShearY => {
                    self.angle_basis(skeleton, record, handle)?;
                }
                BoneHandle::Joint => ensure!(
                    JointParent::new(record, skeleton)
                        .and_then(|p| p.translate(
                            [self.local.x, self.local.y],
                            [0.; 2],
                            [self.local.x, self.local.y]
                        ))
                        .is_ok(),
                    "{}: cannot translate in the displayed parent space",
                    record.name
                ),
                BoneHandle::Length => ensure!(
                    world.x_axis[0].hypot(world.x_axis[1]) > 1e-10,
                    "{}: bone X axis is collapsed",
                    record.name
                ),
                _ => {}
            }
            Ok(())
        }
    }

    pub(super) fn transform_overlay(
        &self,
        transform: ViewportTransform,
        skeleton: &CanvasSkeleton,
        document: &Document,
        gizmo: BoneGizmo,
        mut context: impl FnMut(BoneHandle) -> Result<()>,
        overlay: &mut OverlaySnapshot,
    ) {
        let frame = ScaleFrame::new(self, transform);
        let access = self.handle_access(skeleton, document);
        let mut reason = |h| {
            access(h)
                .and_then(|_| context(h))
                .err()
                .map(|e| e.to_string())
        };
        let origin = transform.to_viewport(self.origin);
        let captured_radius = match gizmo {
            BoneGizmo::Full => None,
            BoneGizmo::Shear { captured_radius } => captured_radius,
        };
        overlay.bone_shear_handles =
            Some(frame.shear_handles(origin, skeleton.worlds[&self.object.id], captured_radius));
        let restrictions = &mut overlay.feedback.bone_handle_restrictions;
        restrictions.shear_x = reason(BoneHandle::ShearX);
        restrictions.shear_y = reason(BoneHandle::ShearY);
        if matches!(gizmo, BoneGizmo::Shear { .. }) {
            return;
        }
        restrictions.translate = reason(BoneHandle::Joint);
        restrictions.rotate = reason(BoneHandle::Rotation);
        restrictions.scale_x = reason(BoneHandle::ScaleX);
        restrictions.scale_y = reason(BoneHandle::ScaleY(1));
        restrictions.length = reason(BoneHandle::Length);
        overlay.bone_scale_edges = Some(frame.edges);
        overlay.bone_ring = Some(BoneTransformRing {
            origin,
            radius: ROTATION_RING,
            direction: frame.x_direction,
        });
    }

    pub(crate) fn overlay(
        &self,
        transform: ViewportTransform,
        selected: bool,
        hovered: bool,
    ) -> OverlayBone {
        OverlayBone {
            icon_angle: self.icon_angle,
            icon_size: self.display.icon_size,
            scale_y: self.local.scale_y,
            icon_order: self.icon_order,
            constrained: self.constraint_effect.active,
            zoom: transform.scale,
            foreground: self.foreground,
            color: self.display.color,
            display_color: None,
            icon: self.display.icon.clone(),
            origin: transform.to_viewport(self.origin),
            tip: transform.to_viewport(self.tip),
            selected,
            hovered,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BoneHandle {
    Rotation,
    Joint,
    Length,
    ScaleX,
    ScaleY(i8),
    ShearX,
    ShearY,
}

impl BoneHandle {
    pub(super) fn is_shear(self) -> bool {
        matches!(self, Self::ShearX | Self::ShearY)
    }

    fn check_constraint(self, bone: &CanvasBone, name: &str) -> Result<()> {
        use zipzi_core::skeleton::TransformProperty as P;
        let effect = bone.constraint_effect;
        let constrained = match self {
            Self::Rotation => effect.drives(P::Rotate),
            Self::Joint => effect.drives(P::X) || effect.drives(P::Y),
            Self::ScaleX => effect.drives(P::ScaleX),
            Self::ScaleY(_) => effect.drives(P::ScaleY),
            Self::Length | Self::ShearX => false,
            Self::ShearY => effect.drives(P::ShearY),
        };
        ensure!(
            !constrained,
            "{name}: {} is driven by a constraint",
            self.label()
        );
        Ok(())
    }

    pub(super) fn cursor_angle(
        self,
        bone: &CanvasBone,
        transform: ViewportTransform,
        point: ViewportPoint,
    ) -> f32 {
        let root = transform.to_viewport(bone.origin);
        if self == Self::Rotation || self.is_shear() {
            return (point.y - root.y).atan2(point.x - root.x) + std::f32::consts::FRAC_PI_2;
        }
        let frame = ScaleFrame::new(bone, transform);
        let [x, y] = match self {
            Self::ScaleY(_) => frame.y_direction,
            _ => frame.x_direction,
        };
        y.atan2(x)
    }

    pub(super) fn hint(self, angle: f32, out: &mut OverlaySnapshot) {
        for bone in &mut out.bones {
            bone.hovered = false;
        }
        let restrictions = &out.feedback.bone_handle_restrictions;
        let restriction = match self {
            Self::Joint => &restrictions.translate,
            Self::Rotation => &restrictions.rotate,
            Self::Length => &restrictions.length,
            Self::ScaleX => &restrictions.scale_x,
            Self::ScaleY(_) => &restrictions.scale_y,
            Self::ShearX => &restrictions.shear_x,
            Self::ShearY => &restrictions.shear_y,
        };
        out.feedback.point_unavailable = restriction.clone();
        out.feedback.bone_handle_hint = Some(if restriction.is_some() {
            CanvasGestureKind::Unavailable
        } else {
            self.gesture()
        });
        out.feedback.active_handle_radians = angle;
    }

    pub(super) fn gesture(self) -> CanvasGestureKind {
        match self {
            Self::Rotation => CanvasGestureKind::Rotate,
            Self::Joint => CanvasGestureKind::Move,
            Self::ShearX => CanvasGestureKind::BoneShearX,
            Self::ShearY => CanvasGestureKind::BoneShearY,
            Self::Length => CanvasGestureKind::BoneLength,
            Self::ScaleX | Self::ScaleY(_) => CanvasGestureKind::Scale,
        }
    }

    pub(super) fn properties(self) -> &'static [PropertySpec] {
        match self {
            Self::Rotation => &[bone::ROTATION],
            Self::Joint => &[bone::X, bone::Y],
            Self::Length => &[bone::LENGTH],
            Self::ScaleX => &[bone::SCALE_X],
            Self::ScaleY(_) => &[bone::SCALE_Y],
            Self::ShearX => &[bone::SHEAR_X],
            Self::ShearY => &[bone::SHEAR_Y],
        }
    }

    pub(super) fn channels(self) -> &'static [BoneChannel] {
        match self {
            Self::Rotation => &[BoneChannel::Rotation],
            Self::Joint => &[BoneChannel::X, BoneChannel::Y],
            Self::Length => &[],
            Self::ScaleX => &[BoneChannel::ScaleX],
            Self::ScaleY(_) => &[BoneChannel::ScaleY],
            Self::ShearX => &[BoneChannel::ShearX],
            Self::ShearY => &[BoneChannel::ShearY],
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Rotation => "Rotation",
            Self::Joint => "Translate",
            Self::Length => "Bone length",
            Self::ScaleX => "Scale X",
            Self::ScaleY(_) => "Scale Y",
            Self::ShearX => "Shear X",
            Self::ShearY => "Shear Y",
        }
    }

    pub(super) fn baseline(self, bone: &CanvasBone) -> [f64; 2] {
        let value = match self {
            Self::Joint => return [bone.local.x, bone.local.y],
            Self::Rotation => bone.local.rotation,
            Self::Length => bone.length,
            Self::ScaleX => bone.local.scale_x,
            Self::ScaleY(_) => bone.local.scale_y,
            Self::ShearX => bone.local.shear_x,
            Self::ShearY => bone.local.shear_y,
        };
        [f64::from(value), 0.]
    }
}

pub(super) enum JointParent {
    Model,
    Bone(BoneWorld),
    Warp(std::sync::Arc<zipzi_core::evaluation::MeshParentSpace>),
}
impl JointParent {
    pub(super) fn new(record: &Bone, skeleton: &CanvasSkeleton) -> Result<Self> {
        use zipzi_core::SpaceParentId;
        match &record.parent_id {
            None => Ok(Self::Model),
            Some(SpaceParentId::Bone(id)) => skeleton
                .worlds
                .get(id)
                .copied()
                .map(Self::Bone)
                .ok_or_else(|| anyhow!("Missing parent bone {id}")),
            Some(SpaceParentId::Warp(id)) => skeleton
                .warp_parents
                .get(id)
                .cloned()
                .map(Self::Warp)
                .ok_or_else(|| anyhow!("Missing parent Warp {id}")),
        }
    }
    pub(super) fn translate(
        &self,
        local: [f64; 2],
        delta: [f64; 2],
        seed: [f64; 2],
    ) -> Result<[f64; 2]> {
        let d = match self {
            Self::Model => delta,
            Self::Bone(world) => BoneWorld {
                origin: [0.; 2],
                ..*world
            }
            .authoring_point(delta)
            .ok_or_else(|| anyhow!("Cannot translate in the displayed parent space"))?,
            Self::Warp(space) => return Ok(space.displaced_pivot(local, delta, seed)?),
        };
        Ok([local[0] + d[0], local[1] + d[1]])
    }
}
pub(super) struct BoneDrag {
    baseline: [f64; 2],
    press: ViewportPoint,
    moved: bool,
    motion: BonePointerMotion,
}

enum BonePointerMotion {
    Angle(AngleDrag),
    Translate {
        transform: ViewportTransform,
        parent: JointParent,
        local_press: [f64; 2],
        seed: [f64; 2],
        horizontal: Option<bool>,
    },
    Scale {
        delta_per_pixel: [f32; 2],
    },
    Resize {
        axis: [f64; 2],
        projection_scale: f64,
    },
}

fn model_point(transform: ViewportTransform, point: ViewportPoint) -> [f64; 2] {
    let p = transform.to_model(point);
    [f64::from(p.x), f64::from(p.y)]
}

impl BoneDrag {
    pub(super) fn exceeds_threshold(press: ViewportPoint, point: ViewportPoint) -> bool {
        distance2(press, point) >= DRAG_THRESHOLD.powi(2)
    }

    pub(super) fn new(
        handle: BoneHandle,
        point: ViewportPoint,
        transform: ViewportTransform,
        bone: &CanvasBone,
        skeleton: &CanvasSkeleton,
        model: &zipzi_core::state::DocumentState,
    ) -> Result<Self> {
        let record = model
            .bone(&bone.object.id)
            .ok_or_else(|| anyhow!("Bone no longer exists"))?;
        let name = &record.name;
        handle.check_constraint(bone, name)?;
        let motion = match handle {
            BoneHandle::Rotation | BoneHandle::ShearX | BoneHandle::ShearY => {
                BonePointerMotion::Angle(AngleDrag::new(
                    handle, point, transform, bone, skeleton, record,
                )?)
            }
            BoneHandle::Joint => {
                let parent = JointParent::new(record, skeleton)?;
                let seed = [bone.local.x, bone.local.y];
                parent.translate(seed, [0.; 2], seed)?;
                let local_press = model_point(transform, point);
                BonePointerMotion::Translate {
                    transform,
                    parent,
                    local_press,
                    seed,
                    horizontal: None,
                }
            }
            BoneHandle::ScaleX | BoneHandle::ScaleY(_) => {
                let frame = ScaleFrame::new(bone, transform);
                let (direction, unit, sign) = match handle {
                    BoneHandle::ScaleY(side) => (
                        frame.y_direction,
                        frame.y_unit,
                        f32::from(side) * bone.local.scale_y.signum(),
                    ),
                    _ => (frame.x_direction, frame.x_unit, bone.local.scale_x.signum()),
                };
                BonePointerMotion::Scale {
                    delta_per_pixel: direction.map(|v| sign * v / unit),
                }
            }
            BoneHandle::Length => {
                let axis = skeleton.worlds[&bone.object.id].x_axis;
                ensure!(
                    axis[0].hypot(axis[1]) > 1e-10,
                    "{name}: bone X axis is collapsed"
                );
                BonePointerMotion::Resize {
                    axis,
                    projection_scale: f64::from(transform.scale),
                }
            }
        };
        Ok(Self {
            baseline: handle.baseline(bone),
            press: point,
            moved: false,
            motion,
        })
    }

    pub(super) fn cursor_point(&self) -> ViewportPoint {
        match &self.motion {
            BonePointerMotion::Angle(drag) => drag.cursor_point,
            _ => self.press,
        }
    }

    pub(super) fn shear_y_radius(&self) -> Option<f32> {
        match &self.motion {
            BonePointerMotion::Angle(drag) => drag.shear_y_radius,
            _ => None,
        }
    }

    pub(super) fn changes(
        &mut self,
        mut point: ViewportPoint,
        snap: Option<f64>,
    ) -> Result<[Option<f64>; 2]> {
        ensure!(
            point.x.is_finite() && point.y.is_finite(),
            "Invalid pointer position"
        );
        self.moved |= Self::exceeds_threshold(self.press, point);
        if !self.moved {
            return Ok([None, None]);
        }
        let values = match &mut self.motion {
            BonePointerMotion::Angle(angle) => [angle.value(self.baseline[0], point, snap)?, 0.],
            BonePointerMotion::Translate {
                transform,
                parent,
                local_press,
                seed,
                horizontal,
            } => {
                if snap.is_some() {
                    if *horizontal.get_or_insert_with(|| {
                        (point.x - self.press.x).abs() >= (point.y - self.press.y).abs()
                    }) {
                        point.y = self.press.y;
                    } else {
                        point.x = self.press.x;
                    }
                } else {
                    *horizontal = None;
                }
                let current = model_point(*transform, point);
                *seed = parent.translate(
                    self.baseline,
                    std::array::from_fn(|i| current[i] - local_press[i]),
                    *seed,
                )?;
                *seed
            }
            BonePointerMotion::Scale {
                delta_per_pixel: [x, y],
            } => [
                self.baseline[0]
                    + f64::from((point.x - self.press.x) * *x + (point.y - self.press.y) * *y),
                0.,
            ],
            BonePointerMotion::Resize {
                axis,
                projection_scale,
            } => {
                let [dx, dy] = AngleDrag::direction(self.press, point);
                let delta = (dx * axis[0] + dy * axis[1])
                    / (*projection_scale * (axis[0] * axis[0] + axis[1] * axis[1]));
                let length = self.baseline[0] + delta;
                [
                    if self.baseline[0] < 0. {
                        length.min(0.)
                    } else {
                        length.max(0.)
                    },
                    0.,
                ]
            }
        };
        ensure!(values.iter().all(|v| v.is_finite()), "Invalid bone pose");
        Ok(std::array::from_fn(|i| {
            (values[i] != self.baseline[i]).then_some(values[i])
        }))
    }
}

impl CanvasBone {
    pub(super) fn length_handle(
        &self,
        transform: ViewportTransform,
        world: BoneWorld,
    ) -> Option<ViewportPoint> {
        if self.length == 0. {
            return None;
        }
        let origin = transform.to_viewport(self.origin);
        let tip = transform.to_viewport(self.tip);
        if distance2(origin, tip) >= (RING_OUTER_RADIUS + 7.).powi(2) {
            return Some(tip);
        }
        let [x, y] = world.x_axis;
        let norm = x.hypot(y);
        if norm <= 1e-10 {
            return None;
        }
        let d = f64::from((RING_OUTER_RADIUS + 7.) * self.length.signum());
        Some(ViewportPoint {
            x: origin.x + (d * x / norm) as f32,
            y: origin.y - (d * y / norm) as f32,
        })
    }
}
