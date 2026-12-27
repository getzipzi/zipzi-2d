use super::{evaluator::EvalContext, prepared::EvaluationLayout};
use crate::{
    evaluation::EvaluationModel,
    skeleton::{BoneLocal, BoneWorld},
    types::{Status, Vec2},
};
pub(super) use zipzi_eval::transform::TransformState;
use zipzi_eval::{shape::Branch, transform::Space, GeometryNode};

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
    state.branches.resize_with(worlds.len(), Default::default);
    let graph = &prepared.graph;
    let rig = doc.rig();
    for &node in graph.order() {
        match node {
            GeometryNode::Bone(i) => {
                let rig = rig.unwrap();
                let b = &rig.bones[i];
                let parent =
                    Space::resolve(graph.parent(node), worlds, state.branches, state.transforms);
                if graph.nearest_warp(i).is_some() {
                    worlds[i] = match parent.child(b, locals[i]) {
                        Ok(w) => w,
                        Err(e) => return e,
                    };
                }
                let w = worlds[i];
                let enabled = rig
                    .bone_part(&b.id)
                    .and_then(|id| prepared.part_slots.get(id))
                    .is_none_or(|&slot| state.enabled_parts[slot]);
                let domain = !state.exclusions.includes_shape(&b.id)
                    || prepared
                        .shape_tables(doc, &b.id, state.selections)
                        .all(|(columns, s)| columns.enabled(s));
                let branch = Branch::bone(b, locals[i], enabled, domain, w, parent.branch());
                state.branches[i] = branch;
                let out = &mut state.frame.bones[i];
                out.id.clone_from(&b.id);
                out.enabled = branch.enabled;
                out.appearance = branch.appearance;
                out.origin = w.origin;
                out.x_axis = w.x_axis;
                out.y_axis = w.y_axis;
                out.direction_scale = w.direction_scale;
            }
            GeometryNode::Warp(i) => {
                let id = &prepared.transforms[i];
                let t = doc.get_transform(id).unwrap();
                let mut next = std::mem::take(&mut state.transforms[i]);
                let parent =
                    Space::resolve(graph.parent(node), worlds, state.branches, state.transforms);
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
                out.inherited_scale = next.branch.scale;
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
