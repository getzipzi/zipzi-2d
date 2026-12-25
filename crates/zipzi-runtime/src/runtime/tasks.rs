//! Domain work consumes the exact captured source, with one pose per read quantum.
use super::*;
use std::io::Write;
use zipzi_contract::kernel_tasks::{ExportFormat, MotionTimeUnit, SampleInput, SampleRequest};

struct Bytes {
    data: Vec<u8>,
    limit: usize,
}
impl Bytes {
    fn new(limit: usize) -> Self {
        Self {
            data: Vec::new(),
            limit,
        }
    }
    fn json(&mut self, value: &impl serde::Serialize) -> Result<()> {
        serde_json::to_writer(self, value).map_err(|e| error("RESULT_LIMIT", &e.to_string()))
    }
    fn raw(&mut self, bytes: &[u8]) -> Result<()> {
        self.write_all(bytes)
            .map_err(|e| error("RESULT_LIMIT", &e.to_string()))
    }
}
impl Write for Bytes {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let end = self
            .data
            .len()
            .checked_add(bytes.len())
            .filter(|n| *n <= self.limit)
            .ok_or_else(|| std::io::Error::other("Task result exceeds admitted bytes"))?;
        if end > self.data.capacity() {
            let capacity = end
                .max(self.data.capacity().saturating_mul(2))
                .min(self.limit);
            self.data
                .try_reserve_exact(capacity - self.data.len())
                .map_err(std::io::Error::other)?;
        }
        self.data.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
#[cfg(feature = "gpu-observation")]
fn observation_pose(input: &SampleInput, index: usize) -> SampleInput {
    match input {
        SampleInput::Parameters { values } => SampleInput::Parameters {
            values: vec![values[index].clone()],
        },
        SampleInput::Clip {
            clip,
            times,
            unit,
            selection,
        } => SampleInput::Clip {
            clip: clip.clone(),
            selection: selection.clone(),
            times: vec![times[index]],
            unit: *unit,
        },
        SampleInput::Animation {
            times,
            motions,
            expressions,
            inputs,
            physics,
            stabilized_start,
        } => SampleInput::Animation {
            times: vec![times[index]],
            motions: motions.clone(),
            expressions: expressions.clone(),
            inputs: inputs.clone(),
            physics: *physics,
            stabilized_start: *stabilized_start,
        },
    }
}

fn validate(input: &SampleInput) -> Result<usize> {
    let count = match input {
        SampleInput::Clip { times, .. } => {
            if times.iter().any(|t| !t.is_finite() || *t < 0.) {
                return Err(error(
                    "INVALID_SAMPLES",
                    "Expected finite nonnegative clip positions",
                ));
            }
            times.len()
        }
        SampleInput::Parameters { values } => {
            if values
                .iter()
                .any(|p| p.len() > 256 || p.values().any(|v| !v.is_finite()))
            {
                return Err(error(
                    "INVALID_SAMPLES",
                    "Parameter limit or nonfinite value",
                ));
            }
            values.len()
        }
        SampleInput::Animation {
            times,
            motions,
            expressions,
            inputs,
            ..
        } => {
            if motions.len() + expressions.len() + inputs.len() > 256
                || times
                    .iter()
                    .any(|t| !t.is_finite() || *t < 0.0 || *t > 600.0)
            {
                return Err(error("INVALID_SAMPLES", "Animation schedule or time limit"));
            }
            times.len()
        }
    };
    if count == 0 || count > 64 {
        return Err(error("RESOURCE_LIMIT", "Expected 1..64 samples"));
    }
    Ok(count)
}
fn animation_error(e: zipzi_animation::AnimationError) -> zipzi_sdk::Status {
    error("ANIMATION_SAMPLE", &e.to_string())
}

fn clip_seconds(
    document: &DocumentState,
    id: &str,
    unit: MotionTimeUnit,
    position: f32,
) -> Result<f32> {
    let clip = document
        .motion(id)
        .ok_or_else(|| error("MISSING_MOTION", id))?;
    let seconds = match unit {
        MotionTimeUnit::Seconds => position,
        MotionTimeUnit::Frames => position / clip.fps,
    };
    if seconds > 600. {
        return Err(error(
            "INVALID_SAMPLES",
            "Clip sampling is limited to 600 seconds",
        ));
    }
    Ok(seconds)
}

#[derive(serde::Serialize)]
struct SampledSlot<'a> {
    slot_id: &'a str,
    placeholder_id: Option<&'a str>,
    member_id: Option<&'a str>,
    mesh_id: Option<&'a str>,
}

