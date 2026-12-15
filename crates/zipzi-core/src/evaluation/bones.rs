use std::borrow::Cow;

use crate::{
    skeleton::{ik_bend_positive, BoneChannel, BoneLocal, BoneWorld},
    SceneTrack, Status,
};

use super::{prepared::EvaluationLayout, selection::Selection, EvaluationModel};

/// Constrained parent matrix for model authoring at the captured parameter values.
pub fn bone_world_at(
    doc: &impl EvaluationModel,
    id: &str,
    values: &super::PreviewValues,
) -> Result<Option<crate::skeleton::BoneWorld>, Status> {
    let Some(slot) = doc
        .rig()
        .and_then(|rig| rig.bones.iter().position(|b| b.id == id))
    else {
        return Ok(None);
    };
    Ok(Some(bone_worlds_at(doc, values)?[slot]))
}

/// Default bend of a two-bone IK chain in the authored pose at the given parameters.
pub fn two_bone_ik_bend_at(
    doc: &impl EvaluationModel,
    [root, end]: [&str; 2],
    values: &super::PreviewValues,
) -> Result<bool, Status> {
    let missing = |id: &str| Status::error("MISSING_BONE", format!("Missing bone {id}"));
    let rig = doc.rig().ok_or_else(|| missing(root))?;
    let index = |id: &str| {
        rig.bones
            .iter()
            .position(|bone| bone.id == id)
            .ok_or_else(|| missing(id))
    };
    let root = index(root)?;
    let end = index(end)?;
    let parent = rig.bones[root]
        .parent_id
        .as_deref()
        .map(index)
        .transpose()?;
    let worlds = bone_worlds_at(doc, values)?;
    Ok(ik_bend_positive(
        worlds[root].origin,
        worlds[end].origin,
        worlds[end].point([rig.bones[end].length.into(), 0.]),
        parent.map(|index| worlds[index]),
    ))
}

fn bone_worlds_at<'a>(
    doc: &'a impl EvaluationModel,
    values: &super::PreviewValues,
) -> Result<Cow<'a, [BoneWorld]>, Status> {
    let prepared = doc.prepared_evaluation().map_err(Clone::clone)?;
    let rig = prepared.rig.as_ref().expect("prepared bone parent");
    if prepared.layout.bone_selections.is_empty() {
        return Ok(Cow::Borrowed(rig.setup_worlds()));
    }
    let locals = sample_bone_base(doc, |id| values.get(id).copied())?;
    let worlds = rig.pose_worlds(crate::skeleton::RigPoseInput {
        locals: Some(&locals),
        ..Default::default()
    })?;
    Ok(Cow::Owned(worlds))
}

/// Parameters that a bone parent reads through its ancestry and setup constraints.
pub(crate) fn world_parameters(
    doc: &impl EvaluationModel,
    bone: usize,
) -> Result<Vec<String>, Status> {
    let prepared = doc.prepared_evaluation().map_err(Clone::clone)?;
    if prepared.layout.bone_selections.is_empty() {
        return Ok(vec![]);
    }
    let inputs = prepared
        .rig
        .as_ref()
        .expect("prepared bone parent")
        .setup_world_inputs(bone)?;
    let mut parameters = Vec::new();
    for &(bone, _, grid) in &prepared.layout.bone_selections {
        if inputs[bone] {
            parameters.extend(
                prepared.layout.selections[grid]
                    .iter()
                    .map(|axis| doc.parameter_order()[axis.parameter].clone()),
            );
        }
    }
    parameters.sort();
    parameters.dedup();
    Ok(parameters)
}

/// Sample the pre-constraint, pre-motion local poses in rig bone order.
/// Missing inputs use the parameter defaults, as in ordinary mesh and Warp evaluation.
pub fn sample_bone_base(
    doc: &impl EvaluationModel,
    values: impl Fn(&str) -> Option<f32>,
) -> Result<Vec<BoneLocal>, Status> {
    let mut locals = Vec::new();
    setup(doc, &mut locals);
    if locals.is_empty() || doc.scene_binding_order().is_empty() {
        return Ok(locals);
    }
    let prepared = doc.prepared_evaluation().map_err(Clone::clone)?;
    if prepared.layout.bone_selections.is_empty() {
        return Ok(locals);
    }
    let parameters = doc
        .parameter_order()
        .iter()
        .map(|id| {
            let parameter = doc.control_domain(id).unwrap();
            let value = values(id).unwrap_or(parameter.default_value);
            if !value.is_finite() {
                return Err(Status::error("NON_FINITE", id));
            }
            Ok(super::parameters::normalize(parameter, value).0)
        })
        .collect::<Result<Vec<_>, Status>>()?;
    let mut selections = std::collections::HashMap::new();
    for (bone, binding, slot) in &prepared.layout.bone_selections {
        let selection = selections.entry(*slot).or_insert_with(|| {
            let mut selected = Selection::default();
            super::selection::select_prepared_with(
                &prepared.layout.selections[*slot],
                &mut selected,
                |index| parameters[index],
            );
            selected
        });
        apply(doc, binding, selection, &mut locals[*bone]);
    }
    Ok(locals)
}

pub(super) fn apply_prepared(
    doc: &impl EvaluationModel,
    prepared: &EvaluationLayout,
    selections: &[Selection],
    locals: &mut Vec<BoneLocal>,
) {
    setup(doc, locals);
    for (bone, binding, slot) in &prepared.bone_selections {
        apply(doc, binding, &selections[*slot], &mut locals[*bone]);
    }
}

fn setup(doc: &impl EvaluationModel, locals: &mut Vec<BoneLocal>) {
    locals.clear();
    if let Some(rig) = doc.rig() {
        locals.extend(rig.bones.iter().map(|bone| bone.setup));
    }
}

fn apply(doc: &impl EvaluationModel, id: &str, selection: &Selection, local: &mut BoneLocal) {
    let SceneTrack::Bone { keyforms, .. } = &doc.get_scene_binding(id).unwrap().track else {
        unreachable!("prepared bone binding")
    };
    *local = blend_locals(
        selection
            .indices
            .iter()
            .zip(&selection.weights)
            .map(|(&index, &weight)| (keyforms[index].local, weight)),
    );
}

pub(crate) fn blend_locals(poses: impl IntoIterator<Item = (BoneLocal, f32)>) -> BoneLocal {
    let mut values = [0f64; BoneChannel::ALL.len()];
    for (pose, weight) in poses {
        for (channel, value) in BoneChannel::ALL.into_iter().zip(&mut values) {
            *value += f64::from(channel.value(pose)) * f64::from(weight);
        }
    }
    let mut local = BoneLocal::default();
    for (channel, value) in BoneChannel::ALL.into_iter().zip(values) {
        channel.set(&mut local, value as f32);
    }
    local
}
