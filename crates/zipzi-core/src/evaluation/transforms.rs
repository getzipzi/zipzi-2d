use crate::deformers::{
    rotation_parent_angle, rotation_points, rotation_points_in_place, warp_points,
    warp_points_in_place, PsmVec2,
};
use crate::evaluation::EvaluationModel;
use crate::function::MixMode;

use crate::geometry::validate_positions;
use crate::types::{Appearance, DeltaKeyforms, Status, Transform, TransformKind, Vec2};

use super::evaluator::EvalContext;
use super::prepared::EvaluationLayout;
use super::selection::{
    blend_appearance, blend_positions, default_selection, inherit_appearance, RuntimeRotationPose,
};
use super::types::parent_origin;

#[derive(Debug, Clone, Default)]
pub(super) struct TransformSource {
    kind: TransformKind,
    rows: usize,
    columns: usize,
    quad: bool,
    base_angle: f32,
}
impl From<&Transform> for TransformSource {
    fn from(t: &Transform) -> Self {
        Self {
            kind: t.kind(),
            rows: t.warp().map_or(0, |w| w.rows as usize),
            columns: t.warp().map_or(0, |w| w.columns as usize),
            quad: t.warp().is_some_and(|w| w.quad),
            base_angle: t.rotation().map_or(0.0, |r| r.base_angle),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct TransformState {
    pub(super) source: TransformSource,
    pub(super) pose: RuntimeRotationPose,
    pub(super) points: Vec<f32>,
    pub(super) appearance: Appearance,
    pub(super) inherited_scale: f32,
    pub(super) enabled: bool,
}

impl TransformState {
    pub(super) fn apply(&self, points: &mut [Vec2]) {
        if self.source.kind == TransformKind::Warp {
            warp_points_in_place(
                self.source.rows as i32,
                self.source.columns as i32,
                self.source.quad,
                &self.points,
                points,
            );
        } else {
            rotation_points_in_place(
                self.source.base_angle,
                self.pose.angle,
                self.pose.scale,
                PsmVec2::new(self.pose.origin.x, self.pose.origin.y),
                self.pose.reflect_x,
                self.pose.reflect_y,
                points,
            );
        }
    }

    pub(super) fn point(&self, p: PsmVec2) -> PsmVec2 {
        let input = [p.x, p.y];
        let mut output = [0.0f32; 2];
        if self.source.kind == TransformKind::Warp {
            warp_points(
                self.source.rows as i32,
                self.source.columns as i32,
                self.source.quad,
                &self.points,
                &input,
                &mut output,
                1,
            );
        } else {
            rotation_points(
                self.source.base_angle,
                self.pose.angle,
                self.pose.scale,
                PsmVec2::new(self.pose.origin.x, self.pose.origin.y),
                self.pose.reflect_x,
                self.pose.reflect_y,
                &input,
                &mut output,
                1,
            );
        }
        PsmVec2::new(output[0], output[1])
    }
}

pub(super) fn evaluate(
    doc: &impl EvaluationModel,
    prepared: &EvaluationLayout,
    bone_worlds: &[crate::skeleton::BoneWorld],
    state: &mut EvalContext<'_>,
) -> crate::types::Status {
    state
        .frame
        .deformers
        .resize_with(prepared.transforms.len(), Default::default);
    state
        .transforms
        .resize_with(prepared.transforms.len(), TransformState::default);
    for (transform_slot, id) in prepared.transforms.iter().enumerate() {
        let t = doc.get_transform(id).unwrap();
        let (part_slot, parent) = prepared.transform_parents[transform_slot];
        let mut transform_state = std::mem::take(&mut state.transforms[transform_slot]);
        transform_state.points.clear();
        transform_state = TransformState {
            source: t.into(),
            pose: t.rotation().map(|r| r.pose).unwrap_or_default().into(),
            points: transform_state.points,
            appearance: t.appearance,
            inherited_scale: 1.0,
            enabled: t.enabled && part_slot.is_none_or(|slot| state.enabled_parts[slot]),
        };
        state.points.clear();
        if let Some(w) = t.warp() {
            state.points.extend_from_slice(&w.points);
        }
        let b = doc
            .scene_samples(id)
            .filter(|_| state.exclusions.includes_shape(id));
        let selection = prepared
            .scene_selections
            .get(id)
            .filter(|_| b.is_some())
            .map(|&slot| &state.selections[slot]);

        if let Some(sel) = selection {
            transform_state.enabled &= sel.enabled;
        }
        if let Some(parent) = parent.transform() {
            transform_state.enabled &= state.transforms[parent].enabled;
        }

        if transform_state.enabled || state.include_hidden_geometry {
            if let Some(b_ref) = b {
                let sel = selection.as_ref().unwrap();
                transform_state.appearance = blend_appearance(sel, |i| b_ref.sample(i).appearance);
                if t.kind() == TransformKind::Rotation {
                    transform_state.pose = RuntimeRotationPose::default();
                    transform_state.pose.scale = 0.0;
                    let first = b_ref.sample(sel.indices[0]).rotation;
                    transform_state.pose.reflect_x = first.reflect_x;
                    transform_state.pose.reflect_y = first.reflect_y;
                    for k in 0..sel.indices.len() {
                        let p = b_ref.sample(sel.indices[k]).rotation;
                        let origin = match parent_origin(doc, t.parent(), p.origin) {
                            Ok(orig) => orig,
                            Err(s) => return s,
                        };
                        let w = sel.weights[k];
                        transform_state.pose.origin.x += origin.x * w;
                        transform_state.pose.origin.y += origin.y * w;
                        transform_state.pose.angle += p.angle * w;
                        transform_state.pose.scale += p.scale * w;
                    }
                }
            }
            if t.kind() == TransformKind::Warp {
                let sel_ref = selection.unwrap_or(default_selection());
                let blended = blend_positions(
                    sel_ref,
                    |i| {
                        if let Some(b_ref) = b {
                            b_ref.sample(i).positions
                        } else {
                            &t.warp().unwrap().points
                        }
                    },
                    state.points,
                );
                match blended {
                    Ok(()) => (),
                    Err(s) => return s,
                }
            } else if b.is_none() {
                let origin = match parent_origin(doc, t.parent(), t.rotation().unwrap().pose.origin)
                {
                    Ok(orig) => orig,
                    Err(s) => return s,
                };
                transform_state.pose.origin = origin;
            }

            for change in [
                state.scene.get(id),
                state.motion_scene.and_then(|m| m.get(id)),
            ]
            .into_iter()
            .flatten()
            {
                if !change.warp.is_empty() {
                    if change.warp.len() != state.points.len() {
                        return Status::error("INCOMPATIBLE_WARP_LAYOUT", id);
                    }
                    for (p, delta) in state.points.iter_mut().zip(&change.warp) {
                        p.x = MixMode::Additive.apply(p.x, delta.x, 1.);
                        p.y = MixMode::Additive.apply(p.y, delta.y, 1.);
                    }
                }
                for (channel, delta) in crate::document::MeshAppearanceChannel::ALL
                    .into_iter()
                    .zip(change.appearance)
                {
                    if delta != 0. {
                        let v = channel.get(transform_state.appearance);
                        channel.set(
                            &mut transform_state.appearance,
                            MixMode::Additive.apply(v, delta, 1.).clamp(0., 1.),
                        );
                    }
                }
                if t.kind() == TransformKind::Rotation {
                    let p = &mut transform_state.pose;
                    p.origin.x = MixMode::Additive.apply(p.origin.x, change.origin[0], 1.);
                    p.origin.y = MixMode::Additive.apply(p.origin.y, change.origin[1], 1.);
                    p.angle = MixMode::Additive
                        .apply(p.angle, change.angle, 1.)
                        .clamp(-3600., 3600.);
                    let (min, max) = t.rotation_scale_bounds();
                    p.scale = MixMode::Multiply
                        .apply(p.scale, change.scale, 1.)
                        .clamp(min, max);
                    if let Some(x) = change.reflect_x {
                        p.reflect_x = x;
                    }
                    if let Some(y) = change.reflect_y {
                        p.reflect_y = y;
                    }
                }
            }

            let mut bs_list = prepared.deltas(doc, id).peekable();
            if bs_list.peek().is_some() {
                for (_, rows, slot) in bs_list {
                    match (rows, t.kind()) {
                        (DeltaKeyforms::Warp(ref forms), TransformKind::Warp) => {
                            let selection = state.blend_selections[slot].as_slice();
                            for &(kf_idx, eff_w) in selection {
                                if kf_idx < forms.len() {
                                    let f = &forms[kf_idx];
                                    for (p, dp) in state.points.iter_mut().zip(&f.points) {
                                        p.x = MixMode::Additive.apply(p.x, dp.x, eff_w);
                                        p.y = MixMode::Additive.apply(p.y, dp.y, eff_w);
                                    }
                                    if let Some(d_op) = f.opacity {
                                        transform_state.appearance.opacity = MixMode::Additive
                                            .apply(transform_state.appearance.opacity, d_op, eff_w);
                                    }
                                    if let Some(d_mul) = f.multiply {
                                        for (channel, delta) in transform_state
                                            .appearance
                                            .multiply
                                            .iter_mut()
                                            .zip(d_mul)
                                        {
                                            *channel =
                                                MixMode::Additive.apply(*channel, delta, eff_w);
                                        }
                                    }
                                    if let Some(d_scr) = f.screen {
                                        for (channel, delta) in
                                            transform_state.appearance.screen.iter_mut().zip(d_scr)
                                        {
                                            *channel =
                                                MixMode::Additive.apply(*channel, delta, eff_w);
                                        }
                                    }
                                }
                            }
                        }
                        (DeltaKeyforms::Rotation(ref forms), TransformKind::Rotation) => {
                            let selection = state.blend_selections[slot].as_slice();
                            for &(kf_idx, eff_w) in selection {
                                if kf_idx < forms.len() {
                                    let f = &forms[kf_idx];
                                    if let Some(d_orig) = f.origin {
                                        transform_state.pose.origin.x = MixMode::Additive.apply(
                                            transform_state.pose.origin.x,
                                            d_orig.x,
                                            eff_w,
                                        );
                                        transform_state.pose.origin.y = MixMode::Additive.apply(
                                            transform_state.pose.origin.y,
                                            d_orig.y,
                                            eff_w,
                                        );
                                    }
                                    if let Some(d_ang) = f.angle {
                                        transform_state.pose.angle = MixMode::Additive.apply(
                                            transform_state.pose.angle,
                                            d_ang,
                                            eff_w,
                                        );
                                    }
                                    if let Some(d_scale) = f.scale {
                                        transform_state.pose.scale = MixMode::Additive.apply(
                                            transform_state.pose.scale,
                                            d_scale,
                                            eff_w,
                                        );
                                    }
                                    if let Some(d_op) = f.opacity {
                                        transform_state.appearance.opacity = MixMode::Additive
                                            .apply(transform_state.appearance.opacity, d_op, eff_w);
                                    }
                                    if let Some(d_mul) = f.multiply {
                                        for (channel, delta) in transform_state
                                            .appearance
                                            .multiply
                                            .iter_mut()
                                            .zip(d_mul)
                                        {
                                            *channel =
                                                MixMode::Additive.apply(*channel, delta, eff_w);
                                        }
                                    }
                                    if let Some(d_scr) = f.screen {
                                        for (channel, delta) in
                                            transform_state.appearance.screen.iter_mut().zip(d_scr)
                                        {
                                            *channel =
                                                MixMode::Additive.apply(*channel, delta, eff_w);
                                        }
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }

                if t.kind() == TransformKind::Rotation {
                    transform_state.pose.angle = transform_state.pose.angle.clamp(-3600.0, 3600.0);
                    let (minimum, maximum) = t.rotation_scale_bounds();
                    transform_state.pose.scale = transform_state.pose.scale.clamp(minimum, maximum);
                }
                transform_state.appearance.opacity =
                    transform_state.appearance.opacity.clamp(0.0, 1.0);
                for c in 0..3 {
                    transform_state.appearance.multiply[c] =
                        transform_state.appearance.multiply[c].clamp(0.0, 1.0);
                    transform_state.appearance.screen[c] =
                        transform_state.appearance.screen[c].clamp(0.0, 1.0);
                }
            }

            transform_state.inherited_scale = if t.kind() == TransformKind::Rotation {
                transform_state.pose.scale
            } else {
                1.0
            };

            if let super::prepared::SpaceParent::Bone(slot) = parent {
                bone_worlds[slot].apply_points(state.points);
            }
            if let Some(parent) = parent.transform() {
                let parent = &state.transforms[parent];
                inherit_appearance(&mut transform_state.appearance, &parent.appearance);
                if t.kind() == TransformKind::Warp {
                    parent.apply(state.points);
                    transform_state.inherited_scale = parent.inherited_scale;
                } else {
                    let mut origin =
                        PsmVec2::new(transform_state.pose.origin.x, transform_state.pose.origin.y);
                    let adj = if parent.source.kind == TransformKind::Rotation {
                        // A rotation is affine: derive its direction without its
                        // translation. Subtracting nearby large world points
                        // loses precision, especially after importing small scales.
                        let mut zero = PsmVec2::default();
                        let adj = rotation_parent_angle(
                            true,
                            |point| {
                                let input = [point.x, point.y];
                                let mut output = [0.; 2];
                                rotation_points(
                                    parent.source.base_angle,
                                    parent.pose.angle,
                                    parent.pose.scale,
                                    PsmVec2::default(),
                                    parent.pose.reflect_x,
                                    parent.pose.reflect_y,
                                    &input,
                                    &mut output,
                                    1,
                                );
                                PsmVec2::new(output[0], output[1])
                            },
                            &mut zero,
                        );
                        origin = parent.point(origin);
                        adj
                    } else {
                        rotation_parent_angle(false, |point| parent.point(point), &mut origin)
                    };
                    transform_state.pose.angle += adj;
                    transform_state.pose.origin = Vec2::new(origin.x, origin.y);
                    transform_state.pose.scale *= parent.inherited_scale;
                    transform_state.inherited_scale = transform_state.pose.scale;
                }
            }

            transform_state.points.reserve(state.points.len() * 2);
            for p in state.points.iter() {
                transform_state.points.push(p.x);
                transform_state.points.push(p.y);
            }
            let s = validate_positions(state.points);
            if !s.is_ok() {
                return Status::error(s.code, format!("{}.evaluated_points", id));
            }
        }
        let deformer = &mut state.frame.deformers[transform_slot];
        deformer.id.clone_from(id);
        deformer.enabled = transform_state.enabled;
        deformer.points.clear();
        deformer.rotation_axis = None;
        deformer.rotation_basis = None;
        if t.kind() == TransformKind::Warp {
            deformer.points.extend(
                transform_state
                    .points
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| Vec2::new(p[0], p[1])),
            );
        } else {
            deformer.points.extend_from_slice(&[
                Vec2::new(0., 0.),
                Vec2::new(1., 0.),
                Vec2::new(0., 1.),
            ]);
            transform_state.apply(&mut deformer.points);
            let mut axis = [0.; 2];
            rotation_points(
                transform_state.source.base_angle,
                transform_state.pose.angle,
                1.,
                PsmVec2::default(),
                transform_state.pose.reflect_x,
                transform_state.pose.reflect_y,
                &[1., 0.],
                &mut axis,
                1,
            );
            deformer.rotation_axis = Some(Vec2::new(axis[0], axis[1]));
            let mut basis = [0.; 4];
            rotation_points(
                transform_state.source.base_angle,
                transform_state.pose.angle,
                transform_state.pose.scale,
                PsmVec2::default(),
                transform_state.pose.reflect_x,
                transform_state.pose.reflect_y,
                &[1., 0., 0., 1.],
                &mut basis,
                2,
            );
            deformer.rotation_basis =
                Some([Vec2::new(basis[0], basis[1]), Vec2::new(basis[2], basis[3])]);
        }
        state.transforms[transform_slot] = transform_state;
    }
    Status::ok()
}
