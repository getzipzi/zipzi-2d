use std::time::{Duration, Instant};

use crate::evaluation::EvaluationModel;

use crate::skeleton::{RigPoseInput, RigWorkspace};
use crate::types::Status;

use super::selection::{BlendSelection, Selection};
use super::transforms::TransformState;
use super::types::{DrawableFrame, PreviewValues};

pub(super) struct EvalContext<'a> {
    pub(super) exclusions: &'a crate::preview::CharacterExclusions,
    pub(super) scene: std::collections::BTreeMap<String, zipzi_contract::animation::SceneDelta>,
    pub(super) motion_scene:
        Option<&'a std::collections::BTreeMap<String, zipzi_contract::animation::SceneDelta>>,
    pub(super) vertex_trace: Option<&'a mut super::VertexTrace>,
    pub(super) frame: &'a mut DrawableFrame,
    pub(super) blend_selections: &'a mut Vec<BlendSelection>,
    pub(super) enabled_parts: &'a mut Vec<bool>,
    pub(super) selections: &'a mut Vec<Selection>,
    pub(super) transforms: &'a mut Vec<TransformState>,
    pub(super) points: &'a mut Vec<crate::types::Vec2>,
    pub(super) orders: &'a mut Vec<i32>,
    pub(super) offscreen_orders: &'a mut Vec<i32>,
    pub(super) items: &'a mut Vec<(usize, i32)>,
    pub(super) plan_items: &'a mut Vec<(i32, usize)>,
    pub(super) active_offscreens: &'a mut Vec<usize>,
    pub(super) include_hidden_geometry: bool,
}

#[derive(Debug, Default)]
pub struct FrameEvaluator {
    // Only owned by an editing PreviewState. Apply after the control pass,
    // before any geometry or rig selections consume the parameter slots.
    pub(crate) shape_slice: PreviewValues,
    pub(crate) exclusions: crate::preview::CharacterExclusions,
    rig_workspace: RigWorkspace,
    skin_worlds: Vec<crate::skeleton::BoneWorld>,
    bone_worlds: Vec<crate::skeleton::BoneWorld>,
    bone_locals: Vec<crate::skeleton::BoneLocal>,
    scratch: DrawableFrame,
    blend_selections: Vec<BlendSelection>,
    enabled_parts: Vec<bool>,
    selections: Vec<Selection>,
    transforms: Vec<TransformState>,
    points: Vec<crate::types::Vec2>,
    orders: Vec<i32>,
    offscreen_orders: Vec<i32>,
    items: Vec<(usize, i32)>,
    plan_items: Vec<(i32, usize)>,
    active_offscreens: Vec<usize>,
}

/// Author-order rig data captured by the same evaluation as the drawables.
#[derive(Clone, Debug, Default)]
pub struct EvaluatedRigPose {
    pub skin_worlds: Vec<crate::skeleton::BoneWorld>,
    pub worlds: Vec<crate::skeleton::BoneWorld>,
    pub locals: Vec<crate::skeleton::BoneLocal>,
    pub constraint_effects: Vec<crate::skeleton::BoneConstraintEffect>,
    /// Explicit sequence frames after constraints. Absence selects the attachment setup frame.
    pub sequences: std::collections::HashMap<String, usize>,
    /// Animated overrides supplied to the constraint solver for this frame.
    pub constraint_values: std::collections::HashMap<
        String,
        std::collections::BTreeMap<crate::skeleton::ConstraintChannel, f32>,
    >,
    /// Set to Some to capture the geometry consumed by each path solver.
    pub paths: Option<Vec<crate::skeleton::PosedControlPath>>,
    /// Capture exact per-application values independently from the spatial API.
    pub function_trace: Option<crate::skeleton::RigFunctionTrace>,
    /// Set to Some before evaluation to capture the executed constraint sequence.
    pub constraint_trace: Option<Vec<zipzi_contract::spatial::AppliedConstraint>>,
    pub active: Vec<bool>,
    pub slot_members: Vec<Option<usize>>,
    /// Effective choice before skin resolution, including explicit clear and unmapped choices.
    pub slot_placeholders: Vec<Option<String>>,
}