#[derive(serde::Serialize)]
struct SampledSequence<'a> {
    source: &'a str,
    frame: usize,
    image_asset_id: &'a str,
    setup: bool,
}

fn sampled_sequences<'a>(
    document: &'a DocumentState,
    pose: &zipzi_core::evaluation::EvaluatedRigPose,
) -> std::collections::BTreeMap<&'a str, SampledSequence<'a>> {
    document
        .mesh_order()
        .iter()
        .filter_map(|mesh| {
            let (source, table) = document.sequence_binding(mesh)?;
            let index = pose.sequences.get(source).copied();
            let frame = document.mesh(mesh)?.sequence_index(index)?;
            Some((
                mesh.as_str(),
                SampledSequence {
                    source,
                    frame,
                    image_asset_id: &table.frames[frame].asset,
                    setup: index.is_none(),
                },
            ))
        })
        .collect()
}

fn sampled_slots<'a>(
    document: &'a DocumentState,
    pose: &'a zipzi_core::evaluation::EvaluatedRigPose,
) -> Vec<SampledSlot<'a>> {
    document
        .rig()
        .into_iter()
        .flat_map(|r| &r.slots)
        .zip(&pose.slot_members)
        .zip(&pose.slot_placeholders)
        .map(|((slot, index), placeholder)| {
            let member = index.and_then(|i| slot.members.get(i));
            SampledSlot {
                slot_id: &slot.id,
                placeholder_id: placeholder.as_deref(),
                member_id: member.map(|m| m.target_id()),
                mesh_id: member.and_then(|m| m.mesh_id()),
            }
        })
        .collect()
}
pub(super) fn preview(
    source: &SourcedSnapshot,
    input: &SampleInput,
) -> Result<Option<zipzi_animation::MotionPreview>> {
    let SampleInput::Animation {
        motions,
        expressions,
        inputs,
        physics,
        stabilized_start,
        ..
    } = input
    else {
        return Ok(None);
    };
    let mut preview = zipzi_animation::MotionPreview::new(source.snapshot.document());
    preview.bind_source(source.source);
    preview.set_physics_enabled(*physics);
    preview.set_physics_stabilized_start(*stabilized_start);
    for (id, time) in motions {
        preview
            .schedule_motion(id, *time)
            .map_err(animation_error)?;
    }
    for (id, time) in expressions {
        preview
            .schedule_expression(id, *time)
            .map_err(animation_error)?;
    }
    for input in inputs {
        preview
            .schedule_parameter_input(&input.id, input.time, input.value)
            .map_err(animation_error)?;
    }
    Ok(Some(preview))
}
pub(super) fn check_animation_expansion(
    preview: Option<&zipzi_animation::MotionPreview>,
    max_bytes: usize,
) -> Result<()> {
    if preview.is_some_and(|p| p.canonical_motion_output_bytes() > max_bytes) {
        return Err(error(
            "RESOURCE_LIMIT",
            "Scheduled motion event and diagnostic expansion exceeds the task budget",
        ));
    }
    Ok(())
}
fn seek(
    preview: &mut zipzi_animation::MotionPreview,
    input: &SampleInput,
    index: usize,
    cancel: &Cancellation,
) -> Result<()> {
    let SampleInput::Animation { times, .. } = input else {
        unreachable!()
    };
    preview
        .seek_with_progress(times[index], |_, _| !cancel.is_cancelled())
        .map_err(animation_error)?;
    Ok(())
}
impl Runtime {
    pub fn request_samples(
        &mut self,
        client: ClientId,
        source: QuerySource,
        request: SampleRequest,
    ) -> Result<JobId> {
        let count = validate(&request.input)?;
        if request.function_target.is_some()
            && matches!(request.input, SampleInput::Parameters { .. })
        {
            return Err(error(
                "INVALID_SAMPLE_INPUT",
                "Function traces require Clip or Animation",
            ));
        }
        sampling_admission(&self.capture(client, source)?)?;
        if request.queries.len() > 64
            || request.queries.iter().any(|q| match q {
                zipzi_sdk::SpatialQuery::BoneBounds { selection }
                | zipzi_sdk::SpatialQuery::BoneConstraints { selection }
                | zipzi_sdk::SpatialQuery::BoneHits { selection, .. } => {
                    selection.ids.as_ref().is_some_and(|v| v.len() > 4096)
                }
                zipzi_sdk::SpatialQuery::Bounds { targets, .. } => targets.len() > 4096,
                zipzi_sdk::SpatialQuery::Hits { max_candidates, .. } => *max_candidates > 4096,
            })
        {
            return Err(error("RESOURCE_LIMIT", "Spatial selection limit"));
        }
        let limit = self.limits.result_bytes.min(32 << 20);
        let mut output = Bytes::new(limit);
        let mut index = 0;
        let mut animation = None;
        let mut clip_preview = None;
        let mut reference = None;
        self.request_read_steps(
            client,
            source,
            TaskBudget {
                workspace_bytes: 128 << 20,
                result_bytes: limit,
            },
            move |snapshot, cancel| {
                cancel.check()?;
                if index == 0 {
                    zipzi_sdk::validate_spatial_queries(
                        snapshot.snapshot.document(),
                        &request.queries,
                        &cancel.conversion_control(),
                    )?;
                    animation = preview(snapshot, &request.input)?;
                    check_animation_expansion(animation.as_ref(), limit)?;
                    if request.quality {
                        reference = Some(snapshot.snapshot.quality_reference()?);
                    }
                    output.raw(b"{\"source\":")?;
                    output.json(&source)?;
                    output.raw(b",\"content\":")?;
                    output.json(&snapshot.snapshot.content_id())?;
                    output.raw(b",\"frames\":[")?;
                }
                let trace = request
                    .queries
                    .iter()
                    .any(|q| matches!(q, zipzi_sdk::SpatialQuery::BoneConstraints { .. }));
                let needs_pose = trace
                    || request.bones.is_some()
                    || request.queries.iter().any(|q| {
                        matches!(
                            q,
                            zipzi_sdk::SpatialQuery::BoneHits { .. }
                                | zipzi_sdk::SpatialQuery::BoneBounds { .. }
                        )
                    });
                let model = snapshot.snapshot.document();
                let capture_choices = model.rig().is_some()
                    || model
                        .mesh_order()
                        .iter()
                        .any(|id| model.mesh_sequence(id).is_some());
                let mut rig_pose = (needs_pose || capture_choices).then(|| {
                    zipzi_core::evaluation::EvaluatedRigPose {
                        constraint_trace: trace.then(Vec::new),
                        ..Default::default()
                    }
                });
                let mut vertex_trace = request
                    .skin_weights
                    .as_ref()
                    .filter(|s| s.trace)
                    .map(|s| {
                        let mesh = snapshot
                            .snapshot
                            .document()
                            .mesh(&s.mesh_id)
                            .ok_or_else(|| zipzi_core::Status::error("MISSING_MESH", &s.mesh_id))?;
                        zipzi_core::evaluation::VertexTrace::new(mesh, &s.vertex_ids)
                    })
                    .transpose()?;
                let mut function_trace = None;
                let frame = if let Some(preview) = &mut animation {
                    if let (Some(object), SampleInput::Animation { times, .. }) =
                        (&request.function_target, &request.input)
                    {
                        let (frame, writes) = preview
                            .observe_with_trace(
                                times[index],
                                object,
                                |_, _| !cancel.is_cancelled(),
                                rig_pose.as_mut(),
                                vertex_trace.as_mut(),
                            )
                            .map_err(animation_error)?;
                        function_trace = Some(writes);
                        frame
                    } else {
                        seek(preview, &request.input, index, cancel)?;
                        preview
                            .evaluate_observation(rig_pose.as_mut(), vertex_trace.as_mut())
                            .map_err(animation_error)?
                    }
                } else if let SampleInput::Clip {
                    clip,
                    times,
                    unit,
                    selection,
                } = &request.input
                {
                    let doc = snapshot.snapshot.document();
                    let seconds = clip_seconds(doc, clip, *unit, times[index])?;
                    if clip_preview.is_none() {
                        clip_preview = Some(zipzi_animation::MotionEditingPreview::for_clip(
                            doc,
                            clip,
                            selection.as_ref(),
                        )?);
                    }
                    let (frame, writes) = clip_preview
                        .as_mut()
                        .unwrap()
                        .observe_elapsed(
                            clip,
                            seconds,
                            request.function_target.as_deref(),
                            rig_pose.as_mut(),
                            vertex_trace.as_mut(),
                        )
                        .map_err(animation_error)?;
                    function_trace = writes;
                    frame
                } else {
                    let SampleInput::Parameters { values } = &request.input else {
                        unreachable!()
                    };
                    let mut frame = zipzi_core::DrawableFrame::default();
                    let status = zipzi_core::evaluation::evaluate_observation_frame(
                        snapshot.snapshot.document(),
                        &values[index],
                        &mut frame,
                        rig_pose.as_mut(),
                        vertex_trace.as_mut(),
                    );
                    if !status.is_ok() {
                        return Err(status);
                    }
                    frame
                };
                let sampled = clip_preview.as_ref().map(|p| p.snapshot());
                let pose = animation.as_ref().map(|p| p.snapshot()).or(sampled);
                let model_opacity = pose.map_or(1., |pose| pose.model_opacity);
                let spatial = zipzi_sdk::query_spatial_frame_with_opacity(
                    snapshot.snapshot.document(),
                    &frame,
                    rig_pose.as_ref(),
                    model_opacity,
                    &request.queries,
                    &cancel.conversion_control(),
                )?;
                let quality = reference
                    .as_ref()
                    .map(|r| {
                        zipzi_sdk::mesh_quality_with_opacity(
                            &frame,
                            r,
                            model_opacity,
                            &cancel.conversion_control(),
                        )
                    })
                    .transpose()?;
                if index > 0 {
                    output.raw(b",")?;
                }
                output.raw(b"{\"geometry\":")?;
                output.json(&frame)?;
                output.raw(b",\"spatial\":")?;
                output.json(&spatial)?;
                if needs_pose || request.skin_weights.is_some() {
                    output.raw(b",\"diagnostics_version\":")?;
                    output.json(&zipzi_contract::observation::DIAGNOSTICS_VERSION)?;
                }
                if let (Some(selection), Some(pose)) = (&request.bones, &rig_pose) {
                    let bones = zipzi_sdk::observed_bones::sample(
                        snapshot.snapshot.document(),
                        pose,
                        selection,
                    )?;
                    output.raw(b",\"bones\":")?;
                    output.json(&bones)?;
                }
                if let Some(trace) = function_trace {
                    output.raw(b",\"function_trace\":")?;
                    output.json(&trace)?;
                }
                if let Some(trace) = vertex_trace {
                    output.raw(b",\"vertex_trace\":")?;
                    output.json(&trace)?;
                }
                if let Some(selection) = &request.skin_weights {
                    let weights = zipzi_sdk::skin_weights::sample(
                        snapshot.snapshot.document(),
                        &frame,
                        selection,
                    )?;
                    output.raw(b",\"skin_weights\":")?;
                    output.json(&weights)?;
                }
                output.raw(b",\"quality\":")?;
                output.json(&quality)?;
                output.raw(b",\"animation\":")?;
                output.json(&pose)?;
                if let Some(capture) = &rig_pose {
                    output.raw(b",\"slots\":")?;
                    output.json(&sampled_slots(model, capture))?;
                    output.raw(b",\"sequences\":")?;
                    output.json(&sampled_sequences(model, capture))?;
                } else if sampled.is_some() {
                    output.raw(b",\"slots\":[],\"sequences\":{}")?;
                }
                output.raw(b"}")?;
                index += 1;
                if index < count {
                    return Ok(ReadProgress::Yield);
                }
                output.raw(b"]}")?;
                Ok(ReadProgress::Complete(std::mem::take(&mut output.data)))
            },
        )
    }
}
#[cfg(feature = "gpu-observation")]
pub(super) fn observation_error(e: zipzi_observe::ObservationError) -> zipzi_sdk::Status {
    error(&e.code, &e.message)
}
impl Runtime {
    /// Output is a sequence of [u32 big-endian JSON length, JSON, PNG bytes].
    /// Each header includes png_bytes and exact source/content provenance.
    pub fn request_observation(
        &mut self,
        client: ClientId,
        source: QuerySource,
        input: SampleInput,
        view: zipzi_contract::observation::ObservationView,
    ) -> Result<JobId> {
        #[cfg(not(feature = "gpu-observation"))]
        {
            let _ = (client, source, input, view);
            Err(error(
                "UNSUPPORTED_OPERATION",
                "Host has no GPU observation service",
            ))
        }
        #[cfg(feature = "gpu-observation")]
        {
            use zipzi_observe::{
                ModelRoi, ObservationInput, Observer, ObserverConfig, PreparedObservationTextures,
                RenderRequest,
            };
            let count = validate(&input)?;
            if view.width == 0 || view.height == 0 || view.width > 4096 || view.height > 4096 {
                return Err(error(
                    "RESOURCE_LIMIT",
                    "Observation dimensions must be 1..4096",
                ));
            }
            let pick_view = view
                .bones
                .as_ref()
                .is_some_and(|b| b.pickable)
                .then(|| view.clone());
            let request = RenderRequest {
                width: view.width,
                height: view.height,
                roi: ModelRoi {
                    x0: view.roi[0],
                    y0: view.roi[1],
                    x1: view.roi[2],
                    y1: view.roi[3],
                },
                padding_model: view.padding_model,
                topology: view.topology,
                quality: view.quality,
                skin_weights: view.skin_weights,
                bones: view.bones,
                diagnostics: view.diagnostics,
            };
            request.mapping().map_err(observation_error)?;
            let captured = self.capture(client, source)?;
            sampling_admission(&captured)?;
            let document = captured.snapshot.document();
            let sources =
                zipzi_observe::planning::texture_sources(document).map_err(observation_error)?;
            let texture_budget = self.limits.observation_texture_rgba_bytes;
            let planning = zipzi_observe::planning::plan_textures(
                sources,
                view.texture_policy,
                texture_budget,
            )
            .map_err(observation_error)?;
            use zipzi_contract::observation::ObservationTexturePlanning;
            let plan = match planning {
                ObservationTexturePlanning::Ready { plan } => plan,
                ObservationTexturePlanning::InsufficientBudget {
                    minimum_required_rgba_bytes,
                    effective_max_rgba_bytes,
                    textures,
                    ..
                } => {
                    let hint = if effective_max_rgba_bytes >= textures.len() as u64 * 4 {
                        "Use FitBudget to downsample."
                    } else {
                        "Allow at least four RGBA bytes per texture."
                    };
                    let largest = textures.iter().max_by_key(|t| {
                        u64::from(t.source_size.width) * u64::from(t.source_size.height)
                    });
                    return Err(error(
                        "RESOURCE_LIMIT",
                        &format!(
                            "Observation requires {minimum_required_rgba_bytes} base RGBA bytes, budget {effective_max_rgba_bytes}; largest asset {}. {hint} Query ObservationTextures for per-asset sizes.",
                            largest.map_or("(none)", |t| t.asset_id.as_str())
                        ),
                    ));
                }
            };
            let texture_addressing: std::collections::BTreeMap<_, _> = document
                .mesh_order()
                .iter()
                .filter_map(|id| {
                    document
                        .mesh(id)?
                        .texture_repeat
                        .map(|repeat| (id.clone(), if repeat { "repeat" } else { "clamp_to_edge" }))
                })
                .collect();
            let limit = self.limits.result_bytes.min(64 << 20);
            let workspace_bytes = (256usize << 20)
                .saturating_add(
                    usize::try_from(plan.render_rgba_bytes.saturating_sub(64 << 20))
                        .unwrap_or(usize::MAX),
                )
                .saturating_add(view.width as usize * view.height as usize * 32);
            self.request_read(client, source, TaskBudget { workspace_bytes, result_bytes: limit }, move |snapshot, cancel| {
                let mut animation = preview(&snapshot, &input)?;
                let mut clip_preview = None;
                check_animation_expansion(animation.as_ref(), workspace_bytes)?;
                let control = cancel.conversion_control();
                let limits = zipzi_observe::ObservationCaptureLimits {
                    max_frames: count,
                    max_rgba_bytes: texture_budget,
                    png: zipzi_core::image::PngDecodeLimits {
                        max_encoded_bytes: 64 << 20,
                        max_workspace_bytes: 256 << 20,
                    },
                };
                let textures = PreparedObservationTextures::from_snapshot(
                    &snapshot, &plan, limits, request.quality, &control,
                ).map_err(observation_error)?;
                let mut observer = Observer::new(ObserverConfig { width: view.width, height: view.height }).map_err(observation_error)?;
                let mut out = Bytes::new(limit);
                for index in 0..count {
                    cancel.check()?;
                    let captured = if let Some(preview) = &mut animation {
                        seek(preview, &input, index, cancel)?;
                        ObservationInput::capture_motion(&snapshot, preview, request.needs_quality(), request.bones.is_some()).map_err(observation_error)?
                    } else if let SampleInput::Clip { clip, times, unit, selection } = &input {
                        let doc = snapshot.snapshot.document();
                        let seconds = clip_seconds(doc, clip, *unit, times[index])?;
                        if clip_preview.is_none(){clip_preview=Some(zipzi_animation::MotionEditingPreview::for_clip(doc,clip,selection.as_ref())?);}
                        let raw=clip_preview.as_mut().unwrap();
                        ObservationInput::capture_clip(&snapshot, raw, clip, seconds, request.needs_quality(), request.bones.is_some()).map_err(observation_error)?
                    } else {
                        let SampleInput::Parameters { values } = &input else { unreachable!() };
                        ObservationInput::capture_parameters(&snapshot, &values[index], request.needs_quality(), request.bones.is_some()).map_err(observation_error)?
                    };
                    let resolved = textures.resolve(captured, &control).map_err(observation_error)?;
                    let frame = observer.render_controlled(&resolved, request.clone(), &control).map_err(observation_error)?;
                    cancel.check()?;
                    let png = frame.png_bytes().map_err(observation_error)?;
                    let mut header = Bytes::new(if pick_view.is_some() { limit.saturating_sub(out.data.len() + png.len() + 4) } else { 1 << 20 });
                    let roi = frame.view.visible_roi;
                    let mut metadata = serde_json::json!({
                        "source": source,
                        "content": snapshot.snapshot.content_id(),
                        "index": index,
                        "width": frame.width,
                        "height": frame.height,
                        "png_bytes": png.len(),
                        "alpha_mode": "premultiplied",
                        "input_sha256": frame.input_sha256,
                        "scene_digest": resolved.scene_digest(),
                        "parameters": frame.parameters,
                        "quality": frame.quality,
                        "adapter_name": frame.adapter_name,
                        "adapter_backend": frame.adapter_backend,
                        "texture_addressing": (index == 0).then_some(&texture_addressing),
                        "texture_report": (index == 0).then(|| resolved.texture_report()),
                        "view": {
                            "roi": [roi.x0, roi.y0, roi.x1, roi.y1],
                            "scale": frame.view.scale,
                            "offset": frame.view.offset,
                        },
                        "drawable_bounds": frame.drawable_bounds.iter().map(|b| serde_json::json!({
                            "id": b.id, "visible": b.visible, "bounds": b.bounds,
                        })).collect::<Vec<_>>(),
                    });
                    if let Some(preview) = &animation {
                        metadata["time"] = serde_json::json!(preview.snapshot().time);
                    }
                    if let Some(raw) = &clip_preview {
                        metadata["time"] = serde_json::json!(raw.snapshot().time);
                        metadata["motion_position"] = serde_json::json!(raw.snapshot().motion_positions[0]);
                    }
                    if let Some(topology) = &request.topology {
                        metadata["topology"] = serde_json::json!(topology);
                    }
                    if request.bones.is_some() || request.skin_weights.is_some() || request.diagnostics.is_some() {
                        metadata["diagnostics_version"] = serde_json::json!(zipzi_contract::observation::DIAGNOSTICS_VERSION);
                    }
                    if let Some(mut diagnostics) = frame.diagnostics {
                        diagnostics["options"] = serde_json::json!(request.diagnostics);
                        metadata["diagnostics"] = diagnostics;
                    }
                    if let Some(count) = frame.selected_bone_count {
                        metadata["bones"] = serde_json::json!({"selected_count": count, "options": request.bones});
                    }
                    if let (Some(targets), Some(view)) = (frame.bone_pick_targets, &pick_view) {
                        metadata["bones"]["picking"] = serde_json::json!({
                            "targets": targets, "pose": observation_pose(&input, index), "view": view,
                        });
                    }
                    if let Some(weights) = &frame.skin_weights {
                        metadata["skin_weights"] = serde_json::json!(weights);
                        metadata["skin_weights"]["options"] = serde_json::json!(request.skin_weights);
                    }
                    header.json(&metadata)?;
                    out.raw(&(header.data.len() as u32).to_be_bytes())?;
                    out.raw(&header.data)?;
                    out.raw(&png)?;
                }
                Ok(out.data)
            })
        }
    }
    pub fn request_preflight_export(
        &mut self,
        client: ClientId,
        source: QuerySource,
        format: ExportFormat,
        bake: bool,
    ) -> Result<JobId> {
        if bake && !matches!(format, ExportFormat::Spine) {
            return Err(error(
                "INVALID_ARGUMENT",
                "Baking is only available for Spine export",
            ));
        }
        let snapshot = self.capture(client, source)?;
        use zipzi_project::spine::export;
        let doc = snapshot.snapshot.document();
        let estimate = match format {
            ExportFormat::Runtime => zipzi_project::package::runtime_inspection_workspace(doc),
            ExportFormat::Spine => export::inspection_workspace(doc),
        };
        let limit = self.limits.result_bytes;
        let leases = self.admit_job(TaskBudget {
            workspace_bytes: estimate,
            result_bytes: 0,
        })?;
        let result = leases.1.clone();
        let workspace = leases.0.clone();
        let run: Read = Box::new(move |snapshot, cancel| {
            let doc = snapshot.snapshot.document();
            cancel.check()?;
            let report = match format {
                ExportFormat::Runtime => {
                    zipzi_project::package::runtime_report(doc, source, || !cancel.is_cancelled())?
                }
                ExportFormat::Spine => {
                    let plan = export::plan_with_baking(
                        doc,
                        bake,
                        || !cancel.is_cancelled(),
                        || {
                            workspace.ensure_at_least(
                                export::encoding_workspace(doc, bake).saturating_add(1 << 20),
                            )
                        },
                    )?;
                    cancel.check()?;
                    zipzi_project::spine::export::report(
                        doc,
                        source,
                        plan.as_ref().err().map_or(&[], Vec::as_slice),
                    )
                }
            };
            cancel.check()?;
            // The workspace estimate is not a bound on the serialized diagnostics.
            let size = crate::query::bounded_json_size(&report, limit)
                .map_err(|_| error("RESULT_LIMIT", "Preflight report exceeds host result limit"))?;
            cancel.check()?;
            result.ensure_at_least(size)?;
            let mut out = Bytes::new(size);
            out.data
                .try_reserve_exact(size)
                .map_err(|e| error("RESOURCE_LIMIT", &e.to_string()))?;
            out.json(&report)?;
            Ok(out.data)
        });
        Ok(self.enqueue(
            client,
            source,
            Task::Read {
                snapshot,
                run,
                max_bytes: limit,
            },
            leases,
            None,
        ))
    }

