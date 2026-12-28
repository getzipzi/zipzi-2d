use super::{evaluator::EvalContext, prepared::EvaluationLayout, EvaluatedBone};
use crate::{
    evaluation::EvaluationModel,
    skeleton::{BoneLocal, BoneWorld},
    types::{Status, Vec2},
};
pub(super) use zipzi_eval::transform::TransformState;
use zipzi_eval::{shape::Branch, transform::Space, GeometryNode};

#[inline]
fn publish(out: &mut EvaluatedBone, id: &String, w: &BoneWorld, branch: Branch) {
    // The caller owns the other frame buffer. Its slots may have been edited
    // or used by another document, even with the same number of bones.
    if out.id != *id {
        out.id.clone_from(id);
    }
    out.enabled = branch.enabled;
    out.appearance = branch.appearance;
    out.origin = w.origin;
    out.x_axis = w.x_axis;
    out.y_axis = w.y_axis;
    out.direction_scale = w.direction_scale;
}

#[allow(clippy::too_many_arguments)]
pub(super) fn evaluate(
    doc: &impl EvaluationModel,
    prepared: &EvaluationLayout,
    worlds: &mut [BoneWorld],
    locals: &[BoneLocal],
    skin_worlds: &[BoneWorld],
    bind_worlds: &[BoneWorld],
    mut capture: Option<(&str, &mut zipzi_eval::transform::WarpBindingPose)>,
    state: &mut EvalContext<'_>,
) -> Status {
    state
        .frame
        .deformers
        .resize_with(prepared.transforms.len(), Default::default);
    state
        .transforms
        .resize_with(prepared.transforms.len(), Default::default);
    state
        .frame
        .bones
        .resize_with(worlds.len(), Default::default);
    let graph = &prepared.graph;
    let rig = doc.rig();
    // Explicit poses and Motion can color a bone without any authored table.
    // Only skip the mixed hierarchy when this frame also has neutral colors.
    if prepared.bone_visibility.is_none() {
        let neutral = locals.iter().fold(true, |ok, local| {
            let a = local.appearance;
            ok & (a.opacity == 1.)
                & (a.multiply[0] == 1.)
                & (a.multiply[1] == 1.)
                & (a.multiply[2] == 1.)
                & (a.screen[0] == 0.)
                & (a.screen[1] == 0.)
                & (a.screen[2] == 0.)
        });
        if neutral {
            if let Some(rig) = rig {
                for ((out, b), w) in state.frame.bones.iter_mut().zip(&rig.bones).zip(worlds) {
                    publish(out, &b.id, w, Branch::default());
                }
            }
            return Status::ok();
        }
    }
    for &node in graph.order() {
        let branch = |i: usize| {
            let b = &state.frame.bones[i];
            Branch {
                enabled: b.enabled,
                appearance: b.appearance,
            }
        };
        match node {
            GeometryNode::Bone(i) => {
                let parent = Space::resolve(graph.parent(node), worlds, branch, state.transforms);
                let b = &rig.unwrap().bones[i];
                if graph.nearest_warp(i).is_some() {
                    worlds[i] = match parent.child(b, locals[i]) {
                        Ok(w) => w,
                        Err(e) => return e,
                    };
                }
                let (enabled, domain) =
                    prepared
                        .bone_visibility
                        .as_ref()
                        .map_or((true, true), |rows| {
                            let visibility = &rows[i];
                            let enabled =
                                visibility.part.is_none_or(|slot| state.enabled_parts[slot]);
                            let domain = visibility
                                .domains
                                .iter()
                                .all(|&slot| state.selections[slot].enabled)
                                || !state.exclusions.includes_shape(&b.id);
                            (enabled, domain)
                        });
                let branch =
                    Branch::bone(b, locals[i].appearance, enabled, domain, parent.branch());
                publish(&mut state.frame.bones[i], &b.id, &worlds[i], branch);
            }
            GeometryNode::Warp(i) => {
                let id = &prepared.transforms[i];
                let t = doc.get_transform(id).unwrap();
                let mut next = std::mem::take(&mut state.transforms[i]);
                let parent = Space::resolve(graph.parent(node), worlds, branch, state.transforms);
                let skin = prepared.warp_skins[i].as_ref().map(|plan| {
                    let data = t.warp_skinning.as_ref().unwrap();
                    plan.pose(
                        &data.binding,
                        &data.setup,
                        bind_worlds,
                        if skin_worlds.is_empty() {
                            worlds
                        } else {
                            skin_worlds
                        },
                        [None, None],
                        false,
                    )
                });
                let result = zipzi_eval::transform::evaluate(
                    t,
                    prepared.transform_parents[i]
                        .0
                        .is_none_or(|slot| state.enabled_parts[slot]),
                    parent,
                    skin,
                    capture
                        .as_mut()
                        .filter(|(target, _)| *target == id)
                        .map(|(_, out)| &mut **out),
                    prepared
                        .shape_tables(doc, id, state.selections)
                        .filter(|_| state.exclusions.includes_shape(id)),
                    [
                        state.scene.get(id),
                        state.motion_scene.and_then(|m| m.get(id)),
                    ]
                    .into_iter()
                    .flatten(),
                    prepared.deltas(doc, id).map(|(_, rows, slot)| (rows, slot)),
                    state.blend_selections,
                    state.points,
                    &mut next,
                );
                if let Err(e) = result {
                    return e;
                }
                let out = &mut state.frame.deformers[i];
                out.id.clone_from(id);
                out.enabled = next.branch.enabled;
                out.appearance = next.branch.appearance;
                out.inherited_scale = next.inherited_scale;
                out.points.clear();
                out.points.extend(
                    next.points
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|p| Vec2::new(p[0], p[1])),
                );
                state.transforms[i] = next;
            }
        }
    }
    Status::ok()
}
