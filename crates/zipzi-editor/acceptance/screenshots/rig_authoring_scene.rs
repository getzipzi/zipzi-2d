//! Native GPUI input with the production Metal worker and image acceptance.
use super::super::{
    fixture,
    harness::{Harness, update},
};
use anyhow::ensure;
use gpui_kit::{
    InputEvent as _, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, point, px,
    test::TestWindowExt,
};
use zipzi_core::skeleton::{BoneInfluence, MeshSkinInfluence, MeshSkinVertex, MeshSkinning};
use zipzi_editor_core::{
    AnimationCanvasTool, Editor, EditorCommand, ModelPoint, ObjectKind, ObjectRef, ViewportPoint,
};

#[derive(Clone, Copy)]
enum Pointer {
    Down,
    Drag,
    Hover,
    Up,
}

fn pointer(h: &mut Harness, event: Pointer, location: ViewportPoint) -> anyhow::Result<()> {
    h.cx.update_window(h.window, |_, window, cx| {
        let position =
            window.find("canvas-body").bounds().origin + point(px(location.x), px(location.y));
        let input = match event {
            Pointer::Down => MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            Pointer::Drag | Pointer::Hover => MouseMoveEvent {
                position,
                pressed_button: matches!(event, Pointer::Drag).then_some(MouseButton::Left),
                modifiers: Default::default(),
            }
            .to_platform_input(),
            Pointer::Up => MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers: Default::default(),
                click_count: 1,
            }
            .to_platform_input(),
        };
        window.dispatch_event(input, cx);
        window.render_frame(cx);
    })?;
    Ok(())
}

fn click(h: &mut Harness, location: ViewportPoint) -> anyhow::Result<()> {
    pointer(h, Pointer::Down, location)?;
    pointer(h, Pointer::Up, location)
}

