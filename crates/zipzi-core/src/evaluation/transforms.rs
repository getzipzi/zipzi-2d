use super::{evaluator::EvalContext, prepared::EvaluationLayout};
use crate::{
    deformers::{rotation_points, PsmVec2},
    evaluation::EvaluationModel,
    types::{Status, TransformKind, Vec2},
};
pub(super) use zipzi_eval::transform::TransformState;
pub(super) fn evaluate(
    doc: &impl EvaluationModel,
    prepared: &EvaluationLayout,
    bone_worlds: &[crate::skeleton::BoneWorld],
    skin_worlds: &[crate::skeleton::BoneWorld],
    bind_worlds: &[crate::skeleton::BoneWorld],
    mut capture: Option<(&str, &mut zipzi_eval::transform::WarpBindingPose)>,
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
        let rows = doc
            .scene_samples(id)
            .filter(|_| state.exclusions.includes_shape(id));
        let selection = prepared
            .scene_selections
            .get(id)
            .filter(|_| rows.is_some())
            .map(|&slot| &state.selections[slot]);
        let result = zipzi_eval::transform::evaluate(
            t,
            part_slot.is_none_or(|slot| state.enabled_parts[slot]),
            parent.transform().map(|slot| &state.transforms[slot]),
            if let super::prepared::SpaceParent::Bone(slot) = parent {
                Some(&bone_worlds[slot])
            } else {
                None
            },
            prepared.warp_skins[transform_slot].as_ref().map(|plan| {
                let skin = t.warp_skinning.as_ref().unwrap();
                plan.pose(
                    &skin.binding,
                    &skin.setup,
                    bind_worlds,
                    skin_worlds,
                    [None, None],
                    false,
                )
            }),
            capture
                .as_mut()
                .filter(|(target, _)| *target == id)
                .map(|(_, out)| &mut **out),
            rows,
            selection,
            [
                state.scene.get(id),
                state.motion_scene.and_then(|m| m.get(id)),
            ]
            .into_iter()
            .flatten(),
            prepared.deltas(doc, id).map(|(_, rows, slot)| (rows, slot)),
            state.blend_selections,
            state.include_hidden_geometry,
            state.points,
            &mut transform_state,
        );
        if !result.is_ok() {
            return result;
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
