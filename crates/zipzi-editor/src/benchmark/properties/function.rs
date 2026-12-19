//! Function authoring on a disposable motion in a real window.
use super::*;
use zipzi_core::{function::PropertyKey as StateProperty, skeleton::BoneChannel};
use zipzi_editor_core::{AnimationPreviewMode, PanelKind, TimelineChannelId, TimelineRowId};

pub(in crate::benchmark) async fn run(
    view: &WeakEntity<EditorView>,
    cx: &mut AsyncWindowContext,
    config: &Config,
    kind: &str,
) -> anyhow::Result<()> {
    ensure!(
        matches!(
            kind,
            "property"
                | "property_text"
                | "property_drag"
                | "row"
                | "shortcut"
                | "row_drag"
                | "mesh"
                | "multi"
                | "scale"
                | "rotate"
                | "translate"
        ),
        "unknown Function workload"
    );
    let mesh = matches!(kind, "mesh" | "multi");
    let row = matches!(kind, "row" | "shortcut" | "row_drag");
    let drag = matches!(
        kind,
        "mesh" | "multi" | "rotate" | "translate" | "scale" | "property_drag" | "row_drag"
    );
    let name = std::env::var("ZIPZI_BENCH_TARGET").unwrap_or_else(|_| {
        if mesh {
            "02_body_base"
        } else {
            "c09_nezuko_Root"
        }
        .into()
    });
    let (doc, obj, ch) = view.update_in(cx, |v, w, cx| -> anyhow::Result<_> {
        let e = &mut v.editor;
        let doc = e.active_id().unwrap();
        let model = e.document().unwrap().skeletal_document();
        let obj = if mesh {
            ObjectRef::new(
                ObjectKind::Mesh,
                model
                    .mesh_order()
                    .iter()
                    .find(|id| {
                        model
                            .mesh(id)
                            .is_some_and(|m| m.name == name || m.id == name)
                    })
                    .context("mesh missing")?,
            )
        } else {
            ObjectRef::new(
                ObjectKind::Bone,
                model
                    .bone_order()
                    .iter()
                    .find(|id| {
                        model
                            .bone(id)
                            .is_some_and(|b| b.name == name || b.id == name)
                    })
                    .context("bone missing")?,
            )
        };
        let ch = TimelineChannelId::Property(if mesh {
            StateProperty::MeshGeometry {
                mesh: obj.id.clone(),
            }
        } else {
            StateProperty::Bone {
                bone: obj.id.clone(),
                channel: match kind {
                    "translate" => BoneChannel::X,
                    "scale" => BoneChannel::ScaleX,
                    _ => BoneChannel::Rotation,
                },
            }
        });
        e.create_timeline_motion(doc)?;
        e.set_animation_preview_mode(doc, AnimationPreviewMode::Editing)?;
        e.select_workspace_objects(doc, vec![obj.clone()])?;
        v.dock
            .as_ref()
            .unwrap()
            .show(PanelKind::Properties, None, w, cx);
        v.dock
            .as_ref()
            .unwrap()
            .show(PanelKind::FunctionEditor, None, w, cx);
        v.redraw(cx);
        Ok((doc, obj, ch))
    })??;
    pause(cx, 800).await;
    eprintln!("Function {kind} on {obj:?}");
    #[cfg(target_os = "macos")]
    let control = view.update_in(cx, |v, _, _| {
        v.presentation
            .layer_probe
            .as_ref()
            .and_then(|probe| probe.control())
    })?;
    let id = TimelineRowId::Channel(ch.clone());
    let button = format!("timeline-insert-{id:?}");
    if row {
        show(cx, "motion-key-rotation").await?;
        cx.update(|w, cx| click(w, "motion-key-rotation", cx))??;
        pause(cx, 450).await;
    }
    for i in 0..config.samples + config.warmup {
        let time = (i + 1) as f32 / 30.;
        let history = view.update_in(cx, |v, _, cx| -> anyhow::Result<_> {
            v.editor.seek_timeline(doc, time)?;
            v.editor.select_workspace_objects(doc, vec![obj.clone()])?;
            v.redraw(cx);
            Ok(v.editor.document().unwrap().history_lengths().0)
        })??;
        pause(cx, 260).await;
        if kind.starts_with("property") {
            show(
                cx,
                if kind == "property" {
                    "motion-key-rotation"
                } else {
                    "property-input-rotation"
                },
            )
            .await?;
        }
        if kind == "shortcut" {
            cx.update(|w, cx| click(w, &format!("timeline-label-{id:?}"), cx))??;
            pause(cx, 100).await;
        }
        let mut axis = [1., 0.];
        let mut other = None;
        let start = view.update_in(cx, |v, w, _| -> anyhow::Result<_> {
            ensure!(w.is_window_active() && w.is_visible(), "window inactive");
            ensure!(
                v.editor.motion_field_key_at_head(&ch) != Some(true),
                "already keyed"
            );
            let body = w.try_find("canvas-body").context("no canvas")?.bounds();
            let pos = match kind {
                "property" => w
                    .try_find("motion-key-rotation")
                    .context("no diamond")?
                    .bounds()
                    .center(),
                "property_drag" | "property_text" => w
                    .within("property-input-rotation")
                    .find("slide-number-input")
                    .bounds()
                    .center(),
                "row" | "shortcut" => w
                    .try_find(button.clone())
                    .context("row diamond missing")?
                    .bounds()
                    .center(),
                "row_drag" => {
                    w.try_find(button.clone())
                        .context("row control missing")?
                        .bounds()
                        .center()
                        - point(px(40.), px(0.))
                }
                _ => {
                    let overlay = v.editor.animation_object_overlay(
                        v.animation_frame()
                            .context("missing animation frame")?
                            .state
                            .viewport,
                    );
                    if kind == "scale" {
                        let [edge, ..] = overlay.bone_scale_edges.context("no scale edge")?;
                        axis = overlay.bone_ring.context("no ring")?.direction;
                        return Ok(body.origin
                            + point(
                                px((edge.0.x + edge.1.x) * 0.5),
                                px((edge.0.y + edge.1.y) * 0.5),
                            ));
                    }
                    let p = if mesh {
                        overlay
                            .vertices
                            .iter()
                            .find(|a| {
                                a.editable
                                    && a.position.x > 50.
                                    && a.position.y > 50.
                                    && a.position.x < body.size.width.as_f32() - 50.
                                    && a.position.y < body.size.height.as_f32() - 60.
                            })
                            .context("no vertex")?
                            .position
                    } else {
                        let b = overlay
                            .bones
                            .iter()
                            .find(|b| b.selected)
                            .context("bone not selected")?;
                        b.origin
                    };
                    if kind == "multi" {
                        let q = overlay
                            .vertices
                            .iter()
                            .find(|v| {
                                v.editable
                                    && (v.position.x - p.x).hypot(v.position.y - p.y) > 16.
                                    && (v.position.x - p.x).hypot(v.position.y - p.y) < 80.
                            })
                            .context("no second point")?
                            .position;
                        other = Some(body.origin + point(px(q.x), px(q.y)));
                    }
                    body.origin + point(px(p.x + if kind == "rotate" { 24. } else { 0. }), px(p.y))
                }
            };
            Ok(pos)
        })??;
        if let Some(second) = other {
            cx.update(|w, cx| {
                pointer(w, start, 0, cx);
                pointer(w, start, 2, cx);
            })?;
            pause(cx, 90).await;
            cx.update(|w, cx| {
                dispatch_pointer(
                    w,
                    MouseDownEvent {
                        position: second,
                        button: MouseButton::Left,
                        click_count: 1,
                        first_mouse: false,
                        modifiers: gpui_kit::Modifiers {
                            shift: true,
                            ..Default::default()
                        },
                    }
                    .to_platform_input(),
                    cx,
                );
                pointer(w, second, 2, cx);
            })?;
            pause(cx, 90).await;
            ensure!(
                view.update_in(cx, |v, _, _| v.editor.canvas_components().len())? == 2,
                "multi selection failed"
            );
        }
        cx.update(|w, cx| pointer(w, start, 3, cx))?;
        pause(cx, 60).await;
        let marker = frame_trace::next_id();
        let emit = |s| {
            frame_trace::emit(
                marker,
                s,
                &[("sample", i as u64), ("warmup", (i < config.warmup) as u64)],
            )
        };
        emit("function_begin");
        if drag {
            cx.update(|w, cx| pointer(w, start, 0, cx))?;
            let mut pos = start;
            let begin = Instant::now();
            for j in 1..=18 {
                // Yield even after a missed deadline so worker results can reach the window.
                let deadline = begin + Duration::from_secs_f64(j as f64 / config.hz as f64);
                cx.background_executor()
                    .timer(
                        deadline
                            .saturating_duration_since(Instant::now())
                            .max(Duration::from_millis(1)),
                    )
                    .await;
                let scope = frame_trace::InputScope::begin(119);
                frame_trace::emit(
                    scope.id(),
                    "benchmark_tick",
                    &[
                        ("mode", 9),
                        (
                            "timer_late_ns",
                            Instant::now()
                                .saturating_duration_since(deadline)
                                .as_nanos() as u64,
                        ),
                        ("sample", (i * 18 + j) as u64),
                        ("warmup", (i < config.warmup) as u64),
                    ],
                );
                #[cfg(target_os = "macos")]
                if let Some(control) = &control {
                    control.tick(scope.id());
                }
                let d = (j as f32 + 4.) * if i % 2 == 0 { 1. } else { -1. };
                pos = start
                    + if kind == "rotate" {
                        point(px(0.), px(d))
                    } else {
                        point(px(d * axis[0]), px(d * axis[1]))
                    };
                cx.update(|w, cx| pointer(w, pos, 1, cx))?;
            }
            let active = view.update_in(cx, |v, _, _| v.editor.timeline_edit().is_some())?;
            emit("function_release");
            cx.update(|w, cx| pointer(w, pos, 2, cx))?;
            ensure!(active, "no draft {kind} at {start:?}");
        } else {
            let scope = frame_trace::InputScope::begin(119);
            frame_trace::emit(
                scope.id(),
                "benchmark_tick",
                &[
                    ("mode", 9),
                    ("sample", i as u64),
                    ("warmup", (i < config.warmup) as u64),
                    ("timer_late_ns", 0),
                ],
            );
            if kind == "property_text" {
                fill(
                    cx,
                    "property-input-rotation",
                    if i % 2 == 0 { "12" } else { "8" },
                    true,
                )
                .await?;
            } else {
                cx.update(|w, cx| {
                    if kind == "shortcut" {
                        key(w, "k", cx)
                    } else {
                        pointer(w, start, 0, cx);
                        pointer(w, start, 2, cx)
                    }
                })?;
            }
        }
        emit("function_end");
        pause(cx, 320).await;
        view.update_in(cx, |v, _, _| -> anyhow::Result<()> {
            let e = &v.editor;
            let after = e.document().unwrap().history_lengths().0;
            ensure!(
                e.motion_field_key_at_head(&ch) == Some(true)
                    && (e.animation().unwrap().edit_time - time).abs() < 0.001
                    && after == history + 1
                    && e.timeline_edit().is_none(),
                "sample {i}: key {:?}, history {history}->{after}, error {:?}",
                e.motion_field_key_at_head(&ch),
                v.feedback.error
            );
            Ok(())
        })??;
        emit("function_verified");
    }
    Ok(())
}
