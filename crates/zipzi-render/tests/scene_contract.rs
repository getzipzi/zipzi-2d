use std::collections::HashMap;
use std::sync::Arc;
use zipzi_core::evaluation::{Drawable, DrawableFrame, OffscreenFrame, RenderCommand};
use zipzi_core::types::Vec2;
use zipzi_render::{MaskId, MeshId, ScenePlan, TargetId, TargetItem, TextureInfo};

fn textures() -> HashMap<String, TextureInfo> {
    HashMap::from([(
        "atlas".into(),
        TextureInfo {
            width: 16,
            height: 16,
        },
    )])
}
fn mesh(id: &str) -> Drawable {
    Drawable {
        id: id.into(),
        texture_asset_id: "atlas".into(),
        positions: vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)],
        uvs: Arc::from([Vec2::default(); 3]),
        indices: Arc::from([0, 1, 2]),
        ..Default::default()
    }
}
fn frame() -> DrawableFrame {
    DrawableFrame {
        drawables: vec![
            mesh("root-before"),
            mesh("source"),
            mesh("child"),
            mesh("root-after"),
        ],
        offscreens: vec![OffscreenFrame {
            id: "group".into(),
            enabled: true,
            opacity: 1.,
            masks: vec!["source".into()],
            ..Default::default()
        }],
        render_plan: vec![
            RenderCommand::DrawMesh {
                mesh_id: "root-before".into(),
            },
            RenderCommand::BeginOffscreen {
                offscreen_id: "group".into(),
            },
            RenderCommand::DrawMesh {
                mesh_id: "source".into(),
            },
            RenderCommand::DrawMesh {
                mesh_id: "child".into(),
            },
            RenderCommand::EndOffscreen {
                offscreen_id: "group".into(),
            },
            RenderCommand::DrawMesh {
                mesh_id: "root-after".into(),
            },
        ],
        ..Default::default()
    }
}

#[test]
fn targets_preserve_order_and_mask_inputs_do_not_depend_on_their_color_target() {
    let mut frame = frame();
    frame.drawables[1].visible = false;
    frame.drawables[1].opacity = 0.;
    frame.drawables[2].raw_blend_mode = Some(0);
    let mut scene = ScenePlan::default();
    scene.update(&frame, &textures()).unwrap();
    assert_eq!(
        scene.targets()[0].items,
        vec![
            TargetItem::Draw(MeshId(0)),
            TargetItem::Composite(TargetId(1)),
            TargetItem::Draw(MeshId(3))
        ]
    );
    assert_eq!(
        scene.targets()[1].items,
        vec![TargetItem::Draw(MeshId(1)), TargetItem::Draw(MeshId(2))]
    );
    assert_eq!(scene.targets()[1].parent, TargetId::MAIN);
    assert_eq!(scene.targets()[1].mask, Some(MaskId(0)));
    assert_eq!(scene.masks()[0].sources, vec![MeshId(1)]);
    assert!(scene.meshes()[2].reads_destination);
    assert!(scene.targets()[1].active);
    assert_eq!(scene.masks()[0].bounds.position, Vec2::new(0., 0.));
    assert_eq!(scene.masks()[0].bounds.size, Vec2::new(1., 1.));
}

#[test]
fn masks_share_logical_identity_across_consumers_and_ignore_duplicate_sources() {
    let mut frame = frame();
    frame.drawables[0].masks = vec!["source".into(), "source".into()];
    frame.drawables[2].masks = vec!["source".into()];
    let mut scene = ScenePlan::default();
    scene.update(&frame, &textures()).unwrap();
    assert_eq!(scene.masks().len(), 1);
    assert_eq!(scene.meshes()[0].mask, scene.meshes()[2].mask);
    assert_eq!(scene.meshes()[2].mask, scene.targets()[1].mask);
    assert_ne!(scene.meshes()[0].target, scene.meshes()[2].target);
    assert_eq!(scene.masks()[0].sources, vec![MeshId(1)]);
}

