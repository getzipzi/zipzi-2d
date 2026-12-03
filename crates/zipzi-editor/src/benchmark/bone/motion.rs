use super::*;

fn animation_frame_ready(view: &EditorView) -> bool {
    let (Some(frame), Some(animation), Some(document)) = (
        view.animation_frame(),
        view.editor.animation(),
        view.editor.document(),
    ) else {
        return false;
    };
    animation.model_generation == document.model_generation()
        && view.editor.animation_content_valid(frame.state.identity)
        && frame.state.identity.time == animation.edit_time
        && frame.state.identity.candidate == animation.candidate
        && frame.state.geometry.is_some()
        && view
            .animation_content
            .as_ref()
            .is_some_and(|content| content.identity == frame.state.identity)
}

async fn wait_for_animation_preview(
    view: &WeakEntity<EditorView>,
    cx: &mut AsyncWindowContext,
) -> anyhow::Result<()> {
    let executor = cx.background_executor().clone();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !view.update_in(cx, |view, _, _| animation_frame_ready(view))? {
        ensure!(
            Instant::now() < deadline,
            "timed out waiting for the current Animation bone preview"
        );
        executor.timer(Duration::from_millis(5)).await;
    }
    Ok(())
}

fn animation_clip(
    view: &EditorView,
    clip_id: &str,
) -> anyhow::Result<zipzi_core::document::MotionClip> {
    let document = view.editor.document().context("no document")?;
    if let Some(edit) = view.editor.timeline_edit() {
        return Ok(edit.candidate.clone());
    }
    document
        .motion_definition(clip_id)
        .map(|clip| (*clip).clone())
        .context("motion clip missing from document")
}

fn prepare_animation(
    view: &mut EditorView,
    cx: &mut Context<EditorView>,
) -> anyhow::Result<(ObjectRef, String, [Drag; 3])> {
    let frame = view
        .animation_frame()
        .context("no Animation frame")?
        .state
        .clone();
    let scale = frame.transform.scale;
    let metrics = frame.transform.metrics;
    let bounds = view
        .dock
        .as_ref()
        .unwrap()
        .active_viewport()
        .read(cx)
        .benchmark_bounds()
        .context("Animation canvas has no bounds")?;
    let doc_id = view.editor.active_id().context("no active document")?;
    let model = view.editor.document().unwrap().skeletal_document();
    let motion_id = view
        .editor
        .animation()
        .and_then(|a| a.motion.as_ref().map(|m| m.clip_id.clone()))
        .context("no active motion")?;
    let edit_time = view.editor.animation().unwrap().edit_time;
    let clip = view
        .editor
        .document()
        .unwrap()
        .motion_definition(&motion_id)
        .context("active motion missing")?;
    let requested = std::env::var("ZIPZI_BENCH_BONE").ok();
    for (bone, descendants) in candidates(&model, requested.as_deref())? {
        let object = ObjectRef::new(ObjectKind::Bone, &bone.id);
        view.editor
            .select_animation_pose_bone(doc_id, object.clone())?;
        let overlay = view.editor.animation_pose_overlay(frame.viewport);
        let Some(drags) = grips(
            &overlay,
            bounds,
            [ANIM_TRANSLATE, ANIM_ROTATE, ANIM_SCALE_X],
        ) else {
            continue;
        };
        let baseline = view
            .animation_content
            .as_ref()
            .context("no evaluated animation frame")?
            .scene
            .viewport_frame
            .clone();
        let has_physics_constraints = model.rig().is_some_and(|rig| {
            rig.constraints
                .iter()
                .any(|c| matches!(c.kind, zipzi_core::skeleton::ConstraintKind::Physics(_)))
        });
        let (scalar_tracks, deform_tracks) = clip.skeletal.as_ref().map_or((0, 0), |s| {
            (
                s.channels.scalars.len(),
                s.channels.deforms.len() + s.channels.source_deforms.len(),
            )
        });
        let trace = PathBuf::from(std::env::var_os("ZIPZI_FRAME_TRACE").unwrap());
        let fixture = serde_json::json!({
            "workspace": "animation",
            "motion_name": clip.name, "motion_duration": clip.duration, "motion_fps": clip.fps,
            "edit_time": edit_time,
            "has_physics_constraints": has_physics_constraints,
            "scalar_tracks": scalar_tracks, "deform_tracks": deform_tracks,
            "name": bone.name, "descendants": descendants,
            "bones": model.bone_order().len(), "meshes": model.mesh_order().len(),
            "constraints": model.skeletal_constraint_order().len(), "motions": model.motion_order().len(),
            "visible_drawables": baseline.drawables.iter().filter(|d| visible_artwork(d)).count(),
            "physical_size": metrics.physical_size(), "logical_size": [metrics.width, metrics.height],
            "scale_factor": metrics.scale_factor, "zoom": scale,
            "grips": drags.iter().map(|drag| {
                let p = drag.grip - bounds.origin;
                (drag.mode, [p.x.as_f32(), p.y.as_f32()])
            }).collect::<Vec<_>>(),
        });
        std::fs::write(
            trace.with_file_name("animation-bone-fixture.json"),
            serde_json::to_vec_pretty(&fixture)?,
        )?;
        view.redraw(cx);
        return Ok((object, motion_id, drags));
    }
    anyhow::bail!("no Animation bone with all grips in the canvas (requested {requested:?})")
}