pub(super) fn run(directory: &std::path::Path) -> anyhow::Result<()> {
    let mut h = Harness::with_size(1260., 820.)?;
    let (document, _assets) = fixture::cropped_alpha_document()?;
    let initial = document.skeletal_document();
    let mut mesh = initial.mesh(&initial.mesh_order()[0]).unwrap().clone();
    for point in &mut mesh.base_positions {
        point.x = (point.x - 128.) * 0.35 + 110.;
        point.y = (point.y - 128.) * 0.35 + 100.;
    }
    let part = ObjectRef::new(ObjectKind::Part, &mesh.part_id);
    update(&mut h, |view, window, cx| -> anyhow::Result<()> {
        window.activate_window();
        view.replace_editor(Editor::from_document(document), cx);
        view.editor.execute(EditorCommand::SelectObject(part))?;
        view.refresh_document(window, cx);
        Ok(())
    })??;
    h.wait_for_frame()?;
    h.cx.update_window(h.window, |_, window, cx| {
        window.click("draw-bone-chain", cx)
    })?;
    for p in [
        ModelPoint { x: 60., y: 100. },
        ModelPoint { x: 110., y: 100. },
        ModelPoint { x: 165., y: 100. },
    ] {
        let position = h.view.read_with(&h.cx, |view, _| {
            view.modeling_frame()
                .unwrap()
                .canvas
                .transform
                .to_viewport(p)
        });
        click(&mut h, position)?;
        h.wait_for_frame()?;
    }
    h.cx.update_window(h.window, |_, window, cx| window.press("escape", cx))?;
    update(&mut h, |view, _, cx| -> anyhow::Result<()> {
        let document = view.editor.document().unwrap();
        let model = document.skeletal_document();
        let rig = model.prepared_rig().unwrap().unwrap();
        ensure!(
            model.bone_order().len() == 2,
            "Expected both confirmed segments"
        );
        let host = view.editor.runtime_host();
        let session = document.runtime_session_id();
        let client = host.write().register_client()?;
        fixture::publish_host(&host, client, session, "Bind cuff", |commands| {
            commands.replace_mesh(mesh.clone())?;
            commands.set_mesh_skinning(
                &mesh.id,
                Some(MeshSkinning {
                    vertices: mesh
                        .vertex_ids
                        .iter()
                        .zip(&mesh.base_positions)
                        .map(|(&vertex_id, &local)| MeshSkinVertex {
                            vertex_id,
                            influences: model
                                .bone_order()
                                .iter()
                                .zip(rig.setup_worlds())
                                .enumerate()
                                .map(|(i, (bone, world))| {
                                    let [x, y] = world
                                        .inverse_point([local.x.into(), local.y.into()])
                                        .unwrap();
                                    MeshSkinInfluence {
                                        id: i as u32,
                                        bind: BoneInfluence {
                                            bone_id: bone.clone(),
                                            weight: 0.5,
                                            local: zipzi_core::Vec2::new(x as f32, y as f32),
                                        },
                                    }
                                })
                                .collect(),
                        })
                        .collect(),
                }),
            )
        })?;
        view.editor.sync_runtime()?;
        view.redraw(cx);
        Ok(())
    })??;
    h.cx.update_window(h.window, |_, window, cx| {
        window.click("workspace-animation", cx)
    })?;
    update(&mut h, |view, _, cx| -> anyhow::Result<()> {
        view.editor
            .create_timeline_motion(view.editor.active_id().unwrap())?;
        view.redraw(cx);
        Ok(())
    })??;
    h.wait_for_frame()?;
    update(&mut h, |view, _, cx| -> anyhow::Result<()> {
        let binding = view.editor.primary_viewport_binding().unwrap();
        view.editor.set_viewport_zoom(binding, 1., None)?;
        let metrics = view.editor.viewport_metrics(binding.viewport).unwrap();
        let state = view
            .editor
            .viewport_state(binding.document, binding.viewport)
            .unwrap();
        let transform = zipzi_editor_core::ViewportTransform::new(metrics, state.view).unwrap();
        let center = transform.to_viewport(ModelPoint { x: 110., y: 100. });
        view.editor.pan_viewport(
            binding,
            ViewportPoint {
                x: metrics.width / 2. - center.x,
                y: metrics.height / 2. - center.y,
            },
        )?;
        view.redraw(cx);
        Ok(())
    })??;
    h.wait_for_frame()?;
    h.cx.update_window(h.window, |_, window, cx| {
        window.click("animation-pose-tool", cx)
    })?;
    h.wait_for_frame()?;
    let (bone_frame, origin) = h.view.read_with(&h.cx, |view, _| {
        let frame = view.animation_frame().unwrap();
        let identity = frame.state.viewport;
        (
            identity,
            view.editor.animation_pose_overlay(identity).bones[1].origin,
        )
    });
    let before_hover = h.capture()?;
    pointer(&mut h, Pointer::Hover, origin)?;
    ensure!(h.view.read_with(&h.cx, |view, _| {
        view.animation_frame().unwrap().state.viewport == bone_frame
            && view.editor.animation_pose_overlay(bone_frame).bones[1].hovered
    }));
    let hovered = h.capture()?;
    ensure!(h.canvas_image(&before_hover)? != h.canvas_image(&hovered)?);
    hovered.save(directory.join("rig-authoring-bone-hover.png"))?;
    pointer(
        &mut h,
        Pointer::Hover,
        ViewportPoint {
            x: -20.,
            y: origin.y,
        },
    )?;
    ensure!(h.view.read_with(&h.cx, |view, _| {
        view.editor
            .animation_pose_overlay(bone_frame)
            .bones
            .iter()
            .all(|bone| !bone.hovered)
    }));
    click(&mut h, origin)?;
    pointer(
        &mut h,
        Pointer::Down,
        ViewportPoint {
            x: origin.x + 24.,
            y: origin.y,
        },
    )?;
    pointer(
        &mut h,
        Pointer::Drag,
        ViewportPoint {
            x: origin.x + 24.,
            y: origin.y - 12.,
        },
    )?;
    h.wait_for_frame()?;
    pointer(
        &mut h,
        Pointer::Up,
        ViewportPoint {
            x: origin.x + 24.,
            y: origin.y - 18.,
        },
    )?;
    h.wait_for_frame()?;
    h.cx.update_window(h.window, |_, window, cx| {
        window.click("animation-vertices-tool", cx)
    })?;
    h.wait_for_frame()?;
    let position = h.view.read_with(&h.cx, |view, _| -> anyhow::Result<_> {
        ensure!(view.editor.animation_canvas_tool() == AnimationCanvasTool::Vertices);
        let shown = view.animation_frame().unwrap();
        let vertices = shown
            .state
            .geometry
            .as_ref()
            .and_then(|geometry| geometry.mesh_vertices(&mesh.id))
            .ok_or_else(|| anyhow::anyhow!("Wait for the shown mesh geometry"))?;
        let (a, b, c) = (vertices[0].1, vertices[1].1, vertices[2].1);
        Ok(shown.state.transform.to_viewport(ModelPoint {
            x: (a.x + b.x + c.x) / 3.,
            y: (a.y + b.y + c.y) / 3.,
        }))
    })?;
    click(&mut h, position)?;
    let vertex_id = h.view.read_with(&h.cx, |view, _| -> anyhow::Result<_> {
        let frame = view.animation_frame().unwrap();
        let metrics = frame.state.transform.metrics;
        let overlay = view.editor.animation_pose_overlay(frame.state.viewport);
        let margin = |p: ViewportPoint| {
            p.x.min(metrics.width - p.x)
                .min(p.y)
                .min(metrics.height - p.y)
        };
        overlay
            .vertices
            .iter()
            .filter(|v| margin(v.position) > 38.)
            .max_by(|a, b| margin(a.position).total_cmp(&margin(b.position)))
            .map(|v| v.id)
            .ok_or_else(|| anyhow::anyhow!("No cuff vertex within the viewport margins"))
    })?;
    let vertex = |h: &Harness| {
        h.view.read_with(&h.cx, |view, _| {
            let frame = view.animation_frame().unwrap();
            view.editor
                .animation_pose_overlay(frame.state.viewport)
                .vertices
                .iter()
                .find(|vertex| vertex.id == vertex_id)
                .unwrap()
                .position
        })
    };
    let from = vertex(&h);
    click(&mut h, from)?;
    ensure!(
        h.view.read_with(&h.cx, |view, _| view
            .editor
            .animation_mesh_influences()
            .len())
            == 2,
        "Could not select the shown cuff vertex"
    );
    h.cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("animation-mesh-influence", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })?;
    ensure!(h.view.read_with(&h.cx, |view, _| {
        view.editor
            .animation_mesh_influences()
            .iter()
            .any(|i| i.selected)
    }));
    pointer(&mut h, Pointer::Down, from)?;
    let mut input_times = Vec::new();
    for i in 1..=8 {
        let start = std::time::Instant::now();
        pointer(
            &mut h,
            Pointer::Drag,
            ViewportPoint {
                x: from.x + 3. * i as f32,
                y: from.y - 2.,
            },
        )?;
        h.wait_for_frame()?;
        input_times.push(start.elapsed());
    }
    let target = ViewportPoint {
        x: from.x + 25.,
        y: from.y - 3.,
    };
    pointer(&mut h, Pointer::Up, target)?;
    h.wait_for_frame()?;
    let shown = vertex(&h);
    ensure!((shown.x - target.x).hypot(shown.y - target.y) < 0.01);
    let history = h.view.read_with(&h.cx, |view, _| {
        view.editor.document().unwrap().history_lengths()
    });
    pointer(&mut h, Pointer::Down, shown)?;
    pointer(
        &mut h,
        Pointer::Drag,
        ViewportPoint {
            x: shown.x + 14.,
            y: shown.y,
        },
    )?;
    h.wait_for_frame()?;
    h.cx.update_window(h.window, |_, window, cx| window.press("escape", cx))?;
    h.wait_for_frame()?;
    ensure!(
        vertex(&h) == shown,
        "Escape did not restore the shown vertex"
    );
    ensure!(
        h.view.read_with(&h.cx, |view, _| view
            .editor
            .document()
            .unwrap()
            .history_lengths())
            == history
    );
    h.capture()?.save(directory.join("rig-authoring.png"))?;
    println!("Rig authoring Metal input-to-presentation: {input_times:?}");
    Ok(())
}