/// Wall-clock stages of one successful core frame evaluation. Durations are
/// measured only when `evaluate_timed` is called.
#[derive(Clone, Copy, Debug, Default)]
pub struct EvaluationTimings {
    pub preflight: Duration,
    pub parameters: Duration,
    pub selections: Duration,
    pub parts: Duration,
    pub transforms: Duration,
    pub meshes: Duration,
    pub glue: Duration,
    pub render: Duration,
}

impl FrameEvaluator {
    pub fn evaluate(
        &mut self,
        doc: &impl EvaluationModel,
        preview: &PreviewValues,
        out: &mut DrawableFrame,
    ) -> Status {
        self.evaluate_with_hidden_geometry(doc, preview, out, false, Default::default(), None)
    }

    pub fn evaluate_rig(
        &mut self,
        doc: &impl EvaluationModel,
        preview: &PreviewValues,
        pose: RigPoseInput<'_>,
        out: &mut DrawableFrame,
    ) -> Status {
        self.evaluate_with_hidden_geometry(doc, preview, out, false, pose, None)
    }

    pub fn evaluate_rig_with_pose(
        &mut self,
        doc: &impl EvaluationModel,
        preview: &PreviewValues,
        pose: RigPoseInput<'_>,
        out: &mut DrawableFrame,
        capture: &mut EvaluatedRigPose,
    ) -> Status {
        self.evaluate_with_pose_capture(doc, preview, out, false, pose, None, Some(capture), None)
    }

    pub fn evaluate_with_pose_capture(
        &mut self,
        doc: &impl EvaluationModel,
        preview: &PreviewValues,
        out: &mut DrawableFrame,
        include_hidden: bool,
        pose: RigPoseInput<'_>,
        timings: Option<&mut EvaluationTimings>,
        capture: Option<&mut EvaluatedRigPose>,
        vertex_trace: Option<&mut super::VertexTrace>,
    ) -> Status {
        let status = evaluate_into(
            doc,
            preview,
            self,
            include_hidden,
            pose,
            timings,
            capture.map(Capture::Rig),
            vertex_trace,
        );
        if status.is_ok() {
            std::mem::swap(out, &mut self.scratch);
        }
        status
    }

    /// Capture hidden geometry alongside the visible drawables produced by this exact pose.
    pub fn evaluate_observation_pose(
        &mut self,
        doc: &impl EvaluationModel,
        preview: &PreviewValues,
        out: &mut DrawableFrame,
        pose: RigPoseInput<'_>,
        capture: Option<&mut EvaluatedRigPose>,
        mut vertex_trace: Option<&mut super::VertexTrace>,
    ) -> Status {
        let mut captured = DrawableFrame::default();
        let status = self.evaluate_with_pose_capture(
            doc,
            preview,
            &mut captured,
            true,
            pose,
            None,
            capture,
            vertex_trace.as_deref_mut(),
        );
        if !status.is_ok() {
            return status;
        }
        if !doc.glue_order().is_empty() && captured.drawables.iter().any(|d| !d.enabled) {
            // Hidden geometry must not feed back through Glue into the rendered
            // pose. Reuse the normal result for enabled drawables; retain the
            // fully evaluated hidden geometry only for inspection/export.
            let mut normal = DrawableFrame::default();
            let normal_trace = vertex_trace.take().filter(|trace| {
                captured
                    .drawables
                    .iter()
                    .any(|d| d.id == trace.mesh_id && d.enabled)
            });
            let status = self.evaluate_with_pose_capture(
                doc,
                preview,
                &mut normal,
                false,
                pose,
                None,
                None,
                normal_trace,
            );
            if !status.is_ok() {
                return status;
            }
            for (drawable, normal_drawable) in captured.drawables.iter_mut().zip(normal.drawables) {
                if normal_drawable.enabled {
                    *drawable = normal_drawable;
                }
            }
        }
        *out = captured;
        Status::ok()
    }

    pub fn evaluate_timed(
        &mut self,
        doc: &impl EvaluationModel,
        preview: &PreviewValues,
        out: &mut DrawableFrame,
        timings: &mut EvaluationTimings,
    ) -> Status {
        *timings = EvaluationTimings::default();
        self.evaluate_with_hidden_geometry(
            doc,
            preview,
            out,
            false,
            Default::default(),
            Some(timings),
        )
    }

