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
    MiddleDown,
    MiddleDrag,
    MiddleUp,
    Drag,
    Hover,
    Up,
}

fn pointer(h: &mut Harness, event: Pointer, location: ViewportPoint) -> anyhow::Result<()> {
    h.cx.update_window(h.window, |_, window, cx| {
        let position =
            window.find("canvas-body").bounds().origin + point(px(location.x), px(location.y));
        let button = if matches!(
            event,
            Pointer::MiddleDown | Pointer::MiddleDrag | Pointer::MiddleUp
        ) {
            MouseButton::Middle
        } else {
            MouseButton::Left
        };
        let input = match event {
            Pointer::Down | Pointer::MiddleDown => MouseDownEvent {
                button,
                position,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            Pointer::Drag | Pointer::MiddleDrag | Pointer::Hover => MouseMoveEvent {
                position,
                pressed_button: (!matches!(event, Pointer::Hover)).then_some(button),
                modifiers: Default::default(),
            }
            .to_platform_input(),
            Pointer::Up | Pointer::MiddleUp => MouseUpEvent {
                button,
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

fn center_rig(h: &mut Harness, zoom: f32) -> anyhow::Result<()> {
    update(h, |view, _, cx| -> anyhow::Result<()> {
        let binding = view.editor.primary_viewport_binding().unwrap();
        view.editor.set_viewport_zoom(binding, zoom, None)?;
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
    h.wait_for_frame()
}

pub(super) fn run(directory: &std::path::Path) -> anyhow::Result<()> {
    const FRONT_ID: &str = "cd410a05-8914-48b9-a99c-6a09f169c3cc";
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
    for segment in [
        ModelPoint { x: 60., y: 100. },
        ModelPoint { x: 110., y: 100. },
        ModelPoint { x: 165., y: 100. },
    ]
    .windows(2)
    {
        let (start, end) = h.view.read_with(&h.cx, |view, _| {
            let transform = view.modeling_frame().unwrap().canvas.transform;
            (
                transform.to_viewport(segment[0]),
                transform.to_viewport(segment[1]),
            )
        });
        pointer(&mut h, Pointer::Down, start)?;
        pointer(&mut h, Pointer::Drag, end)?;
        pointer(&mut h, Pointer::Up, end)?;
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
            let root = model.bone(&model.bone_order()[0]).unwrap().clone();
            let mut front = root.clone();
            front.id = FRONT_ID.into();
            front.name = "IK control".into();
            front.length = 0.;
            front.setup.x += 3.;
            commands.create_bone(mesh.part_id.clone().into(), front.clone())?;
            commands.set_bone_properties(
                front,
                Some(zipzi_core::skeleton::BoneDisplay {
                    icon: "ik".into(),
                    icon_size: 1.5,
                    ..Default::default()
                }),
            )?;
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
        view.editor
            .execute(EditorCommand::SelectObject(ObjectRef::new(
                ObjectKind::Bone,
                &model.bone_order()[0],
            )))?;
        view.redraw(cx);
        Ok(())
    })??;
    center_rig(&mut h, 2.)?;
    let modeling_overlay = |h: &Harness| {
        h.view.read_with(&h.cx, |view, _| {
            let binding = view.editor.primary_viewport_binding().unwrap();
            view.editor.overlay_for_viewport(binding)
        })
    };
    let overlay = modeling_overlay(&h);
    let root = overlay.bone_ring.unwrap().origin;
    let press = overlay
        .bones
        .iter()
        .find(|bone| bone.foreground)
        .unwrap()
        .origin;
    ensure!((press.x - root.x - 6.).abs() < 0.01);
    pointer(&mut h, Pointer::Hover, press)?;
    let screenshot = h.capture()?;
    let canvas = h.canvas_image(&screenshot)?;
    let scale =
        h.cx.update_window(h.window, |_, window, _| window.scale_factor())?;
    let pixel = canvas.get_pixel((root.x * scale) as u32, (root.y * scale) as u32);
    ensure!(
        pixel.0[..3] == [255, 0, 0],
        "Expected a red pivot above the foreground IK control, got {pixel:?}"
    );
    screenshot.save(directory.join("rig-modeling-transform.png"))?;
    h.cx.update(|cx| crate::theme::change(gpui_kit::component::ThemeMode::Light, cx));
    h.capture()?
        .save(directory.join("rig-modeling-transform-light.png"))?;
    h.cx.update(|cx| crate::theme::change(gpui_kit::component::ThemeMode::Dark, cx));
    h.wait_for_frame()?;
    let moved = ViewportPoint {
        x: press.x + 12.,
        y: press.y - 6.,
    };
    pointer(&mut h, Pointer::Down, press)?;
    pointer(&mut h, Pointer::Drag, moved)?;
    pointer(&mut h, Pointer::MiddleDown, moved)?;
    pointer(&mut h, Pointer::MiddleDrag, press)?;
    pointer(&mut h, Pointer::MiddleUp, press)?;
    pointer(&mut h, Pointer::Up, moved)?;
    h.wait_for_frame()?;
    let after = modeling_overlay(&h);
    let center = after.bone_ring.unwrap().origin;
    ensure!((center.x - root.x - 12.).abs() < 0.01 && (center.y - root.y + 6.).abs() < 0.01);
    ensure!(after.bones.iter().find(|b| b.foreground).unwrap().origin == press);
    update(&mut h, |view, _, cx| -> anyhow::Result<()> {
        view.editor.execute(EditorCommand::Undo)?;
        view.editor
            .execute(EditorCommand::SelectObject(ObjectRef::new(
                ObjectKind::Bone,
                FRONT_ID,
            )))?;
        view.redraw(cx);
        Ok(())
    })??;
    // Compare only the glyph pixels; the surrounding transform frame changes on either axis.
    let glyph_pixels = |h: &mut Harness| -> anyhow::Result<_> {
        pointer(h, Pointer::Hover, ViewportPoint { x: 20., y: 60. })?;
        let screenshot = h.capture()?;
        let image = h.canvas_image(&screenshot)?;
        let scale =
            h.cx.update_window(h.window, |_, window, _| window.scale_factor())?;
        Ok(image::imageops::crop_imm(
            &image,
            ((press.x - 13.) * scale) as u32,
            ((press.y - 13.) * scale) as u32,
            (26. * scale) as u32,
            (26. * scale) as u32,
        )
        .to_image())
    };
    let initial_glyph = glyph_pixels(&mut h)?;
    let center_pixel =
        initial_glyph.get_pixel(initial_glyph.width() / 2, initial_glyph.height() / 2);
    ensure!(
        center_pixel.0[..3] == [255, 0, 0],
        "Expected a red center on the selected custom IK icon, got {center_pixel:?}"
    );
    initial_glyph.save(directory.join("rig-modeling-selected-icon.png"))?;
    for (edge, dx, dy) in [(0, 24., 0.), (1, 0., -14.)] {
        let overlay = modeling_overlay(&h);
        let (a, b) = overlay.bone_scale_edges.unwrap()[edge];
        let start = ViewportPoint {
            x: (a.x + b.x) * 0.5,
            y: (a.y + b.y) * 0.5,
        };
        let end = ViewportPoint {
            x: start.x + dx,
            y: start.y + dy,
        };
        pointer(&mut h, Pointer::Down, start)?;
        pointer(&mut h, Pointer::Drag, end)?;
        pointer(&mut h, Pointer::Up, end)?;
        let image = glyph_pixels(&mut h)?;
        let scale = h.view.read_with(&h.cx, |view, _| {
            view.editor
                .document()
                .unwrap()
                .skeletal_document()
                .bone(FRONT_ID)
                .unwrap()
                .setup
        });
        ensure!((scale.scale_x - 2.).abs() < 0.01);
        if edge == 0 {
            ensure!(
                scale.scale_y == 1. && image == initial_glyph,
                "Scale X changed glyph pixels"
            );
        } else {
            ensure!(
                (scale.scale_y - 2.).abs() < 0.01 && image != initial_glyph,
                "Scale Y did not resize the glyph"
            );
        }
    }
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
    center_rig(&mut h, 1.)?;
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
    h.capture()?
        .save(directory.join("rig-animation-transform.png"))?;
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