pub(in crate::benchmark) async fn run_animation(
    view: &WeakEntity<EditorView>,
    cx: &mut AsyncWindowContext,
    config: &Config,
) -> anyhow::Result<()> {
    let requested_motion = std::env::var("ZIPZI_BENCH_MOTION").ok();
    let requested_time = std::env::var("ZIPZI_BENCH_TIME")
        .ok()
        .map(|v| v.parse::<f32>())
        .transpose()?;
    view.update_in(cx, |view, window, cx| -> anyhow::Result<()> {
        view.run_command(zipzi_editor_core::CommandId::AnimationWorkspace, window, cx);
        let doc = view.editor.active_id().context("no active document")?;
        let catalog = view.editor.document().unwrap().animation_catalog();
        let resource = if let Some(name) = &requested_motion {
            catalog
                .motions
                .iter()
                .find(|m| m.playable() && m.name == *name)
                .cloned()
                .with_context(|| format!("expected playable motion named {name:?}"))?
        } else {
            catalog
                .motions
                .iter()
                .find(|m| m.playable() && m.looping)
                .or_else(|| catalog.motions.iter().find(|m| m.playable()))
                .cloned()
                .context("Animation bone benchmark needs a playable motion")?
        };
        view.editor.select_motion(doc, resource.selection)?;
        view.editor
            .set_animation_preview_mode(doc, zipzi_editor_core::AnimationPreviewMode::Editing)?;
        view.editor
            .set_animation_canvas_tool(doc, zipzi_editor_core::AnimationCanvasTool::Select)?;
        if let Some(time) = requested_time {
            view.editor.seek_timeline(doc, time)?;
        }
        view.redraw(cx);
        Ok(())
    })??;
    wait_for_animation_preview(view, cx).await?;
    let executor = cx.background_executor().clone();
    executor.timer(Duration::from_millis(300)).await;
    let (object, clip_id, drags) =
        view.update_in(cx, |view, _, cx| prepare_animation(view, cx))??;
    let interval = Duration::from_secs_f64(1. / f64::from(config.hz));
    for drag in drags {
        wait_for_animation_preview(view, cx).await?;
        executor.timer(Duration::from_millis(250)).await;
        let (baseline_frame, baseline_clip, undo_count) =
            view.update_in(cx, |view, _, _| -> anyhow::Result<_> {
                Ok((
                    view.animation_content
                        .as_ref()
                        .context("no evaluated animation frame")?
                        .scene
                        .viewport_frame
                        .clone(),
                    animation_clip(view, &clip_id)?,
                    view.editor.document().unwrap().history_lengths().0,
                ))
            })??;
        drag.press(cx)?;
        let capture = view.update_in(cx, |view, _, _| -> anyhow::Result<_> {
            let viewport = view
                .animation_frame()
                .context("no Animation frame")?
                .state
                .viewport;
            ensure!(
                view.edit_error.is_none()
                    && view.editor.animation_pose_overlay(viewport).active_gesture
                        == Some(drag.gesture),
                "mode {} did not capture the intended Animation bone grip: {:?}",
                drag.mode,
                view.edit_error
            );
            let capture = view
                .editor
                .current_viewport_interaction()
                .context("Animation bone drag was not captured")?;
            ensure!(
                view.editor.animation_pose_selection() == Some(&object),
                "Animation bone drag captured a different object"
            );
            Ok(capture)
        })??;

        cx.update(|window, cx| {
            dispatch_pointer(
                window,
                MouseMoveEvent {
                    position: drag.grip + point(px(1.), px(0.)),
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Default::default(),
                }
                .to_platform_input(),
                cx,
            )
        })?;
        view.update_in(cx, |view, _, _| -> anyhow::Result<()> {
            let document = view.editor.document().unwrap();
            ensure!(
                view.edit_error.is_none()
                    && view.editor.current_viewport_interaction() == Some(capture)
                    && view.editor.timeline_edit().is_none()
                    && document.history_lengths().0 == undo_count
                    && animation_clip(view, &clip_id)? == baseline_clip,
                "mode {} changed the motion, history or capture below the drag threshold",
                drag.mode
            );
            Ok(())
        })??;

        let mut deadline = Instant::now() + interval;
        let mut position = drag.grip;
        let mut candidate_revision = 0u64;
        for sample in 0..config.samples + config.warmup {
            executor
                .timer(deadline.saturating_duration_since(Instant::now()))
                .await;
            let late = Instant::now().saturating_duration_since(deadline);
            position = drag.send_sample(sample, config, late, cx)?;
            let next_revision = view.update_in(cx, |view, _, _| -> anyhow::Result<u64> {
                ensure!(
                    view.edit_error.is_none() && view.editor.viewport_interaction_valid(capture),
                    "mode {} sample {sample}: Animation bone drag interrupted: {:?}",
                    drag.mode,
                    view.edit_error
                );
                let edit = view
                    .editor
                    .timeline_edit()
                    .context("Animation bone drag lost its timeline candidate")?;
                Ok(edit.identity.revision)
            })??;
            ensure!(
                next_revision > candidate_revision,
                "mode {} sample {sample}: Animation bone candidate did not change",
                drag.mode
            );
            candidate_revision = next_revision;
            deadline += interval;
            if deadline < Instant::now() {
                deadline = Instant::now() + interval;
            }
        }

        let final_candidate = view.update_in(cx, |view, _, _| animation_clip(view, &clip_id))??;
        let release_id = drag.release(position, cx)?;
        wait_for_animation_preview(view, cx).await?;
        frame_trace::emit(release_id, "benchmark_settled", &[("mode", drag.mode)]);

        view.update_in(cx, |view, _, cx| -> anyhow::Result<()> {
            let document = view.editor.document().unwrap();
            ensure!(
                view.edit_error.is_none()
                    && view.editor.current_viewport_interaction().is_none()
                    && view.editor.timeline_edit().is_none()
                    && document.history_lengths().0 == undo_count + 1,
                "mode {} did not commit exactly one Animation edit: {:?}",
                drag.mode,
                view.edit_error
            );
            let committed = animation_clip(view, &clip_id)?;
            ensure!(
                committed != baseline_clip && committed == final_candidate,
                "mode {} did not commit the final bone motion candidate",
                drag.mode
            );
            use zipzi_core::skeleton::{BoneChannel, Channel};
            let channels: &[BoneChannel] = match drag.mode {
                ANIM_TRANSLATE => &[BoneChannel::X, BoneChannel::Y],
                ANIM_ROTATE => &[BoneChannel::Rotation],
                ANIM_SCALE_X => &[BoneChannel::ScaleX],
                _ => unreachable!(),
            };
            let track = |clip: &zipzi_core::document::MotionClip, channel| {
                clip.skeletal
                    .as_ref()?
                    .channels
                    .scalars
                    .iter()
                    .find(|t| t.target == object.id && t.channel == Channel::Bone(channel))
                    .map(|t| t.curve.clone())
            };
            ensure!(
                channels
                    .iter()
                    .any(|&c| track(&committed, c) != track(&baseline_clip, c)),
                "mode {} did not change the intended motion channel",
                drag.mode
            );
            let after = view
                .animation_content
                .as_ref()
                .context("no evaluated animation frame after release")?
                .scene
                .viewport_frame
                .clone();
            let changed_drawables = changed_artwork(&baseline_frame, &after);
            ensure!(
                changed_drawables > 0,
                "mode {} did not change visible Animation artwork geometry",
                drag.mode
            );
            view.editor.execute(EditorCommand::Undo)?;
            let document = view.editor.document().unwrap();
            ensure!(
                document.history_lengths().0 == undo_count
                    && animation_clip(view, &clip_id)? == baseline_clip,
                "mode {} did not restore its motion clip on undo",
                drag.mode
            );
            frame_trace::emit(
                release_id,
                "bone_drag_verified",
                &[
                    ("mode", drag.mode),
                    ("changed_drawables", changed_drawables as u64),
                ],
            );
            view.redraw(cx);
            Ok(())
        })??;
    }
    Ok(())
}
