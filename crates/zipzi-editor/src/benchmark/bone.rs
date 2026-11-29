//! Native pointer workloads for setup bones, parameter keyforms and animation keys.
use super::*;
use std::collections::HashMap;
use zipzi_core::{Drawable, skeleton::BoneLocal};
use zipzi_editor_core::{CanvasGestureKind, ObjectKind, ObjectRef, PropertyScope, ViewportPoint};

mod motion;
mod parameter;
pub(super) use motion::run_animation;
pub(super) use parameter::run_parameter_bound;

const TRANSLATE: u64 = 11;
const ROTATE: u64 = 12;
const SCALE_X: u64 = 13;
const ANIM_TRANSLATE: u64 = 17;
const ANIM_ROTATE: u64 = 18;
const ANIM_SCALE_X: u64 = 19;
const KEYFORM_TRANSLATE: u64 = 20;
const KEYFORM_ROTATE: u64 = 21;
const KEYFORM_SCALE_X: u64 = 22;
const PARAM_SLIDER: u64 = 23;

pub(super) fn workloads() -> Vec<u64> {
    vec![TRANSLATE, ROTATE, SCALE_X]
}

pub(super) fn parameter_workloads() -> Vec<u64> {
    vec![
        KEYFORM_TRANSLATE,
        KEYFORM_ROTATE,
        KEYFORM_SCALE_X,
        PARAM_SLIDER,
    ]
}

pub(super) fn animation_workloads() -> Vec<u64> {
    vec![ANIM_TRANSLATE, ANIM_ROTATE, ANIM_SCALE_X]
}

struct Drag {
    mode: u64,
    grip: Point<Pixels>,
    origin: Point<Pixels>,
    axis: [f32; 2],
    gesture: CanvasGestureKind,
}

