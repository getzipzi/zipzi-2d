use super::*;

pub(super) fn bone_keyform_local(
    view: &EditorView,
    binding_id: &str,
    samples: &[String],
) -> anyhow::Result<BoneLocal> {
    let model = view.editor.document().unwrap().skeletal_document();
    let binding = model
        .scene_binding(binding_id)
        .context("bone scene binding missing")?;
    let column = binding
        .track
        .properties()
        .context("expected bone samples")?;
    let index = zipzi_core::function::GridLayout::new(&binding.axes)
        .column_slot(samples)
        .context("bone sample no longer exists")?;
    Ok(column.bone_local(
        index,
        model
            .bone(binding.target_id())
            .context("bone missing")?
            .setup,
    )?)
}

struct ParameterBoneFixture {
    object: ObjectRef,
    parameter_id: String,
    binding_id: String,
    samples: Vec<String>,
    drags: [Drag; 3],
}

fn prepare_parameter_bound(
    view: &mut EditorView,
    cx: &mut Context<EditorView>,
) -> anyhow::Result<ParameterBoneFixture> {
    let (object, setup_drags) = prepare(view, cx)?;
    let visible_drawables = view
        .editor
        .evaluated_frame()
        .context("no baseline frame")?
        .drawables
        .iter()
        .filter(|d| visible_artwork(d))
        .count();
    let model = view.editor.document().unwrap().skeletal_document();
    let setup = model.bone(&object.id).context("target bone missing")?.setup;
    let bound_limit = std::env::var("ZIPZI_BENCH_BONE_PARAM_COUNT")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(16)
        .max(1);
    let mut is_descendant = HashMap::<&str, bool>::new();
    for id in model.bone_order() {
        let mut cur = model.bone(id).and_then(|b| b.parent_bone());
        let mut matched = false;
        while let Some(parent) = cur {
            if parent == object.id {
                matched = true;
                break;
            }
            cur = model.bone(parent).and_then(|b| b.parent_bone());
        }
        if matched {
            is_descendant.insert(id.as_str(), true);
        }
    }
    let mut bind_bones = vec![object.clone()];
    for id in model.bone_order() {
        if bind_bones.len() >= bound_limit {
            break;
        }
        if is_descendant.contains_key(id.as_str()) {
            let candidate = ObjectRef::new(ObjectKind::Bone, id);
            if !view
                .editor
                .document()
                .unwrap()
                .object_state(&candidate)
                .locked()
            {
                bind_bones.push(candidate);
            }
        }
    }
    drop(model);
    let runtime_id = "ParamBenchBonePose".to_owned();
    view.editor.execute(EditorCommand::CreateParameter(
        zipzi_editor_core::ParameterDraft {
            name: "Bench Bone Pose".into(),
            runtime_id: runtime_id.clone(),
            minimum: -1.0,
            maximum: 1.0,
            default_value: 0.0,
            ..Default::default()
        },
    ))?;
    let parameter_id = view
        .editor
        .document()
        .unwrap()
        .parameters()
        .into_iter()
        .find(|p| p.name == "Bench Bone Pose")
        .context("created benchmark parameter missing")?
        .id;
    // Keep fixture construction to one history step even for a densely bound rig.
    let bound_count = bind_bones.len();
    view.editor
        .execute(EditorCommand::SelectObjects(bind_bones))?;
    let document = view.editor.active_id().unwrap();
    view.editor.open_character_axis(document, &parameter_id)?;
    let doc = view.editor.document().unwrap();
    let plan = doc.plan_parameter_sampling(
        doc.parameter_timeline().unwrap().source(),
        &doc.context().selections,
        zipzi_editor_core::SamplingAction::Three,
    )?;
    view.editor.execute_parameter_sampling(document, &plan)?;
    view.editor.enter_setup(document)?;
    view.editor
        .execute(EditorCommand::SelectObject(object.clone()))?;
    for (param_val, rot_delta) in [(-1.0f32, -15.0f32), (1.0f32, 15.0f32)] {
        view.editor.execute(EditorCommand::SetPreviewParameter {
            parameter_id: parameter_id.clone(),
            value: param_val,
        })?;
        view.editor.execute(EditorCommand::SetObjectProperty {
            object: object.clone(),
            field: "setup.rotation".into(),
            value: serde_json::json!(setup.rotation + rot_delta),
        })?;
    }
    view.editor.execute(EditorCommand::SetPreviewParameter {
        parameter_id: parameter_id.clone(),
        value: 0.0,
    })?;
    view.editor
        .execute(EditorCommand::FocusParameter(parameter_id.clone()))?;
    view.editor
        .execute(EditorCommand::SelectObject(object.clone()))?;
    view.editor.open_character_axis(document, &parameter_id)?;
    let scope = view.editor.document().unwrap().property_scope(&object);
    let group = scope
        .group("x")
        .context("expected joint coordinate samples")?;
    let binding_id = group.binding.clone();
    let samples = group
        .samples
        .clone()
        .context("expected a bone sample at the default parameter")?;
    let drags = [
        Drag {
            mode: KEYFORM_TRANSLATE,
            ..setup_drags[0]
        },
        Drag {
            mode: KEYFORM_ROTATE,
            ..setup_drags[1]
        },
        Drag {
            mode: KEYFORM_SCALE_X,
            ..setup_drags[2]
        },
    ];
    let trace = PathBuf::from(std::env::var_os("ZIPZI_FRAME_TRACE").unwrap());
    let model = view.editor.document().unwrap().skeletal_document();
    let fixture = serde_json::json!({
        "workspace": "modeling_bone_parameter",
        "name": model.bone(&object.id).unwrap().name,
        "bound_bones": bound_count,
        "bones": model.bone_order().len(),
        "meshes": model.mesh_order().len(),
        "constraints": model.skeletal_constraint_order().len(),
        "motions": model.motion_order().len(),
        "visible_drawables": visible_drawables,
        "parameter_runtime_id": runtime_id,
        "grips": drags.iter().map(|drag| (drag.mode, [drag.grip.x.as_f32(), drag.grip.y.as_f32()])).collect::<Vec<_>>(),
    });
    std::fs::write(
        trace.with_file_name("bone-param-fixture.json"),
        serde_json::to_vec_pretty(&fixture)?,
    )?;
    view.redraw(cx);
    Ok(ParameterBoneFixture {
        object,
        parameter_id,
        binding_id,
        samples,
        drags,
    })
}