    pub fn request_export(
        &mut self,
        client: ClientId,
        source: QuerySource,
        path: &Path,
        format: ExportFormat,
        bake: bool,
    ) -> Result<JobId> {
        if bake && !matches!(format, ExportFormat::Spine) {
            return Err(error(
                "INVALID_ARGUMENT",
                "Baking is only available for Spine export",
            ));
        }
        let mut capture = self.capture_export(client, source)?;
        capture.set_spine_baking(bake);
        let format = match format {
            ExportFormat::Runtime => zipzi_project::TransferFormat::Runtime,
            ExportFormat::Spine => zipzi_project::TransferFormat::Spine,
        };
        self.request_captured_export(client, capture, path, format)
    }

    pub fn request_captured_export(
        &mut self,
        client: ClientId,
        capture: ExportCapture,
        path: &Path,
        format: zipzi_project::TransferFormat,
    ) -> Result<JobId> {
        if capture.instance != self.instance || capture.client != client {
            return Err(error(
                "NOT_OWNER",
                "Export capture belongs to another client or host",
            ));
        }
        self.session(client, capture.source.session())?;
        let ExportCapture {
            snapshot, source, ..
        } = capture;
        let path = self.export_destination(path)?;
        const EXPORT_WORKSPACE: usize = 256 << 20;
        let leases = self.admit_job(TaskBudget {
            workspace_bytes: EXPORT_WORKSPACE,
            result_bytes: 1 << 20,
        })?;
        let additional = match format {
            zipzi_project::TransferFormat::Spine => snapshot.spine_job_workspace()?,
            format => snapshot.check_export(format)?,
        };
        leases.0.ensure_at_least(
            EXPORT_WORKSPACE
                .checked_add(additional)
                .ok_or_else(|| error("RESOURCE_LIMIT", "Export workspace overflow"))?,
        )?;
        Ok(self.enqueue(
            client,
            source,
            Task::Export {
                snapshot,
                path: path.clone(),
                format,
            },
            leases,
            Some(path),
        ))
    }
}