    pub fn evaluate_with_hidden_geometry(
        &mut self,
        doc: &impl EvaluationModel,
        preview: &PreviewValues,
        out: &mut DrawableFrame,
        include_hidden_geometry: bool,
        pose: RigPoseInput<'_>,
        timings: Option<&mut EvaluationTimings>,
    ) -> Status {
        self.evaluate_with_pose_capture(
            doc,
            preview,
            out,
            include_hidden_geometry,
            pose,
            timings,
            None,
            None,
        )
    }
}

pub fn evaluate_frame(
    doc: &impl EvaluationModel,
    preview: &PreviewValues,
    out: &mut DrawableFrame,
) -> Status {
    FrameEvaluator::default().evaluate(doc, preview, out)
}

/// Evaluate geometry for hidden drawables while retaining their visibility.
/// This is intended for raster exports and observation queries. Visible
/// drawables retain the normal evaluation result, even when Glue connects
/// them to disabled meshes whose normal positions are placeholders.
pub fn evaluate_frame_including_hidden(
    doc: &impl EvaluationModel,
    preview: &PreviewValues,
    out: &mut DrawableFrame,
) -> Status {
    evaluate_observation_frame(doc, preview, out, None, None)
}

/// Capture the same constrained pose used for this hidden-inclusive observation frame.
pub fn evaluate_observation_frame(
    doc: &impl EvaluationModel,
    preview: &PreviewValues,
    out: &mut DrawableFrame,
    capture: Option<&mut EvaluatedRigPose>,
    vertex_trace: Option<&mut super::VertexTrace>,
) -> Status {
    FrameEvaluator::default().evaluate_observation_pose(
        doc,
        preview,
        out,
        Default::default(),
        capture,
        vertex_trace,
    )
}

enum Capture<'a> {
    Warp(&'a str, &'a mut zipzi_eval::transform::WarpBindingPose),
    Rig(&'a mut EvaluatedRigPose),
    Binding {
        mesh: &'a str,
        positions: &'a mut Vec<crate::Vec2>,
        worlds: &'a mut Vec<crate::skeleton::BoneWorld>,
    },
}

/// Capture the selected mesh in model space before Glue and the constrained
/// bone worlds used to produce those positions, from one modeling pose.
pub fn mesh_binding_pose(
    doc: &impl EvaluationModel,
    mesh: &str,
    values: &PreviewValues,
) -> Result<(Vec<crate::Vec2>, Vec<crate::skeleton::BoneWorld>), Status> {
    let mut positions = Vec::new();
    let mut worlds = Vec::new();
    let capture = Capture::Binding {
        mesh,
        positions: &mut positions,
        worlds: &mut worlds,
    };
    let status = evaluate_into(
        doc,
        values,
        &mut FrameEvaluator::default(),
        true,
        RigPoseInput::default(),
        None,
        Some(capture),
        None,
    );
    if status.is_ok() {
        Ok((positions, worlds))
    } else {
        Err(status)
    }
}

/// Capture the skinned lattice immediately before the parent and its constrained bones.
pub fn warp_binding_pose(
    doc: &impl EvaluationModel,
    id: &str,
    values: &PreviewValues,
) -> Result<zipzi_eval::transform::WarpBindingPose, Status> {
    if doc.get_transform(id).is_none() {
        return Err(Status::error("NOT_WARP", id));
    }
    let mut pose = Default::default();
    evaluate_into(
        doc,
        values,
        &mut FrameEvaluator::default(),
        true,
        RigPoseInput::default(),
        None,
        Some(Capture::Warp(id, &mut pose)),
        None,
    )
    .into_result()?;
    Ok(pose)
}