pub(in crate::benchmark) async fn run_parameter_bound(
    view: &WeakEntity<EditorView>,
    cx: &mut AsyncWindowContext,
    config: &Config,
) -> anyhow::Result<()> {
    wait_for_preview(view, cx).await?;
    let fixture = view.update_in(cx, |view, _, cx| prepare_parameter_bound(view, cx))??;
    let executor = cx.background_executor().clone();
    let interval = Duration::from_secs_f64(1. / f64::from(config.hz));

    run_modeling_drags(
        view,
        cx,
        config,
        &fixture.object,
        &fixture.drags,
        Some((&fixture.binding_id, &fixture.samples)),
    )
    .await?;

    // Mode 23: Parameter slider scrub driving the bound skeletal bones.
    wait_for_preview(view, cx).await?;
    view.update_in(cx, |view, window, cx| {
        view.dock
            .as_ref()
            .unwrap()
            .parameters
            .update(cx, |panel, cx| {
                panel.benchmark_reveal_track(&fixture.parameter_id, window, cx);
            });
    })?;
    executor.timer(Duration::from_millis(250)).await;
    let (baseline, undo_count, bounds, thumb) =
        view.update_in(cx, |view, _, cx| -> anyhow::Result<_> {
            let (bounds, thumb) = view
                .dock
                .as_ref()
                .unwrap()
                .parameters
                .read(cx)
                .benchmark_parameter_slider(&fixture.parameter_id, cx)
                .context("parameters panel has no visible slider for bone parameter")?;
            Ok((
                view.editor.evaluated_frame().unwrap(),
                view.editor.document().unwrap().history_lengths(),
                bounds,
                thumb,
            ))
        })??;
    cx.update(|window, cx| {
        dispatch_pointer(
            window,
            MouseDownEvent {
                button: MouseButton::Left,
                position: thumb,
                click_count: 1,
                modifiers: Default::default(),
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        )
    })?;
    ensure!(
        view.update_in(cx, |v, _, cx| v
            .dock
            .as_ref()
            .unwrap()
            .parameters
            .read(cx)
            .benchmark_slider_dragging())?,
        "bone parameter slider benchmark did not start a slider drag"
    );
    let mut deadline = Instant::now() + interval;
    let mut last_position = thumb;
    let mut last_value = 0.0f32;
    let mut observed_changes = 0usize;
    for sample in 0..config.samples + config.warmup {
        executor
            .timer(deadline.saturating_duration_since(Instant::now()))
            .await;
        let late = Instant::now().saturating_duration_since(deadline);
        let input = frame_trace::InputScope::begin(100 + PARAM_SLIDER);
        cx.update(|window, cx| -> anyhow::Result<()> {
            frame_trace::emit(
                input.id(),
                "benchmark_tick",
                &[
                    ("mode", PARAM_SLIDER),
                    ("sample", sample as u64),
                    ("warmup", u64::from(sample < config.warmup)),
                    ("timer_late_ns", late.as_nanos() as u64),
                ],
            );
            ensure!(
                window.is_visible() && window.is_window_active(),
                "benchmark window lost visibility or focus"
            );
            let phase = (sample % 40).abs_diff(20) as f32 / 20.;
            last_position = point(
                bounds.left() + bounds.size.width * (0.15 + 0.70 * phase),
                thumb.y,
            );
            frame_trace::emit(
                input.id(),
                "benchmark_pointer",
                &[
                    ("x_millipx", (last_position.x.as_f32() * 1000.) as u64),
                    ("y_millipx", (last_position.y.as_f32() * 1000.) as u64),
                ],
            );
            dispatch_pointer(
                window,
                MouseMoveEvent {
                    position: last_position,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
            Ok(())
        })??;
        drop(input);
        let (dragging, value) =
            view.update_in(cx, |view, _, cx| -> anyhow::Result<(bool, f32)> {
                ensure!(
                    view.feedback.error.is_none(),
                    "parameter scrub error: {:?}",
                    view.feedback.error
                );
                let dragging = view
                    .dock
                    .as_ref()
                    .unwrap()
                    .parameters
                    .read(cx)
                    .benchmark_slider_dragging();
                let value = view
                    .editor
                    .document()
                    .unwrap()
                    .parameters()
                    .into_iter()
                    .find(|p| p.id == fixture.parameter_id)
                    .map_or(0.0, |p| p.value);
                Ok((dragging, value))
            })??;
        ensure!(
            dragging,
            "mode {PARAM_SLIDER} sample {sample}: bone parameter slider drag interrupted"
        );
        if value != last_value {
            observed_changes += 1;
            last_value = value;
        }
        deadline += interval;
        if deadline < Instant::now() {
            deadline = Instant::now() + interval;
        }
    }
    ensure!(
        observed_changes > 0,
        "mode {PARAM_SLIDER} did not advance bone parameter values during drag"
    );
    cx.update(|window, cx| {
        dispatch_pointer(
            window,
            MouseUpEvent {
                button: MouseButton::Left,
                position: last_position,
                click_count: 1,
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        )
    })?;
    wait_for_preview(view, cx).await?;
    view.update_in(cx, |view, _, cx| -> anyhow::Result<()> {
        ensure!(
            view.editor.document().unwrap().history_lengths() == undo_count,
            "scrubbing the bone parameter changed authored history"
        );
        let after = view.editor.evaluated_frame().unwrap();
        let changed_drawables = changed_artwork(&baseline, &after);
        ensure!(
            changed_drawables > 0,
            "mode {PARAM_SLIDER} did not deform visible artwork when scrubbing bone parameter"
        );
        view.editor.execute(EditorCommand::SetPreviewParameter {
            parameter_id: fixture.parameter_id.clone(),
            value: 0.0,
        })?;
        view.redraw(cx);
        Ok(())
    })??;
    Ok(())
}
