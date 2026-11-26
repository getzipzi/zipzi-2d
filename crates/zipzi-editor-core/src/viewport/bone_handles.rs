//! Viewport-space bone grips and their inverse FK calculations.
use crate::picking::{CanvasBone, CanvasSkeleton, distance2};
use crate::property::bone;
use crate::*;
use anyhow::{Result, anyhow, ensure};
use zipzi_core::skeleton::{BoneChannel, BoneRotationBasis, BoneWorld};

const ROTATION_RING: f32 = 24.;
const RING_HIT_WIDTH: f32 = 4.;
const DRAG_THRESHOLD: f32 = 2.;

struct RotationDrag {
    press: ViewportPoint,
    origin: ViewportPoint,
    basis: BoneRotationBasis,
    start_pointer: f64,
    start_value: f32,
    delta: f64,
    moving: bool,
}

impl RotationDrag {
    fn direction(origin: ViewportPoint, point: ViewportPoint) -> [f64; 2] {
        [f64::from(point.x - origin.x), f64::from(origin.y - point.y)]
    }

    fn new(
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
        ensure!(
            !bone.constrained,
            "{name}: rotation is driven by a constraint"
        );
        let basis = BoneRotationBasis::new(
            bone.local,
            record.parent_id.as_ref().map(|id| skeleton.worlds[id]),
            record.inherit,
            skeleton.worlds[&bone.object.id],
        )
        .ok_or_else(|| anyhow!("{name}: cannot recover rotation from the displayed bone basis"))?;
        let origin = transform.to_viewport(bone.origin);
        let start_pointer = basis
            .angle(Self::direction(origin, point))
            .ok_or_else(|| anyhow!("{name}: drag away from the joint to rotate"))?;
        Ok(Self {
            press: point,
            origin,
            basis,
            start_pointer,
            start_value: bone.local.rotation,
            delta: 0.,
            moving: false,
        })
    }

    fn value(&mut self, point: ViewportPoint) -> Result<f32> {
        ensure!(
            point.x.is_finite() && point.y.is_finite(),
            "Invalid pointer position"
        );
        if !self.moving && distance2(point, self.press) < DRAG_THRESHOLD.powi(2) {
            return Ok(self.start_value);
        }
        self.moving = true;
        if distance2(point, self.origin) >= 1.
            && let Some(angle) = self.basis.angle(Self::direction(self.origin, point))
        {
            let delta = angle - self.start_pointer;
            self.delta = delta + ((self.delta - delta) / 360.).round() * 360.;
        }
        let value = (f64::from(self.start_value) + self.delta) as f32;
        ensure!(value.is_finite(), "Invalid bone rotation");
        Ok(if self.delta.abs() < 1e-4 {
            self.start_value
        } else {
            value
        })
    }
}

impl CanvasBone {
    pub(crate) fn ring_hit(&self, transform: ViewportTransform, point: ViewportPoint) -> bool {
        (distance2(transform.to_viewport(self.origin), point).sqrt() - ROTATION_RING).abs()
            <= RING_HIT_WIDTH
    }

    pub(crate) fn rotation_ring(
        &self,
        transform: ViewportTransform,
        overlay: &mut OverlaySnapshot,
    ) {
        let origin = transform.to_viewport(self.origin);
        let points = (0..=32).map(|i| {
            let angle = (i as f32) * std::f32::consts::TAU / 32.;
            let (sin, cos) = angle.sin_cos();
            ViewportPoint {
                x: origin.x + cos * ROTATION_RING,
                y: origin.y + sin * ROTATION_RING,
            }
        });
        let mut previous = None;
        for point in points {
            if let Some(a) = previous {
                overlay.gizmo_lines.push((a, point));
            }
            previous = Some(point);
        }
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
            icon_order: self.icon_order,
            constrained: self.constrained,
            zoom: transform.scale,
            foreground: self.foreground,
            color: self.display.color,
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
}

impl BoneHandle {
    pub(super) fn gesture(self) -> CanvasGestureKind {
        match self {
            Self::Rotation => CanvasGestureKind::Rotate,
            Self::Joint => CanvasGestureKind::Move,
            Self::Length => CanvasGestureKind::BoneLength,
        }
    }

    pub(super) fn properties(self) -> &'static [PropertySpec] {
        match self {
            Self::Rotation => &[bone::ROTATION],
            Self::Joint => &[bone::X, bone::Y],
            Self::Length => &[bone::LENGTH],
        }
    }

