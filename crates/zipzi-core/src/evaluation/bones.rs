use crate::preview::CharacterExclusions;
use std::borrow::Cow;

use crate::{
    skeleton::{ik_bend_positive, BoneLocal, BoneWorld},
    SceneSamples, Status,
};

use super::{prepared::EvaluationLayout, selection::Selection, EvaluationModel};

fn solver_parameters(doc: &impl EvaluationModel) -> impl Iterator<Item = &String> {
    use crate::skeleton::{ConstraintKind, SolverSource};
    doc.rig()
        .into_iter()
        .flat_map(|rig| &rig.constraints)
        .filter_map(|step| match &step.kind {
            ConstraintKind::Function { inputs, .. } => Some(inputs.values()),
            _ => None,
        })
        .flatten()
        .filter_map(|source| match source {
            SolverSource::Parameter { parameter } => Some(parameter),
            _ => None,
        })
}

fn character_input(a: &crate::function::Application) -> bool {
    crate::function::constraint_input(a).is_some()
        || a.slot_color().is_some()
        || a.target.selection().is_some()
}

fn has_character_inputs(doc: &impl EvaluationModel) -> bool {
    solver_parameters(doc).next().is_some()
        || doc.character_calls().is_some_and(|state| {
            state
                .function_applications(crate::function::CHARACTER_INSTANCE)
                .any(character_input)
        })
}

/// Sample only the pure sources, leaving channel precedence, activation and
/// consumption of pending Slider writes to the ordered solver.
pub fn sample_character_inputs(
    doc: &impl EvaluationModel,
    value: impl Fn(&str) -> Option<f32>,
    controls: Option<&crate::function::ControlFrame>,
) -> Result<Option<crate::skeleton::CharacterInputs>, Status> {
    if !has_character_inputs(doc) {
        return Ok(None);
    }
    let mut args = crate::function::Arguments::new();
    for id in doc.parameter_order() {
        let domain = doc.control_domain(id).unwrap();
        let v = value(id).unwrap_or(domain.default_value);
        if !v.is_finite() {
            return Err(Status::error("NON_FINITE", id));
        }
        args.insert(id.clone(), super::parameters::normalize(domain, v).0);
    }
    let resolved;
    let controls = match (controls, super::parameters::control_program(doc)) {
        (None, Some(p)) => {
            resolved = p.apply_controls(&mut args)?;
            Some(&resolved)
        }
        _ => controls,
    };
    resolve_character_inputs(doc, &args, controls, &Default::default(), None)
}

pub(super) fn character_inputs(
    doc: &impl EvaluationModel,
    values: impl Iterator<Item = f32>,
    controls: Option<&crate::function::ControlFrame>,
    exclusions: &CharacterExclusions,
    trace: Option<&mut crate::skeleton::RigFunctionTrace>,
) -> Result<Option<crate::skeleton::CharacterInputs>, Status> {
    if !has_character_inputs(doc) {
        return Ok(None);
    }
    let args = doc.parameter_order().iter().cloned().zip(values).collect();
    resolve_character_inputs(doc, &args, controls, exclusions, trace)
}