#[test]
fn frame_updates_change_dynamic_order_bounds_and_activity_without_retaining_frame() {
    let mut scene = ScenePlan::default();
    let mut frame = frame();
    scene.update(&frame, &textures()).unwrap();
    let name_storage = scene.meshes()[0].id.as_ptr();
    let item_storage = scene.targets()[0].items.as_ptr();
    frame.drawables[1].positions[1].x = 2.;
    frame.render_plan.swap(0, 5);
    frame.offscreens[0].opacity = 0.;
    let published = Arc::new(frame);
    scene.update(&published, &textures()).unwrap();
    assert_eq!(Arc::strong_count(&published), 1);
    assert!(Arc::try_unwrap(published).is_ok());
    assert_eq!(scene.meshes()[0].id.as_ptr(), name_storage);
    assert_eq!(scene.targets()[0].items.as_ptr(), item_storage);
    assert_eq!(scene.targets()[0].items[0], TargetItem::Draw(MeshId(3)));
    assert_eq!(scene.masks()[0].bounds.size.x, 2.);
    assert_eq!(scene.active_target_count(), 0);
}

#[test]
fn rejected_inputs_preserve_the_last_valid_scene_and_replacement_resolves_new_slots() {
    let mut scene = ScenePlan::default();
    let mut frame = frame();
    scene.update(&frame, &textures()).unwrap();
    let old_items = scene.targets()[0].items.clone();
    frame.drawables[0].id = "replacement".into(); // render stream is now dangling
    assert!(scene.update(&frame, &textures()).is_err());
    assert_eq!(scene.targets()[0].items, old_items);
    assert_eq!(scene.meshes()[0].id, "root-before");
    frame.render_plan[0] = RenderCommand::DrawMesh {
        mesh_id: "replacement".into(),
    };
    frame.drawables.swap(0, 3);
    scene.update(&frame, &textures()).unwrap();
    assert!(scene.mesh_id("root-before").is_none());
    assert_eq!(scene.mesh_id("replacement"), Some(MeshId(3)));
    assert_eq!(scene.targets()[0].items[0], TargetItem::Draw(MeshId(3)));
}

#[test]
fn flat_fallback_preserves_ties_and_empty_model_is_valid() {
    let mut frame = frame();
    frame.offscreens.clear();
    frame.render_plan.clear();
    frame.drawables[0].render_order = 3;
    let mut scene = ScenePlan::default();
    scene.update(&frame, &textures()).unwrap();
    assert_eq!(
        scene.targets()[0].items,
        vec![
            TargetItem::Draw(MeshId(1)),
            TargetItem::Draw(MeshId(2)),
            TargetItem::Draw(MeshId(3)),
            TargetItem::Draw(MeshId(0))
        ]
    );
    frame.drawables.clear();
    scene.update(&frame, &textures()).unwrap();
    assert!(scene.targets()[0].items.is_empty());
    assert!(scene.masks().is_empty());
}

#[test]
fn group_bounds_follow_nesting_order_and_exclude_hidden_mask_sources() {
    let mut f = frame();
    f.drawables[1].visible = false;
    for p in &mut f.drawables[1].positions {
        p.x += 1000.;
    }
    f.offscreens[0].parent_offscreen_id = Some("outer".into());
    f.offscreens.push(OffscreenFrame {
        id: "outer".into(),
        enabled: true,
        opacity: 1.,
        ..Default::default()
    });
    f.render_plan.insert(
        1,
        zipzi_core::evaluation::RenderCommand::BeginOffscreen {
            offscreen_id: "outer".into(),
        },
    );
    f.render_plan.insert(
        6,
        zipzi_core::evaluation::RenderCommand::EndOffscreen {
            offscreen_id: "outer".into(),
        },
    );
    let mut scene = ScenePlan::default();
    scene.update(&f, &textures()).unwrap();
    assert_eq!(scene.targets()[1].bounds.position, Vec2::new(0., 0.));
    assert_eq!(scene.targets()[1].bounds.size, Vec2::new(1., 1.));
    assert_eq!(scene.targets()[2].bounds, scene.targets()[1].bounds);
    assert_eq!(scene.masks()[0].bounds.position, Vec2::new(1000., 0.));
}