    pub(super) fn channels(self) -> &'static [BoneChannel] {
        match self {
            Self::Rotation => &[BoneChannel::Rotation],
            Self::Joint => &[BoneChannel::X, BoneChannel::Y],
            Self::Length => &[],
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Rotation => "Rotation",
            Self::Joint => "X / Y",
            Self::Length => "Bone length",
        }
    }

    pub(super) fn baseline(self, bone: &CanvasBone) -> [f32; 2] {
        match self {
            Self::Rotation => [bone.local.rotation, 0.],
            Self::Joint => [bone.local.x, bone.local.y],
            Self::Length => [bone.length, 0.],
        }
    }
}

pub(super) struct BoneDrag {
    baseline: [f32; 2],
    press: ViewportPoint,
    moved: bool,
    motion: BonePointerMotion,
}

enum BonePointerMotion {
    Rotate(RotationDrag),
    Translate {
        transform: ViewportTransform,
        parent: Option<BoneWorld>,
        local_press: [f64; 2],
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

fn joint_point(
    transform: ViewportTransform,
    parent: Option<BoneWorld>,
    point: ViewportPoint,
) -> Option<[f64; 2]> {
    let point = model_point(transform, point);
    match parent {
        None => Some(point),
        Some(parent) => parent.authoring_point(point),
    }
}

impl BoneDrag {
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
        ensure!(!bone.constrained, "{name}: pose is driven by a constraint");
        let motion = match handle {
            BoneHandle::Rotation => BonePointerMotion::Rotate(RotationDrag::new(
                point, transform, bone, skeleton, model,
            )?),
            BoneHandle::Joint => {
                let parent = record.parent_id.as_ref().map(|id| skeleton.worlds[id]);
                let local_press = joint_point(transform, parent, point).ok_or_else(|| {
                    anyhow!("{name}: cannot translate in the displayed parent space")
                })?;
                BonePointerMotion::Translate {
                    transform,
                    parent,
                    local_press,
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

    pub(super) fn changes(&mut self, point: ViewportPoint) -> Result<[Option<f32>; 2]> {
        ensure!(
            point.x.is_finite() && point.y.is_finite(),
            "Invalid pointer position"
        );
        self.moved |= distance2(self.press, point) >= DRAG_THRESHOLD.powi(2);
        if !self.moved {
            return Ok([None, None]);
        }
        let values = match &mut self.motion {
            BonePointerMotion::Rotate(rotation) => [rotation.value(point)?, 0.],
            BonePointerMotion::Translate {
                transform,
                parent,
                local_press,
            } => {
                let local = joint_point(*transform, *parent, point)
                    .ok_or_else(|| anyhow!("Cannot translate in the displayed parent space"))?;
                std::array::from_fn(|axis| {
                    (f64::from(self.baseline[axis]) + local[axis] - local_press[axis]) as f32
                })
            }
            BonePointerMotion::Resize {
                axis,
                projection_scale,
            } => {
                let [dx, dy] = RotationDrag::direction(self.press, point);
                let delta = (dx * axis[0] + dy * axis[1])
                    / (*projection_scale * (axis[0] * axis[0] + axis[1] * axis[1]));
                let length = f64::from(self.baseline[0]) + delta;
                [
                    if self.baseline[0] < 0. {
                        length.min(0.)
                    } else {
                        length.max(0.)
                    } as f32,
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
    pub(super) fn joint_hit(&self, transform: ViewportTransform, point: ViewportPoint) -> bool {
        distance2(transform.to_viewport(self.origin), point) <= 7_f32.powi(2)
    }

    pub(super) fn length_handle(
        &self,
        transform: ViewportTransform,
        world: BoneWorld,
    ) -> Option<ViewportPoint> {
        let origin = transform.to_viewport(self.origin);
        let tip = transform.to_viewport(self.tip);
        if distance2(origin, tip) >= 14_f32.powi(2) {
            return Some(tip);
        }
        let [x, y] = world.x_axis;
        let norm = x.hypot(y);
        if norm <= 1e-10 {
            return None;
        }
        let d = f64::from(14. * self.length.signum());
        Some(ViewportPoint {
            x: origin.x + (d * x / norm) as f32,
            y: origin.y - (d * y / norm) as f32,
        })
    }
}