// Bound the concrete evaluated arrays and detached animation work before queueing.
// These are task-specific record/geometry limits, independent of history size.
pub(super) fn sampling_admission(snapshot: &SourcedSnapshot) -> Result<()> {
    let document = snapshot.snapshot.document();
    let vertices = document
        .mesh_order()
        .iter()
        .filter_map(|id| document.mesh(id))
        .fold(0usize, |n, mesh| {
            n.saturating_add(mesh.base_positions.len())
        });
    let indices = document
        .mesh_order()
        .iter()
        .filter_map(|id| document.mesh(id))
        .fold(0usize, |n, mesh| n.saturating_add(mesh.triangles.len()));
    let keys = document
        .motion_order()
        .iter()
        .filter_map(|id| document.motion(id))
        .flat_map(|motion| &motion.tracks)
        .fold(0usize, |n, track| {
            n.saturating_add(track.keys().take(65_537).count())
        });
    if document.mesh_order().len() > 4096
        || document.transform_order().len() > 4096
        || document.parameter_order().len() > 4096
        || vertices > 262_144
        || indices > 1_572_864
        || keys > 65_536
    {
        return Err(error(
            "RESOURCE_LIMIT",
            "Sampling geometry or animation workspace limit",
        ));
    }
    Ok(())
}