fn evaluate_into(
    doc: &impl EvaluationModel,
    preview: &PreviewValues,
    workspace: &mut FrameEvaluator,
    include_hidden_geometry: bool,
    pose: RigPoseInput<'_>,
    mut timings: Option<&mut EvaluationTimings>,
    mut capture: Option<Capture<'_>>,
    vertex_trace: Option<&mut super::VertexTrace>,
) -> Status {
    #[cfg(feature = "bench-instrumentation")]
    let _benchmark_span = crate::benchmark::span("core.evaluate");
    let mut stage_start = timings.as_ref().map(|_| Instant::now());
    macro_rules! record_stage {
        ($field:ident) => {
            if let Some(timings) = timings.as_deref_mut() {
                let now = Instant::now();
                timings.$field = now.duration_since(stage_start.replace(now).unwrap());
            }
        };
    }
    let FrameEvaluator {
        shape_slice,
        exclusions,
        rig_workspace,
        bone_worlds,
        skin_worlds,
        bone_locals,
        scratch: frame,
        blend_selections,
        enabled_parts,
        selections,
        transforms,
        points,
        orders,
        offscreen_orders,
        items,
        plan_items,
        active_offscreens,
    } = workspace;

    if !doc.initialized() {
        return Status::error("NOT_INITIALIZED", "Initialize Document first");
    }
    if let Some(controls) = pose.controls {
        if let Err(e) = controls.validate(
            doc.character_calls()
                .and_then(|state| state.function_program()),
        ) {
            return e;
        }
    }
    if doc.mesh_order().len() > 16777216 || doc.asset_order().len() > (i32::MAX as usize) {
        return Status::error("CAPACITY", "Object count");
    }
    let status = super::parameters::validate_preview(doc, preview);
    if !status.is_ok() {
        return status;
    }

    let prepared = match doc.prepared_evaluation() {
        Ok(p) => p,
        Err(s) => return s.clone(),
    };

    let layout = &prepared.layout;
    let mut state = EvalContext {
        exclusions,
        scene: Default::default(),
        motion_scene: pose.scene_offsets,
        vertex_trace,
        frame,
        blend_selections,
        enabled_parts,
        selections,
        transforms,
        points,
        orders,
        offscreen_orders,
        items,
        plan_items,
        active_offscreens,
        include_hidden_geometry,
    };
    record_stage!(preflight);

    let status = super::parameters::evaluate(doc, preview, &mut state);
    if !status.is_ok() {
        return status;
    }
    let resolved;
    let controls = if let Some(frame) = pose.controls {
        Some(frame)
    } else if let Some(program) = super::parameters::control_program(doc) {
        let mut args = state
            .frame
            .parameters
            .iter()
            .map(|p| (p.id.clone(), p.value))
            .collect();
        resolved = match program.apply_preview_controls(&mut args, exclusions) {
            Ok(frame) => frame,
            Err(e) => return e,
        };
        for p in &mut state.frame.parameters {
            p.value = args[&p.id];
        }
        Some(&resolved)
    } else {
        None
    };
    if !shape_slice.is_empty() {
        for p in &mut state.frame.parameters {
            if let Some(value) = shape_slice.get(&p.id) {
                let domain = doc.control_domain(&p.id).unwrap();
                if !value.is_finite() || !(domain.minimum..=domain.maximum).contains(value) {
                    return Status::error("INVALID_SHAPE_COORDINATE", &p.id);
                }
                p.value = *value;
            }
        }
    }
    let mut functions = match &capture {
        Some(Capture::Rig(rig)) if rig.function_trace.is_some() => {
            Some(crate::skeleton::RigFunctionTrace::default())
        }
        _ => None,
    };
    if let Some(model) = doc.character_calls() {
        use crate::function::CHARACTER_INSTANCE;
        let include = |app: &crate::function::Application| {
            exclusions.includes(app)
                // A forwarded ordinary table is sampled by the local shape pass.
                // Only offset contributions belong in the extra scene layer.
                && matches!(&app.target,crate::function::Target::Property{key,contribution} if key.scene_scalar().is_some_and(|s|s.contribution==*contribution))
        };
        if model.function_applications(CHARACTER_INSTANCE).any(include) {
            let args = state
                .frame
                .parameters
                .iter()
                .map(|p| (p.id.clone(), p.value))
                .collect();
            let samples = match model.sample_calls_with_controls(
                CHARACTER_INSTANCE,
                &args,
                controls,
                include,
            ) {
                Ok(samples) => samples,
                Err(s) => return s,
            };
            for (app, sample) in samples {
                if let (crate::function::Target::Property { key, .. }, Some(value)) =
                    (&app.target, sample.scalar())
                {
                    let change = state
                        .scene
                        .entry(key.object().unwrap().to_owned())
                        .or_default()
                        .mix(
                            key,
                            value,
                            1.,
                            model
                                .function_program()
                                .and_then(|p| p.character_mix(&app.output_id))
                                .unwrap_or(crate::function::MixMode::Override),
                        );
                    if let (Some(t), Some((before, after))) = (&mut functions, change) {
                        t.shape_scalars.push(crate::skeleton::ShapeScalarWrite {
                            application: app.id.clone(),
                            before,
                            value,
                            after,
                        });
                    }
                }
            }
        }
    }
    record_stage!(parameters);
    state
        .selections
        .resize_with(layout.selections.len(), Selection::default);
    for (axes, selection) in layout.selections.iter().zip(state.selections.iter_mut()) {
        super::selection::select_prepared(&state.frame.parameters, axes, selection);
    }
    state
        .blend_selections
        .resize_with(layout.blend_selections.len(), BlendSelection::default);
    for (input, selection) in layout
        .blend_selections
        .iter()
        .zip(state.blend_selections.iter_mut())
    {
        if exclusions.setup {
            *selection = BlendSelection::default();
        } else {
            selection.sample(input, &state.frame.parameters);
        }
    }
    record_stage!(selections);
    super::parts::evaluate(doc, layout, &mut state);
    record_stage!(parts);
    let pose = if pose.locals.is_none()
        && (!layout.bone_selections.is_empty()
            || doc.has_character_bone_calls()
            || prepared
                .rig
                .as_ref()
                .is_some_and(|r| !r.surfaces.is_empty()))
    {
        if let Err(e) =
            super::bones::apply_prepared(doc, layout, state.selections, bone_locals, exclusions)
        {
            return e;
        }
        if let Some(rig) = &prepared.rig {
            if let Err(status) = rig.surfaces.apply(
                doc.rig().unwrap(),
                bone_locals,
                |id| doc.get_transform(id),
                |id| {
                    let include = exclusions.includes_shape(id);
                    layout
                        .shape_tables(doc, id, state.selections)
                        .filter(move |_| include)
                },
            ) {
                return status;
            }
        }
        if let Err(status) = super::bones::apply_calls(
            doc,
            state.frame.parameters.iter().map(|p| p.value),
            bone_locals,
            controls,
            exclusions,
            None,
        ) {
            return status;
        }
        RigPoseInput {
            locals: Some(bone_locals),
            ..pose
        }
    } else {
        pose
    };
    // Animation hosts supply ordinary + direct local values. Apply sparse
    // deltas exactly once, after either path has produced that input.
    let mut blended_locals = Vec::new();
    let pose = if let Some(rig) = doc.rig().filter(|_| !state.blend_selections.is_empty()) {
        for (i, bone) in rig.bones.iter().enumerate() {
            let mut inputs = layout
                .deltas(doc, &bone.id)
                .filter_map(|(_, rows, slot)| {
                    let crate::DeltaKeyforms::Bone(forms) = rows else {
                        return None;
                    };
                    Some((forms.as_slice(), state.blend_selections[slot].as_slice()))
                })
                .peekable();
            if inputs.peek().is_none() {
                continue;
            }
            if blended_locals.is_empty() {
                blended_locals.extend_from_slice(
                    pose.locals
                        .unwrap_or_else(|| prepared.rig.as_ref().unwrap().bone_tree().setup()),
                );
            }
            if i >= blended_locals.len() {
                return Status::error("INVALID_BONE_POSE", &bone.id);
            }
            zipzi_eval::shape::apply_bone_deltas(bone, &mut blended_locals[i], inputs);
        }
        if blended_locals.is_empty() {
            pose
        } else {
            RigPoseInput {
                locals: Some(&blended_locals),
                ..pose
            }
        }
    } else {
        pose
    };
    let driven = match super::bones::character_inputs(
        doc,
        state.frame.parameters.iter().map(|p| p.value),
        controls,
        exclusions,
        functions.as_mut(),
    ) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let pose = RigPoseInput {
        character_inputs: driven.as_ref().or(pose.character_inputs),
        ..pose
    };
    if let Some(t) = &mut functions {
        for write in &mut t.slot_colors {
            write.motion_weight = pose
                .channels
                .map_or(0., |m| m.color_weight(&write.slot, write.channel as usize));
        }
        for write in &mut t.discrete {
            write.overridden = match write.value {
                crate::skeleton::DiscreteValue::SlotOrder { .. } => pose
                    .channels
                    .is_some_and(|m| m.draw_order.contains_key(&write.target)),
                crate::skeleton::DiscreteValue::MeshOrder { .. } => pose
                    .channels
                    .is_some_and(|m| m.mesh_draw_order.contains_key(&write.target)),
                crate::skeleton::DiscreteValue::Sequence { .. } => pose
                    .channels
                    .is_some_and(|m| m.sequences.contains_key(&write.target)),
                crate::skeleton::DiscreteValue::Attachment { .. } => {
                    pose.slots.iter().any(|s| s.slot_id == write.target)
                }
            };
        }
    }
    let mut trace = match &capture {
        Some(Capture::Rig(rig)) if rig.constraint_trace.is_some() => Some(Vec::new()),
        _ => None,
    };
    let mut paths = match &capture {
        Some(Capture::Rig(rig)) if rig.paths.is_some() => Some(Vec::new()),
        _ => None,
    };
    // Keep the large deform buffers borrowed. Only stage the small appearance
    // maps when Character writes frames, before any ordered Slider writes.
    let mut appearance = pose
        .character_inputs
        .filter(|c| !c.sequences.is_empty() || !c.slot_colors.is_empty())
        .map(|c| {
            let mut out = crate::skeleton::RigPoseChannels {
                sequences: c.sequences.clone(),
                ..Default::default()
            };
            if let Some(motion) = pose.channels.filter(|_| prepared.rig.is_none()) {
                out.sequences
                    .extend(motion.sequences.iter().map(|(k, v)| (k.clone(), *v)));
            }
            out
        });
    let worlds = match &prepared.rig {
        Some(rig) => match rig.frame_worlds(
            pose,
            bone_worlds,
            rig_workspace,
            functions.as_mut(),
            trace.as_mut(),
            paths.as_mut(),
            &mut appearance,
        ) {
            Ok(w) => w,
            Err(e) => return e,
        },
        None => &mut [],
    };
    skin_worlds.clear();
    if let Some(rig) = &prepared.rig {
        rig.bone_tree()
            .skin_worlds(worlds, &rig_workspace.solver.locals, skin_worlds);
    }
    let appearance = appearance.as_ref().or(pose.channels);
    let target = match capture.as_mut() {
        Some(Capture::Warp(id, pose)) => {
            pose.worlds.extend_from_slice(if skin_worlds.is_empty() {
                worlds
            } else {
                skin_worlds
            });
            Some((*id, &mut **pose))
        }
        _ => None,
    };
    let status = super::transforms::evaluate(
        doc,
        layout,
        worlds,
        if rig_workspace.solver.locals.is_empty() {
            pose.locals.unwrap_or_else(|| {
                prepared
                    .rig
                    .as_ref()
                    .map_or(&[][..], |r| r.bone_tree().setup())
            })
        } else {
            &rig_workspace.solver.locals
        },
        skin_worlds,
        prepared.rig.as_ref().map_or(&[][..], |r| r.skin_bind()),
        target,
        &mut state,
    );
    if matches!(capture, Some(Capture::Warp(..))) {
        return status;
    }
    if !status.is_ok() {
        return status;
    }
    let worlds = &*worlds;
    let skin = if skin_worlds.is_empty() {
        worlds
    } else {
        skin_worlds.as_slice()
    };
    record_stage!(transforms);
    if prepared.rig.is_none() && pose.channels.is_some_and(|c| !c.draw_order.is_empty()) {
        return Status::error("INVALID_DRAW_ORDER", "Slot order requires a rig");
    }
    if let Err(error) = zipzi_eval::model::mesh_orders(
        layout.meshes.len(),
        |id| {
            let &index = layout.meshes.get(id)?;
            prepared
                .rig
                .as_ref()
                .and_then(|rig| rig.mesh_slot(index))
                .is_none()
                .then_some(index)
        },
        [
            pose.character_inputs.map(|d| &d.mesh_order),
            pose.channels.map(|c| &c.mesh_draw_order),
        ]
        .into_iter()
        .flatten(),
        &mut state.frame.mesh_draw_orders,
    ) {
        return error;
    }
    state.frame.slot_members.clear();
    state.frame.slot_draw_orders.clear();
    if let Some(rig) = &prepared.rig {
        if let Err(error) = rig.sample_slot_orders(
            pose.character_inputs,
            pose.channels,
            &mut state.frame.slot_draw_orders,
        ) {
            return error;
        }
    }
    let status = super::meshes::evaluate(
        doc,
        prepared,
        worlds,
        skin,
        pose.channels,
        appearance,
        controls,
        pose.mesh_offsets,
        functions.as_mut(),
        &mut state,
    );
    if !status.is_ok() {
        return status;
    }
    if let Some(Capture::Binding {
        mesh,
        positions,
        worlds: captured,
    }) = capture
    {
        let Some(&slot) = layout.meshes.get(mesh) else {
            return Status::error("MISSING_MESH", mesh);
        };
        std::mem::swap(positions, &mut state.frame.drawables[slot].positions);
        captured.extend_from_slice(skin);
        return Status::ok();
    }
    if let Some(rig) = &prepared.rig {
        if let Err(error) = rig.apply(
            pose,
            state.frame,
            rig_workspace,
            include_hidden_geometry,
            appearance,
        ) {
            return error;
        }
    } else if pose.locals.is_some() || pose.skin_id.is_some() || !pose.slots.is_empty() {
        return Status::error("MISSING_RIG", "Skeletal pose requires a rig");
    }
    record_stage!(meshes);
    let status = super::glue::evaluate(doc, layout, &mut state, prepared.rig.as_deref());
    if !status.is_ok() {
        return status;
    }
    record_stage!(glue);
    let status = super::render::evaluate(doc, prepared, &mut state);
    state.frame.polygon_clips.clear();
    if status.is_ok() {
        if let Some(rig) = &prepared.rig {
            if let Err(error) = rig.apply_clipping(pose, worlds, prepared, state.frame) {
                return error;
            }
        }
    }
    record_stage!(render);
    if !pose.separate_model_opacity {
        if let Some(model) = doc.character_calls().filter(|m| {
            m.function_applications(crate::function::CHARACTER_INSTANCE)
                .any(|app| {
                    matches!(
                        app.target,
                        crate::function::Target::Property {
                            key: crate::function::PropertyKey::ModelOpacity,
                            ..
                        }
                    ) && exclusions.includes(app)
                })
        }) {
            let args = state
                .frame
                .parameters
                .iter()
                .map(|p| (p.id.clone(), p.value))
                .collect();
            let opacity = match model.character_model_opacity(&args, controls) {
                Ok(v) => v,
                Err(e) => return e,
            };
            for d in &mut state.frame.drawables {
                d.opacity *= opacity;
            }
        }
    }
    if let (true, Some(Capture::Rig(capture))) = (status.is_ok(), capture) {
        if let Some(rig) = &prepared.rig {
            if let Some(paths) = &mut paths {
                if let Err(error) = rig.collect_displayed_paths(
                    &rig_workspace.selected,
                    worlds,
                    pose.channels,
                    paths,
                ) {
                    return error;
                }
            }
            if let Err(error) = rig.capture_effects(
                pose,
                appearance,
                &rig_workspace.selected,
                &mut capture.active,
                &mut capture.constraint_effects,
            ) {
                return error;
            }
            // The last consumer of world matrices has finished. Transfer ownership
            // and keep the previous output buffers for the next solve.
            std::mem::swap(&mut capture.worlds, bone_worlds);
            std::mem::swap(&mut capture.skin_worlds, skin_worlds);
            capture.locals.clear();
            capture
                .locals
                .extend_from_slice(pose.locals.unwrap_or_else(|| rig.bone_tree().setup()));
            // Editing uses the pre-constraint transforms, but appearance is
            // composed from the final slider writes.
            for (local, solved) in capture.locals.iter_mut().zip(&rig_workspace.solver.locals) {
                local.appearance = solved.appearance;
            }
            capture.constraint_values = {
                let mut values = pose
                    .character_inputs
                    .map(|d| d.channels.clone())
                    .unwrap_or_default();
                if let Some(c) = appearance {
                    for (id, channels) in &c.constraints {
                        values.entry(id.clone()).or_default().extend(channels);
                    }
                }
                values
            };
            capture.slot_members.clone_from(&rig_workspace.selected);
            capture.slot_placeholders.clear();
            // The selection plan numbers placeholders in slot order.
            let mut offset = 0;
            capture.slot_placeholders.extend(
                rig.binding()
                    .rig()
                    .slots
                    .iter()
                    .zip(&rig_workspace.placeholders)
                    .map(|(slot, key)| {
                        let id = key.map(|k| slot.placeholders[k - offset].id.clone());
                        offset += slot.placeholders.len();
                        id
                    }),
            );
        } else {
            *capture = EvaluatedRigPose::default();
        }
        capture.paths = paths;
        capture.sequences = appearance.map(|c| c.sequences.clone()).unwrap_or_default();
        capture.function_trace = functions;
        capture.constraint_trace = trace;
    }
    status
}