impl Drag {
    fn press(&self, cx: &mut AsyncWindowContext) -> anyhow::Result<()> {
        cx.update(|window, cx| {
            dispatch_pointer(
                window,
                MouseDownEvent {
                    button: MouseButton::Left,
                    position: self.grip,
                    click_count: 1,
                    modifiers: Default::default(),
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            )
        })?;
        Ok(())
    }

    fn send_sample(
        &self,
        sample: usize,
        config: &Config,
        late: Duration,
        cx: &mut AsyncWindowContext,
    ) -> anyhow::Result<Point<Pixels>> {
        let position = self.position(sample);
        let input = frame_trace::InputScope::begin(100 + self.mode);
        frame_trace::emit(
            input.id(),
            "benchmark_tick",
            &[
                ("mode", self.mode),
                ("sample", sample as u64),
                ("warmup", u64::from(sample < config.warmup)),
                ("timer_late_ns", late.as_nanos() as u64),
            ],
        );
        frame_trace::emit(
            input.id(),
            "benchmark_pointer",
            &[
                ("x_millipx", (position.x.as_f32() * 1000.) as u64),
                ("y_millipx", (position.y.as_f32() * 1000.) as u64),
            ],
        );
        cx.update(|window, cx| -> anyhow::Result<()> {
            ensure!(
                window.is_visible() && window.is_window_active(),
                "benchmark window lost visibility or focus"
            );
            dispatch_pointer(
                window,
                MouseMoveEvent {
                    position,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
            Ok(())
        })??;
        drop(input);
        Ok(position)
    }

    fn release(&self, position: Point<Pixels>, cx: &mut AsyncWindowContext) -> anyhow::Result<u64> {
        let release = frame_trace::InputScope::begin(200 + self.mode);
        frame_trace::emit(release.id(), "benchmark_release", &[("mode", self.mode)]);
        let release_id = release.id();
        cx.update(|window, cx| {
            dispatch_pointer(
                window,
                MouseUpEvent {
                    button: MouseButton::Left,
                    position,
                    click_count: 1,
                    modifiers: Default::default(),
                }
                .to_platform_input(),
                cx,
            )
        })?;
        drop(release);
        Ok(release_id)
    }

    fn position(&self, sample: usize) -> Point<Pixels> {
        // Reverse without repeating a position at the turn, and keep the
        // displacement away from the drag threshold and neutral pose.
        let phase = (sample % 40).abs_diff(20) as f32 / 20.;
        let distance = 6. + 12. * phase;
        match self.mode {
            TRANSLATE | ANIM_TRANSLATE | KEYFORM_TRANSLATE => {
                self.grip + point(px(distance), px(-distance * 0.5))
            }
            ROTATE | ANIM_ROTATE | KEYFORM_ROTATE => {
                let (sin, cos) = (0.2 + 0.5 * phase).sin_cos();
                let radius = self.grip.x - self.origin.x;
                self.origin + point(radius * cos, radius * sin)
            }
            SCALE_X | ANIM_SCALE_X | KEYFORM_SCALE_X => {
                self.grip + point(px(self.axis[0] * distance), px(self.axis[1] * distance))
            }
            _ => unreachable!(),
        }
    }
}

fn visible_artwork(drawable: &Drawable) -> bool {
    drawable.enabled
        && drawable.visible
        && drawable.renderable
        && drawable.opacity > 0.
        && !drawable.indices.is_empty()
}

fn changed_artwork(before: &zipzi_core::DrawableFrame, after: &zipzi_core::DrawableFrame) -> usize {
    let by_id: HashMap<_, _> = before.drawables.iter().map(|d| (&d.id, d)).collect();
    after
        .drawables
        .iter()
        .filter(|d| {
            visible_artwork(d)
                && by_id
                    .get(&d.id)
                    .is_some_and(|old| old.positions != d.positions)
        })
        .count()
}

fn bone_setup(view: &EditorView, object: &ObjectRef) -> anyhow::Result<BoneLocal> {
    view.editor
        .document()
        .unwrap()
        .skeletal_document()
        .bone(&object.id)
        .map(|bone| bone.setup)
        .context("bone missing from the candidate document")
}

fn candidates<'a>(
    model: &'a zipzi_core::state::DocumentState,
    requested: Option<&str>,
) -> anyhow::Result<Vec<(&'a zipzi_core::skeleton::Bone, usize)>> {
    let mut descendants = HashMap::<&str, usize>::new();
    let mut candidates: Vec<_> = model
        .bone_order()
        .iter()
        .filter_map(|id| model.bone(id))
        .collect();
    for bone in &candidates {
        let mut parent = bone.parent_id.as_deref();
        while let Some(id) = parent {
            *descendants.entry(id).or_default() += 1;
            parent = model.bone(id).and_then(|bone| bone.parent_id.as_deref());
        }
    }
    // Keep source order for ties so randomized import IDs cannot change the target.
    candidates.sort_by_key(|bone| {
        std::cmp::Reverse(descendants.get(bone.id.as_str()).copied().unwrap_or(0))
    });
    if let Some(name) = requested {
        candidates.retain(|bone| bone.name == name);
        ensure!(candidates.len() == 1, "expected one bone named {name:?}");
    }
    Ok(candidates
        .into_iter()
        .map(|bone| {
            (
                bone,
                descendants.get(bone.id.as_str()).copied().unwrap_or(0),
            )
        })
        .collect())
}

fn grips(
    overlay: &zipzi_editor_core::OverlaySnapshot,
    bounds: Bounds<Pixels>,
    modes: [u64; 3],
) -> Option<[Drag; 3]> {
    let absolute = |p: ViewportPoint| bounds.origin + point(px(p.x), px(p.y));
    let in_canvas = |p: Point<Pixels>| {
        p.x >= bounds.left() + px(44.)
            && p.x <= bounds.right() - px(44.)
            && p.y >= bounds.top() + px(52.)
            && p.y <= bounds.bottom() - px(80.)
    };
    let (Some(ring), Some([edge, ..])) = (overlay.bone_ring, overlay.bone_scale_edges) else {
        return None;
    };
    let restrictions = &overlay.bone_handle_restrictions;
    if restrictions.translate.is_some()
        || restrictions.rotate.is_some()
        || restrictions.scale_x.is_some()
    {
        return None;
    }
    let origin = absolute(ring.origin);
    let scale_a = absolute(edge.0);
    let scale_center = scale_a + (absolute(edge.1) - scale_a) * 0.5;
    let drags = [
        Drag {
            mode: modes[0],
            grip: origin,
            origin,
            axis: ring.direction,
            gesture: CanvasGestureKind::Move,
        },
        Drag {
            mode: modes[1],
            grip: origin + point(px(ring.radius), px(0.)),
            origin,
            axis: ring.direction,
            gesture: CanvasGestureKind::Rotate,
        },
        Drag {
            mode: modes[2],
            grip: scale_center,
            origin,
            axis: ring.direction,
            gesture: CanvasGestureKind::Scale,
        },
    ];
    if !drags.iter().all(|drag| {
        in_canvas(drag.grip)
            && [0, 20]
                .into_iter()
                .all(|sample| in_canvas(drag.position(sample)))
    }) {
        return None;
    }
    Some(drags)
}

fn prepare(
    view: &mut EditorView,
    cx: &mut Context<EditorView>,
) -> anyhow::Result<(ObjectRef, [Drag; 3])> {
    let frame = &view.modeling_frame().context("no Modeling frame")?.canvas;
    let scale = frame.transform.scale;
    let metrics = frame.transform.metrics;
    let bounds = view
        .dock
        .as_ref()
        .unwrap()
        .active_viewport()
        .read(cx)
        .benchmark_bounds()
        .context("canvas has no bounds")?;
    let model = view.editor.document().unwrap().skeletal_document();
    let requested = std::env::var("ZIPZI_BENCH_BONE").ok();
    for (bone, descendants) in candidates(&model, requested.as_deref())? {
        let object = ObjectRef::new(ObjectKind::Bone, &bone.id);
        if view.editor.document().unwrap().property_scope(&object) != PropertyScope::Object {
            continue;
        }
        view.editor
            .execute(EditorCommand::SelectObject(object.clone()))?;
        let overlay = view.editor.overlay();
        let Some(drags) = grips(&overlay, bounds, [TRANSLATE, ROTATE, SCALE_X]) else {
            continue;
        };
        let baseline = view.editor.evaluated_frame().context("no setup pose")?;
        let trace = PathBuf::from(std::env::var_os("ZIPZI_FRAME_TRACE").unwrap());
        let fixture = serde_json::json!({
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
            trace.with_file_name("bone-fixture.json"),
            serde_json::to_vec_pretty(&fixture)?,
        )?;
        view.redraw(cx);
        return Ok((object, drags));
    }
    anyhow::bail!("no setup-pose bone with all grips in the canvas (requested {requested:?})")
}

async fn wait_for_preview(
    view: &WeakEntity<EditorView>,
    cx: &mut AsyncWindowContext,
) -> anyhow::Result<()> {
    let executor = cx.background_executor().clone();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !view.update_in(cx, |view, _, _| deformation::frame_ready(view))? {
        ensure!(
            Instant::now() < deadline,
            "timed out waiting for the current bone preview"
        );
        executor.timer(Duration::from_millis(5)).await;
    }
    Ok(())
}

pub(super) async fn run(
    view: &WeakEntity<EditorView>,
    cx: &mut AsyncWindowContext,
    config: &Config,
) -> anyhow::Result<()> {
    wait_for_preview(view, cx).await?;
    let (object, drags) = view.update_in(cx, |view, _, cx| prepare(view, cx))??;
    run_modeling_drags(view, cx, config, &object, &drags, None).await
}

async fn run_modeling_drags(
    view: &WeakEntity<EditorView>,
    cx: &mut AsyncWindowContext,
    config: &Config,
    object: &ObjectRef,
    drags: &[Drag; 3],
    binding: Option<(&str, &[String])>,
) -> anyhow::Result<()> {
    let local = |view: &EditorView| match binding {
        Some((id, samples)) => parameter::bone_keyform_local(view, id, samples),
        None => bone_setup(view, object),
    };
    let executor = cx.background_executor().clone();
    let interval = Duration::from_secs_f64(1. / f64::from(config.hz));
    for drag in drags {
        wait_for_preview(view, cx).await?;
        executor.timer(Duration::from_millis(250)).await;
        let (baseline, setup, undo_count) =
            view.update_in(cx, |view, _, _| -> anyhow::Result<_> {
                Ok((
                    view.editor.evaluated_frame().unwrap(),
                    local(view)?,
                    view.editor.document().unwrap().history_lengths().0,
                ))
            })??;
        drag.press(cx)?;
        let capture = view.update_in(cx, |view, _, _| -> anyhow::Result<_> {
            ensure!(
                view.edit_error.is_none()
                    && view.editor.overlay().active_gesture == Some(drag.gesture),
                "mode {} did not capture the intended bone grip: {:?}",
                drag.mode,
                view.edit_error
            );
            let capture = view
                .editor
                .current_viewport_interaction()
                .context("bone drag was not captured")?;
            ensure!(
                view.editor.document().unwrap().context().selection.as_ref() == Some(object),
                "bone drag captured a different object"
            );
            Ok(capture)
        })??;

        // Real pointer motion can start below the drag threshold. Exercise the
        // captured surface's redraw before measuring pose-changing inputs.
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
                    && !document.has_pending_edit()
                    && document.history_lengths().0 == undo_count
                    && local(view)? == setup,
                "mode {} changed the pose, history or capture below the drag threshold",
                drag.mode
            );
            Ok(())
        })??;

        let mut deadline = Instant::now() + interval;
        let mut position = drag.grip;
        let mut candidate = setup;
        for sample in 0..config.samples + config.warmup {
            executor
                .timer(deadline.saturating_duration_since(Instant::now()))
                .await;
            let late = Instant::now().saturating_duration_since(deadline);
            position = drag.send_sample(sample, config, late, cx)?;
            let next = view.update_in(cx, |view, _, _| -> anyhow::Result<BoneLocal> {
                ensure!(
                    view.edit_error.is_none() && view.editor.viewport_interaction_valid(capture),
                    "mode {} sample {sample}: bone drag interrupted: {:?}",
                    drag.mode,
                    view.edit_error
                );
                local(view)
            })??;
            ensure!(
                next != candidate,
                "mode {} sample {sample}: bone candidate did not change",
                drag.mode
            );
            candidate = next;
            deadline += interval;
            if deadline < Instant::now() {
                deadline = Instant::now() + interval;
            }
        }

        let release_id = drag.release(position, cx)?;
        wait_for_preview(view, cx).await?;
        frame_trace::emit(release_id, "benchmark_settled", &[("mode", drag.mode)]);

        view.update_in(cx, |view, _, cx| -> anyhow::Result<()> {
            let document = view.editor.document().unwrap();
            ensure!(
                view.edit_error.is_none()
                    && view.editor.current_viewport_interaction().is_none()
                    && !document.has_pending_edit()
                    && document.history_lengths().0 == undo_count + 1,
                "mode {} did not commit exactly one edit: {:?}",
                drag.mode,
                view.edit_error
            );
            let edited = local(view)?;
            let changed_channel = match drag.mode {
                TRANSLATE | KEYFORM_TRANSLATE => edited.x != setup.x || edited.y != setup.y,
                ROTATE | KEYFORM_ROTATE => edited.rotation != setup.rotation,
                SCALE_X | KEYFORM_SCALE_X => edited.scale_x != setup.scale_x,
                _ => unreachable!(),
            };
            ensure!(
                changed_channel && edited == candidate,
                "mode {} did not change the intended bone channel",
                drag.mode
            );
            let after = view.editor.evaluated_frame().unwrap();
            let changed_drawables = changed_artwork(&baseline, &after);
            ensure!(
                changed_drawables > 0,
                "mode {} did not change visible artwork geometry",
                drag.mode
            );
            view.editor.execute(EditorCommand::Undo)?;
            let document = view.editor.document().unwrap();
            ensure!(
                document.history_lengths().0 == undo_count && local(view)? == setup,
                "mode {} did not restore its original pose on undo",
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