#[test]
fn color_layout_counts_live_nested_targets_and_reuses_equal_crops() {
    use zipzi_render::{color_layout, item_reads_destination, Affine2, ViewportConfig};

    let mut frame = frame();
    for point in &mut frame.drawables[0].positions {
        point.x += 2.;
    }
    frame.drawables[2].raw_blend_mode = Some(0);
    frame.offscreens[0].parent_offscreen_id = Some("outer".into());
    frame.offscreens.push(OffscreenFrame {
        id: "outer".into(),
        enabled: true,
        opacity: 1.,
        ..Default::default()
    });
    frame.render_plan.insert(
        1,
        RenderCommand::BeginOffscreen {
            offscreen_id: "outer".into(),
        },
    );
    frame.render_plan.insert(
        6,
        RenderCommand::EndOffscreen {
            offscreen_id: "outer".into(),
        },
    );
    let sibling = OffscreenFrame {
        id: "sibling".into(),
        enabled: true,
        opacity: 1.,
        ..Default::default()
    };
    frame.offscreens.push(sibling);
    frame.render_plan.insert(
        7,
        RenderCommand::BeginOffscreen {
            offscreen_id: "sibling".into(),
        },
    );
    frame.render_plan.push(RenderCommand::EndOffscreen {
        offscreen_id: "sibling".into(),
    });
    let view = ViewportConfig {
        transform: Affine2 {
            a: Vec2::new(8., 0.),
            b: Vec2::new(0., 8.),
            origin: Vec2::new(10., 12.),
        },
        target_extent: Vec2::new(64., 64.),
        mask_scale: 1.,
    };
    let direct = |frame: &_, scene: &_, main, global| {
        color_layout(scene, view, (64, 64), main, global, |item| {
            item_reads_destination(scene, frame, item)
        })
        .unwrap()
    };
    let mut scene = ScenePlan::default();
    scene.update(&frame, &textures()).unwrap();
    let local = direct(&frame, &scene, false, false);
    let crop_bytes = 8 * 8 * 4;
    assert_eq!(local.bytes, 3 * crop_bytes);
    for layout in &local.surfaces[1..] {
        assert_eq!(layout.size, (8, 8));
        assert_eq!(layout.screen_origin, view.transform.origin);
        assert_eq!(layout.transform.origin, Vec2::default());
    }
    assert_eq!(
        direct(&frame, &scene, true, false).bytes,
        64 * 64 * 4 + local.bytes
    );
    assert_eq!(direct(&frame, &scene, false, true).bytes, 3 * 24 * 8 * 4);

    frame.offscreens[1].opacity = 0.;
    scene.update(&frame, &textures()).unwrap();
    assert_eq!(scene.active_target_count(), 1);
    assert_eq!(direct(&frame, &scene, false, false).bytes, crop_bytes);
}

#[test]
fn unavailable_geometry_slots_need_no_texture_and_never_fall_back_to_color_draws() {
    let mut pending = mesh("pending");
    pending.texture_asset_id.clear();
    pending.renderable = false;
    let mut user = mesh("masked");
    user.masks = vec![pending.id.clone()];
    user.renderable = false;
    let mut frame = DrawableFrame {
        drawables: vec![pending, user],
        ..Default::default()
    };
    let mut scene = ScenePlan::default();
    scene
        .update(&frame, &HashMap::<String, TextureInfo>::new())
        .unwrap();
    assert_eq!(scene.meshes().len(), 2);
    assert!(scene.targets()[0].items.is_empty());
    assert!(scene.masks().is_empty());
    // A later valid projection changes availability without changing source slots.
    frame.drawables[0].texture_asset_id = "atlas".into();
    frame.drawables[0].renderable = true;
    frame.drawables[1].renderable = true;
    scene.update(&frame, &textures()).unwrap();
    assert_eq!(scene.mesh_id("masked"), Some(MeshId(1)));
    assert_eq!(scene.targets()[0].items.len(), 2);
    assert_eq!(scene.masks().len(), 1);
}

#[test]
fn disabled_composite_content_stays_out_of_the_main_target_when_the_plan_is_empty() {
    let mut frame = frame();
    for mesh in &mut frame.drawables {
        mesh.renderable = false;
        mesh.texture_asset_id.clear();
    }
    frame.offscreens[0].renderable = false;
    frame.render_plan.clear();
    let mut scene = ScenePlan::default();
    scene
        .update(&frame, &HashMap::<String, TextureInfo>::new())
        .unwrap();
    assert!(scene.targets()[0].items.is_empty());
    assert_eq!(scene.active_target_count(), 0);
    assert!(scene.masks().is_empty());
}