fn resolve_character_inputs(
    doc: &impl EvaluationModel,
    args: &crate::function::Arguments,
    controls: Option<&crate::function::ControlFrame>,
    exclusions: &CharacterExclusions,
    mut trace: Option<&mut crate::skeleton::RigFunctionTrace>,
) -> Result<Option<crate::skeleton::CharacterInputs>, Status> {
    use crate::function::{constraint_input, CHARACTER_INSTANCE};
    let mut inputs = crate::skeleton::CharacterInputs::default();
    for parameter in solver_parameters(doc) {
        if let Some(value) = args.get(parameter) {
            inputs.parameters.insert(parameter.clone(), *value);
        }
    }
    let Some(state) = doc.character_calls() else {
        return Ok(Some(inputs));
    };
    for (app, sample) in
        state.sample_calls_with_controls(CHARACTER_INSTANCE, args, controls, |app| {
            character_input(app) && exclusions.includes(app)
        })?
    {
        if let Some((id, channel)) = app.slot_color() {
            let Some(value) = sample.scalar() else {
                continue;
            };
            if !crate::function::Unit::Weight.accepts(value) {
                return Err(Status::error("INVALID_SLOT_COLOR", id));
            }
            let slot = state
                .slot(id)
                .ok_or_else(|| Status::error("MISSING_SLOT", id))?;
            let inputs = inputs.slot_colors.entry(id.into()).or_insert_with(|| {
                crate::skeleton::SlotInputs {
                    light: slot.color,
                    dark: slot.dark_color.unwrap_or_default(),
                    components: [None; 7],
                }
            });
            inputs.components[channel as usize] = Some(value);
            if let Some(t) = trace.as_deref_mut() {
                t.slot_colors.push(crate::skeleton::SlotColorWrite {
                    application: app.id.clone(),
                    slot: id.into(),
                    channel,
                    setup: channel.setup_value(slot),
                    value,
                    motion_weight: 0.,
                });
            }
            continue;
        }
        let Some((target, ch)) = constraint_input(app) else {
            use crate::function::{FunctionDef, SampleValue, StepTarget, Timeline};
            let property = app.target.selection().unwrap();
            if !matches!(sample.value, SampleValue::Timeline { .. }) {
                use crate::function::{StepTarget as T, StepTrack, StepValue as V};
                use crate::skeleton::{DiscretePosition, DiscreteValue as D, DiscreteWrite};
                if sample.value == SampleValue::Inactive {
                    continue;
                }
                let Some(FunctionDef::Steps(track)) = state.function_definition(&sample.definition)
                else {
                    return Err(Status::error("MISSING_STEP_TRACK", &app.id));
                };
                let x = sample.arguments[StepTrack::INPUT];
                let Some(key) = track.sample(x) else { continue };
                let value = match (property, &key.value) {
                    (T::Attachment { slot }, V::Attachment { placeholder_id }) => {
                        inputs.slots.insert(slot.clone(), placeholder_id.clone());
                        D::Attachment {
                            placeholder_id: placeholder_id.clone(),
                        }
                    }
                    (T::Sequence { mesh }, V::Sequence { frame }) => {
                        inputs.sequences.insert(mesh.clone(), *frame);
                        D::Sequence { frame: *frame }
                    }
                    (T::MeshOrder { mesh }, V::Order { value }) => {
                        inputs.mesh_order.insert(mesh.clone(), *value);
                        D::MeshOrder { value: *value }
                    }
                    (T::SlotOrder { slot }, V::Order { value }) => {
                        inputs.slot_order.insert(slot.clone(), *value);
                        D::SlotOrder { value: *value }
                    }
                    _ => return Err(Status::error("INVALID_STEP_TARGET", property.object())),
                };
                if let Some(t) = trace.as_deref_mut() {
                    t.discrete.push(DiscreteWrite {
                        application: app.id.clone(),
                        target: property.object().into(),
                        key: key.id.clone(),
                        position: DiscretePosition::Parameter {
                            coordinate: x,
                            key_coordinate: key.coordinate,
                        },
                        value,
                        overridden: false,
                    });
                }
                continue;
            }
            let SampleValue::Timeline { seconds } = sample.value else {
                continue;
            };
            let body = state
                .function_program()
                .and_then(|p| p.definition(&sample.definition));
            match (property, body) {
                (
                    StepTarget::Attachment { slot },
                    Some(FunctionDef::Timeline(Timeline::Attachment(keys))),
                ) => {
                    if let Some(i) = keys.partition_point(|k| k.time <= seconds).checked_sub(1) {
                        if let Some(t) = trace.as_deref_mut() {
                            t.discrete.push(crate::skeleton::DiscreteWrite::attachment(
                                &app.id, slot, seconds, &keys[i],
                            ));
                        }
                        inputs
                            .slots
                            .insert(slot.clone(), keys[i].placeholder_id.clone());
                    }
                }
                (
                    StepTarget::Sequence { mesh: attachment },
                    Some(FunctionDef::Timeline(Timeline::Sequence(keys))),
                ) => {
                    let (source, table) = state.sequence_source(attachment)?;
                    if let Some(frame) =
                        crate::curve::sequence_frame(table.frames.len(), keys, seconds)
                    {
                        if let Some(t) = trace.as_deref_mut() {
                            t.discrete.push(crate::skeleton::DiscreteWrite::sequence(
                                &app.id, source, seconds, keys, frame,
                            ));
                        }
                        inputs.sequences.insert(source.to_owned(), frame);
                    }
                }
                _ => return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &app.id)),
            }
            continue;
        };
        if let Some(t) = trace.as_deref_mut() {
            let unit = state
                .skeletal_constraint(target)
                .and_then(|c| crate::function::constraint_input_unit(c, ch))
                .ok_or_else(|| Status::error("INVALID_CONSTRAINT_INPUT", target))?;
            t.candidates.push(crate::skeleton::ConstraintCandidate {
                application: app.id.clone(),
                constraint: target.to_owned(),
                channel: ch,
                unit,
                value: sample.scalar(),
            });
        }
        if let Some(v) = sample.scalar() {
            if !crate::function::check_constraint_value(ch, v) {
                return Err(Status::error("INVALID_CONSTRAINT_INPUT", target));
            }
            inputs
                .channels
                .entry(target.to_owned())
                .or_default()
                .insert(ch, v);
        }
    }
    Ok((!inputs.channels.is_empty()
        || !inputs.parameters.is_empty()
        || !inputs.slot_colors.is_empty()
        || !inputs.slot_order.is_empty()
        || !inputs.mesh_order.is_empty()
        || !inputs.slots.is_empty()
        || !inputs.sequences.is_empty())
    .then_some(inputs))
}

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
    let prepared = doc.prepared_evaluation().map_err(Clone::clone)?;
    let root = prepared.layout.graph.require_early("IK", root)?;
    let end = prepared.layout.graph.require_early("IK", end)?;
    let parent = rig.bones[root].parent_bone().map(index).transpose()?;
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
    if prepared.layout.graph.early().len() != rig.bone_tree().setup().len()
        || doc
            .rig()
            .unwrap()
            .bones
            .iter()
            .any(|b| prepared.layout.deltas(doc, &b.id).next().is_some())
    {
        let mut pose = super::EvaluatedRigPose::default();
        super::FrameEvaluator::default()
            .evaluate_rig_with_pose(
                doc,
                values,
                Default::default(),
                &mut Default::default(),
                &mut pose,
            )
            .into_result()?;
        return Ok(Cow::Owned(pose.worlds));
    }
    if rig.surfaces.is_empty()
        && prepared.layout.bone_selections.is_empty()
        && !doc.has_character_bone_calls()
        && !has_character_inputs(doc)
    {
        return Ok(Cow::Borrowed(rig.setup_worlds()));
    }
    let locals = sample_bone_base(doc, |id| values.get(id).copied())?;
    let drivers = sample_character_inputs(doc, |id| values.get(id).copied(), None)?;
    let worlds = rig.pose_worlds(crate::skeleton::RigPoseInput {
        character_inputs: drivers.as_ref(),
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
    use zipzi_eval::GeometryNode::{Bone, Warp};
    let layout = &prepared.layout;
    let rig = doc.rig().expect("prepared bone parent");
    let solver = prepared.rig.as_ref().expect("prepared bone parent");
    let mut visited = std::collections::HashSet::new();
    let mut pending = vec![Bone(bone)];
    let mut targets = std::collections::HashSet::new();
    // Each early component contributes the solver inputs of its highest
    // requested output. Late components follow their actual parent edges.
    let mut early = vec![false; rig.bones.len()];
    while let Some(node) = pending.pop() {
        if !visited.insert(node) {
            continue;
        }
        if let Some(parent) = layout.graph.parent(node) {
            pending.push(parent);
        }
        match node {
            Bone(i) => {
                let b = &rig.bones[i];
                targets.insert(b.id.as_str());
                if let Some(a) = &b.surface_anchor {
                    pending.push(match &a.source {
                        crate::SpaceParentId::Bone(id) => Bone(layout.bone_slots[id]),
                        crate::SpaceParentId::Warp(id) => Warp(layout.graph.warp_indices()[id]),
                    });
                }
                if layout.graph.nearest_warp(i).is_none() && !early[i] {
                    for (input, needed) in solver.setup_world_inputs(i)?.into_iter().enumerate() {
                        if needed && !early[input] {
                            early[input] = true;
                            pending.push(Bone(input));
                        }
                    }
                }
            }
            Warp(i) => {
                let id = &layout.transforms[i];
                targets.insert(id.as_str());
                if let Some(skin) = &layout.warp_skins[i] {
                    pending.extend(skin.bone_indices().map(Bone));
                }
            }
        }
    }
    let mut parameters = Vec::new();
    for &id in &targets {
        for (_, grid) in layout.shape_selections.get(id).into_iter().flatten() {
            parameters.extend(
                layout.selections[*grid]
                    .iter()
                    .map(|axis| doc.parameter_order()[axis.parameter].clone()),
            );
        }
    }
    for key in doc.blend_binding_order() {
        let Some(b) = doc
            .get_blend_binding(key)
            .filter(|b| targets.contains(b.target_id.as_str()) && doc.blend_binding_active(b))
        else {
            continue;
        };
        parameters.push(
            doc.get_blend_key_table(&b.key_table_id)
                .unwrap()
                .parameter_id
                .clone(),
        );
        parameters.extend(
            b.constraint_ids
                .iter()
                .map(|id| doc.get_blend_constraint(id).unwrap().parameter_id.clone()),
        );
    }
    // Solver functions and nested remaps may read a control indirectly.
    let direct = doc.character_calls().is_some_and(|state| {
        state
            .function_applications(crate::function::CHARACTER_INSTANCE)
            .any(|app| {
                app.bone_channel()
                    .is_some_and(|(id, _)| targets.contains(id))
            })
    });
    if has_character_inputs(doc)
        || direct
        || (!parameters.is_empty() && super::parameters::control_program(doc).is_some())
    {
        return Ok(doc.parameter_order().to_vec());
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
    sample_bone_base_with_controls(doc, values, None)
}

/// A playback snapshot carries its pre-physics calls. Direct authoring
/// inputs still need the parameter pass before the bone selections.
pub fn sample_bone_base_with_controls(
    doc: &impl EvaluationModel,
    values: impl Fn(&str) -> Option<f32>,
    controls: Option<&crate::function::ControlFrame>,
) -> Result<Vec<BoneLocal>, Status> {
    sample_bone_base_observed(doc, values, controls, None)
}

/// Ordered writes to the pre-motion local pose. Observers consume the original
/// samples, including values that a later motion or constraint can replace.
pub type BoneObserver<'a> = &'a mut dyn FnMut(&str, f32, f32, f32, f32);

pub fn sample_bone_base_observed(
    doc: &impl EvaluationModel,
    values: impl Fn(&str) -> Option<f32>,
    controls: Option<&crate::function::ControlFrame>,
    observer: Option<BoneObserver<'_>>,
) -> Result<Vec<BoneLocal>, Status> {
    sample_preview_bone_base(doc, values, controls, &Default::default(), observer)
}

/// Sample the pre-motion pose used for character preview and viewport edits.
pub fn sample_preview_bone_base(
    doc: &impl EvaluationModel,
    values: impl Fn(&str) -> Option<f32>,
    controls: Option<&crate::function::ControlFrame>,
    exclusions: &CharacterExclusions,
    observer: Option<BoneObserver<'_>>,
) -> Result<Vec<BoneLocal>, Status> {
    if let Some(frame) = controls {
        frame.validate(
            doc.character_calls()
                .and_then(|state| state.function_program()),
        )?;
    }
    let mut locals = Vec::new();
    setup(doc, &mut locals);
    if locals.is_empty()
        || (doc.scene_binding_order().is_empty() && !doc.has_character_bone_calls())
    {
        return Ok(locals);
    }
    let prepared = doc.prepared_evaluation().map_err(Clone::clone)?;
    let surfaces = prepared
        .rig
        .as_ref()
        .map(|r| &r.surfaces)
        .filter(|s| !s.is_empty());
    if surfaces.is_none()
        && prepared.layout.bone_selections.is_empty()
        && !doc.has_character_bone_calls()
    {
        return Ok(locals);
    }
    let mut parameters = doc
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
    let resolved;
    let controls = if let Some(frame) = controls {
        Some(frame)
    } else if let Some(program) = super::parameters::control_program(doc) {
        let mut args = doc
            .parameter_order()
            .iter()
            .cloned()
            .zip(parameters.iter().copied())
            .collect();
        resolved = program.apply_preview_controls(&mut args, exclusions)?;
        for (p, id) in parameters.iter_mut().zip(doc.parameter_order()) {
            *p = args[id];
        }
        Some(&resolved)
    } else {
        None
    };
    let mut selections = vec![Selection::default(); prepared.layout.selections.len()];
    for (slot, selected) in selections.iter_mut().enumerate() {
        super::selection::select_prepared_with(&prepared.layout.selections[slot], selected, |i| {
            parameters[i]
        });
    }
    apply_prepared(doc, &prepared.layout, &selections, &mut locals, exclusions)?;
    if let Some(surfaces) = surfaces {
        surfaces.apply(
            doc.rig().unwrap(),
            &mut locals,
            |id| doc.get_transform(id),
            |id| {
                let include = exclusions.includes_shape(id);
                prepared
                    .layout
                    .shape_tables(doc, id, &selections)
                    .filter(move |_| include)
            },
        )?;
    }
    apply_calls(
        doc,
        parameters.into_iter(),
        &mut locals,
        controls,
        exclusions,
        observer,
    )?;
    Ok(locals)
}

pub(super) fn is_bone_application(a: &crate::function::Application) -> bool {
    a.bone_channel().is_some()
}

/// Parameter-driven bone channels are offsets on the authored local pose.
/// A call samples no solver state; constraints run once after composition.
pub(super) fn apply_calls(
    doc: &impl EvaluationModel,
    values: impl Iterator<Item = f32>,
    locals: &mut [BoneLocal],
    controls: Option<&crate::function::ControlFrame>,
    exclusions: &CharacterExclusions,
    observer: Option<BoneObserver<'_>>,
) -> Result<(), Status> {
    use crate::function::CHARACTER_INSTANCE;
    if !doc.has_character_bone_calls() {
        return Ok(());
    }
    let Some(state) = doc.character_calls() else {
        return Ok(());
    };
    let inputs = doc.parameter_order().iter().cloned().zip(values).collect();
    apply_bone_outputs(
        doc,
        locals,
        state.function_program(),
        state
            .function_program()
            .ok_or_else(|| Status::error("MISSING_FUNCTION_PROGRAM", CHARACTER_INSTANCE))?
            .sample_bone_applications(
                &inputs,
                state
                    .function_applications(CHARACTER_INSTANCE)
                    .filter(|a| is_bone_application(a) && exclusions.includes(a))
                    .collect(),
                controls,
            )?,
        observer,
    )
}

/// Preview only the explicitly bound bone outputs of an unregistered template.
/// A standalone definition has no motion clock or caller pose.
pub fn sample_template_bones(
    doc: &crate::state::DocumentState,
    definition: &str,
    inputs: &crate::function::Arguments,
) -> Result<Vec<BoneLocal>, Status> {
    let template = doc
        .function_catalog()
        .get(definition)
        .ok_or_else(|| Status::error("MISSING_FUNCTION", definition))?;
    let program = doc
        .function_program()
        .ok_or_else(|| Status::error("MISSING_FUNCTION_PROGRAM", definition))?;
    let samples = program.sample(definition, inputs)?;
    let mut locals = Vec::new();
    setup(doc, &mut locals);
    let outputs = template
        .applications
        .iter()
        .filter_map(|a| Some((a, samples.get(&a.output_id)?.scalar(), Some(1.))));
    apply_bone_outputs(doc, &mut locals, None, outputs, None)?;
    Ok(locals)
}

fn apply_bone_outputs<'a>(
    doc: &impl EvaluationModel,
    locals: &mut [BoneLocal],
    program: Option<&crate::function::FunctionProgram>,
    outputs: impl IntoIterator<Item = (&'a crate::function::Application, Option<f32>, Option<f32>)>,
    mut observer: Option<BoneObserver<'_>>,
) -> Result<(), Status> {
    let Some(rig) = doc.rig() else {
        return Ok(());
    };
    let slots = &doc
        .prepared_evaluation()
        .map_err(Clone::clone)?
        .layout
        .bone_slots;
    let mut bases = std::collections::HashMap::new();
    for (application, value, weight) in outputs {
        let Some(weight) = weight else { continue };
        if !(0.0..=1.).contains(&weight) {
            return Err(Status::error("INVALID_BONE_WEIGHT", &application.id));
        }
        let (Some((target, channel)), Some(value)) = (application.bone_channel(), value) else {
            continue;
        };
        let &i = slots
            .get(target)
            .ok_or_else(|| Status::error("MISSING_BONE", target))?;
        use crate::function::MixMode;
        if weight == 0. {
            // An active zero-weight call remains visible in the trace. Do not
            // round a precise pivot or activate limits by writing it back.
            if let Some(record) = observer.as_deref_mut() {
                let current = channel.value(locals[i]);
                record(&application.id, current, value, weight, current);
            }
            continue;
        }
        let setup = *bases.entry(i).or_insert(locals[i]);
        let mode = program
            .and_then(|p| p.character_mix(&application.output_id))
            .unwrap_or(MixMode::Override);
        let after = zipzi_eval::function::character_bone(
            channel,
            channel.value(setup),
            channel.value(locals[i]),
            value,
            weight,
            mode,
        );
        if !after.is_finite() {
            return Err(Status::error("NON_FINITE", &application.id));
        }
        if let Some(record) = observer.as_deref_mut() {
            record(
                &application.id,
                channel.value(locals[i]),
                value,
                weight,
                after,
            );
        }
        channel.set(&mut locals[i], after);
    }
    for i in bases.into_keys() {
        zipzi_eval::shape::finish_direct(&rig.bones[i], &mut locals[i]);
    }
    Ok(())
}

pub(super) fn apply_prepared(
    doc: &impl EvaluationModel,
    prepared: &EvaluationLayout,
    selections: &[Selection],
    locals: &mut Vec<BoneLocal>,
    exclusions: &CharacterExclusions,
) -> Result<(), Status> {
    setup(doc, locals);
    for (bone, binding, slot) in &prepared.bone_selections {
        if exclusions.includes_shape(&doc.rig().unwrap().bones[*bone].id) {
            if let Some(SceneSamples::Properties(c)) = doc.scene_samples(binding) {
                c.sample_bone(&selections[*slot], &mut locals[*bone])?;
            }
        }
    }
    Ok(())
}

fn setup(doc: &impl EvaluationModel, locals: &mut Vec<BoneLocal>) {
    locals.clear();
    if let Some(rig) = doc.rig() {
        locals.extend(rig.bones.iter().map(|bone| bone.setup));
    }
}
