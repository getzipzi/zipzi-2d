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
fn texture_checks_skip_adjacent_repeats_but_include_hidden_sources_and_new_bindings() {
    let mut f = frame();
    let mut scene = ScenePlan::default();
    f.drawables[1].visible = false;
    assert!(zipzi_render::texture_runs(&f).eq(["atlas"]));
    scene.update(&f, &textures()).unwrap();

    f.drawables[1].texture_asset_id = "mask".into();
    assert!(zipzi_render::texture_runs(&f).eq(["atlas", "mask", "atlas"]));
    let error = scene.update(&f, &textures()).unwrap_err();
    assert_eq!(error.code, "MISSING_TEXTURE");
    let mut catalog = textures();
    catalog.insert("mask".into(), catalog["atlas"]);
    scene.update(&f, &catalog).unwrap();

    f.drawables[0].renderable = false;
    f.drawables[0].texture_asset_id.clear();
    assert!(zipzi_render::texture_runs(&f).eq(["mask", "atlas"]));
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
    let direct = |scene: &_, main, global| {
        color_layout(scene, view, (64, 64), main, global, |item| {
            item_reads_destination(scene, item)
        })
        .unwrap()
    };
    let mut scene = ScenePlan::default();
    scene.update(&frame, &textures()).unwrap();
    let local = direct(&scene, false, false);
    let crop_bytes = 8 * 8 * 4;
    assert_eq!(local.bytes, 3 * crop_bytes);
    for layout in &local.surfaces[1..] {
        assert_eq!(layout.size, (8, 8));
        assert_eq!(layout.screen_origin, view.transform.origin);
        assert_eq!(layout.transform.origin, Vec2::default());
    }
    assert_eq!(direct(&scene, true, false).bytes, 64 * 64 * 4 + local.bytes);
    assert_eq!(direct(&scene, false, true).bytes, 3 * 24 * 8 * 4);

    frame.offscreens[1].opacity = 0.;
    scene.update(&frame, &textures()).unwrap();
    assert_eq!(scene.active_target_count(), 1);
    assert_eq!(direct(&scene, false, false).bytes, crop_bytes);
}

#[test]
fn mask_planning_rejects_excess_color_storage_before_allocation() {
    use zipzi_render::{
        mask_jobs::{MaskJobs, MaskSharing},
        Affine2, ViewportConfig, OFFSCREEN_BUDGET_BYTES,
    };
    let frame = frame();
    let mut scene = ScenePlan::default();
    scene.update(&frame, &textures()).unwrap();
    let view = ViewportConfig {
        transform: Affine2::IDENTITY,
        target_extent: Vec2::new(4096., 4096.),
        mask_scale: 1.,
    };
    let result = MaskJobs::fit(
        &scene,
        view,
        8192,
        OFFSCREEN_BUDGET_BYTES as u64 + 1,
        MaskSharing::ResolvedLayout,
    );
    assert_eq!(result.err().unwrap().code, "OFFSCREEN_BUDGET_EXCEEDED");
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

mod physical_masks {
    use super::*;
    use zipzi_render::{
        mask_jobs::{
            MaskJobs,
            MaskSharing::{self, RequestedScale, ResolvedLayout},
        },
        Affine2, ViewportConfig, OFFSCREEN_BUDGET_BYTES,
    };

    fn plan(frame: &DrawableFrame, scale: f64, sharing: MaskSharing, bytes: u64) -> MaskJobs {
        let mut scene = ScenePlan::default();
        scene.update(frame, &textures()).unwrap();
        MaskJobs::fit(
            &scene,
            ViewportConfig {
                transform: Affine2::IDENTITY,
                target_extent: Vec2::new(64., 64.),
                mask_scale: scale,
            },
            4096,
            bytes,
            sharing,
        )
        .unwrap()
    }

    #[test]
    fn consumers_share_by_density_and_ignore_inactive_groups_but_keep_hidden_mask_sources() {
        let mut f = frame();
        f.drawables[1].visible = false;
        f.drawables[0].masks = vec!["source".into(), "source".into()];
        f.drawables[2].masks = vec!["source".into()];
        for policy in [ResolvedLayout, RequestedScale] {
            let p = plan(&f, 0.5, policy, 0);
            assert_eq!(p.consumer_count, 3);
            assert_eq!(p.mesh(MeshId(0)), p.mesh(MeshId(2)));
            assert_eq!(p.mesh(MeshId(0)), Some(0));
            assert_eq!(p.group(TargetId(1)), Some(1));
            assert_eq!(p.jobs[0].layout.unwrap().scale, 0.5);
            assert_eq!(p.jobs[1].layout.unwrap().scale, 1.);
            assert_eq!(plan(&f, 1., policy, 0).jobs.len(), 1);
        }
        f.offscreens[0].enabled = false;
        let p = plan(&f, 0.5, ResolvedLayout, 0);
        assert_eq!(p.consumer_count, 1);
        assert_eq!(p.mesh(MeshId(2)), None);
        assert_eq!(p.group(TargetId(1)), None);
    }

    #[test]
    fn empty_coverage_preserves_requested_scale_policy() {
        let mut f = frame();
        f.drawables[0].masks = vec!["source".into()];
        for p in &mut f.drawables[1].positions {
            p.x += 5000.;
        }
        let merged = plan(&f, 0.5, ResolvedLayout, 16);
        assert_eq!(merged.jobs.len(), 1);
        assert!(merged.jobs[0].layout.is_none());
        assert_eq!(merged.jobs[0].extent(), [1, 1]);
        assert_eq!(merged.attachment_bytes, 20);
        let separate = plan(&f, 0.5, RequestedScale, 16);
        assert_eq!(separate.jobs.len(), 2);
        assert_eq!(separate.attachment_bytes, 24);
    }

    #[test]
    fn standalone_coverage_survives_repeated_atlas_budget_fallback() {
        use zipzi_render::mask_jobs::{MaskCache, MaskSourceStamp};

        let f = frame();
        let mut scene = ScenePlan::default();
        scene.update(&f, &textures()).unwrap();
        let mut jobs = plan(&f, 1., ResolvedLayout, 0);
        jobs.use_atlas = true;
        let mut cache = MaskCache::default();
        let allocations = std::cell::Cell::new(0);
        let mut redraws = 0;
        for (geometry, over_budget) in [(1, false), (1, true), (2, true), (2, true)] {
            let input = jobs.jobs[0]
                .inputs(&scene, |_| {
                    Ok(MaskSourceStamp {
                        texture: 1,
                        revision: Some(1),
                        geometry,
                        repeat: false,
                        double_sided: true,
                    })
                })
                .unwrap();
            if over_budget {
                jobs.attachment_bytes = OFFSCREEN_BUDGET_BYTES as u64;
            }
            cache.resolve(
                &jobs,
                vec![input],
                4096,
                |&size| size,
                |size| {
                    allocations.set(allocations.get() + 1);
                    size
                },
                |draw| {
                    redraws += 1;
                    assert_eq!(draw.page.is_none(), over_budget);
                },
            );
            assert_eq!(cache.pages().is_empty(), over_budget);
        }
        assert_eq!(allocations.get(), 2);
        assert_eq!(redraws, 3);
    }

    #[test]
    fn atlas_shelves_wrap_isolate_oversized_masks_and_charge_padding() {
        let mut f = frame();
        f.offscreens.clear();
        f.render_plan.clear();
        f.drawables.clear();
        for (i, width) in [4., 4., 4., 32., 4.].into_iter().enumerate() {
            let mut source = mesh(&format!("s{i}"));
            source.visible = false;
            source.positions[1].x = width;
            let mut consumer = mesh(&format!("c{i}"));
            consumer.masks = vec![source.id.clone()];
            f.drawables.extend([source, consumer]);
        }
        let mut p = plan(&f, 1., ResolvedLayout, 0);
        let atlas = p.pack_atlas(24).unwrap();
        assert_eq!(atlas.sizes, vec![(24, 18), (40, 9), (12, 9)]);
        assert_eq!(
            atlas.slots,
            vec![(0, 0, 0), (0, 12, 0), (0, 0, 9), (1, 0, 0), (2, 0, 0)]
        );
        p.attachment_bytes = OFFSCREEN_BUDGET_BYTES as u64 - (24 * 18 + 40 * 9 + 12 * 9) * 4;
        assert!(p.pack_atlas(24).is_some());
        p.attachment_bytes += 1;
        assert!(p.pack_atlas(24).is_none());
    }
}

#[test]
fn mask_cache_identity_survives_slot_reassignment_and_requires_versioned_sources() {
    use zipzi_render::mask_jobs::{MaskJob, MaskSourceStamp};

    let mut f = frame();
    let mut scene = ScenePlan::default();
    // Two sources can occupy the same transient slot in successive scenes.
    let job = MaskJob {
        mask: MaskId(0),
        layout: None,
    };
    let inputs = |scene: &ScenePlan, revision| {
        job.inputs(scene, |_| {
            Ok(MaskSourceStamp {
                texture: 1,
                revision,
                geometry: 7,
                repeat: false,
                double_sided: true,
            })
        })
        .unwrap()
    };
    scene.update(&f, &textures()).unwrap();
    let first = inputs(&scene, Some(1));
    assert!(first.matches(&inputs(&scene, Some(1)).stamps));
    assert!(!first.matches(&inputs(&scene, Some(2)).stamps));
    let unversioned = inputs(&scene, None);
    assert!(!unversioned.matches(&unversioned.stamps));

    f.offscreens[0].masks = vec!["root-before".into()];
    scene.update(&f, &textures()).unwrap();
    assert_eq!(scene.targets()[1].mask, Some(MaskId(0)));
    assert!(first.key != inputs(&scene, Some(1)).key);

    // Rebuilding can change mesh indices. Match using the ordered, deduplicated names.
    f.drawables.swap(0, 1);
    f.offscreens[0].masks = vec!["source".into(), "source".into()];
    scene.update(&f, &textures()).unwrap();
    assert!(first.key == inputs(&scene, Some(1)).key);
}

mod color_passes {
    use super::*;
    use zipzi_render::{Affine2, ColorPlan, ViewportConfig};
    use TargetItem::{Composite, Draw};

    fn plan(f: &DrawableFrame, private: bool, side: u32) -> ColorPlan {
        let mut scene = ScenePlan::default();
        scene.update(f, &textures()).unwrap();
        let view = ViewportConfig {
            transform: Affine2::IDENTITY,
            target_extent: Vec2::new(side as f32, side as f32),
            mask_scale: 1.,
        };
        ColorPlan::new(&scene, view, (side, side), private, false).unwrap()
    }

    #[test]
    fn raw_child_and_parent_keep_input_live_until_composite_and_batch_following_draws() {
        let mut f = frame();
        f.drawables[1].visible = false;
        f.drawables[1].raw_blend_mode = Some(1);
        f.drawables[2].raw_blend_mode = Some(0);
        f.offscreens[0].blend_mode = 1;
        for private in [false, true] {
            let p = plan(&f, private, 2);
            let main = TargetId::MAIN;
            let group = TargetId(1);
            let child = p.slot(group).unwrap();
            assert_eq!(p.slot(main), private.then_some(0));
            let passes: Vec<_> = p.passes().collect();
            assert_eq!(passes.len(), 3);
            let snapshot = passes[1].0.snapshot.unwrap();
            assert_ne!(child, snapshot);
            assert_ne!(p.slot(main), Some(snapshot));
            assert_ne!(p.slot(main), Some(child));
            assert_eq!(p.sizes.len(), 2 + usize::from(private));
            assert_eq!(p.layout.bytes, 16 * p.sizes.len() as u64);
            assert_eq!(p.destination_targets, 2);
            let trace: Vec<_> = passes
                .into_iter()
                .map(|(pass, items)| (pass.target, pass.clear, pass.snapshot, items.to_vec()))
                .collect();
            assert_eq!(
                trace,
                vec![
                    (main, true, None, vec![Draw(MeshId(0))]),
                    (group, true, Some(snapshot), vec![Draw(MeshId(2))]),
                    (
                        main,
                        false,
                        Some(snapshot),
                        vec![Composite(group), Draw(MeshId(3))]
                    ),
                ]
            );
        }
    }

    #[test]
    fn consecutive_readers_copy_each_result_and_clear_the_first_destination() {
        let mut f = frame();
        f.offscreens[0].enabled = false;
        f.drawables[0].raw_blend_mode = Some(0);
        f.drawables[3].raw_blend_mode = Some(0);
        let p = plan(&f, false, 1);
        assert_eq!(p.sizes, vec![(1, 1)]);
        assert_eq!(p.destination_targets, 1);
        let trace: Vec<_> = p
            .passes()
            .map(|(pass, items)| (pass.clear, pass.snapshot, items.to_vec()))
            .collect();
        assert_eq!(
            trace,
            vec![
                (true, Some(0), vec![Draw(MeshId(0))]),
                (false, Some(0), vec![Draw(MeshId(3))]),
            ]
        );
    }

    #[test]
    fn distinct_crop_sizes_keep_separate_snapshot_slots() {
        let mut f = frame();
        f.drawables[2].raw_blend_mode = Some(1);
        f.offscreens[0].blend_mode = 1;
        let p = plan(&f, false, 1);
        // Crops have a two-pixel minimum, even for a single-pixel host.
        assert_eq!(p.sizes, vec![(2, 2), (2, 2), (1, 1)]);
        assert_eq!(p.layout.bytes, 36);
        let snapshots: Vec<_> = p.passes().filter_map(|(pass, _)| pass.snapshot).collect();
        assert_eq!(snapshots, vec![1, 2]);
    }

    #[test]
    fn fully_hidden_scene_has_only_a_transparent_main_clear() {
        let mut f = frame();
        for d in &mut f.drawables {
            d.opacity = 0.;
            d.raw_blend_mode = Some(0);
        }
        let p = plan(&f, false, 1);
        let mut passes = p.passes();
        let (pass, items) = passes.next().unwrap();
        assert_eq!(pass.target, TargetId::MAIN);
        assert!(pass.clear && pass.snapshot.is_none() && items.is_empty());
        assert!(passes.next().is_none() && p.sizes.is_empty());
    }
}

mod draw_parameters {
    use super::*;
    use zipzi_core::BlendMode;
    use zipzi_render::{
        draw::{DrawBlend, DrawParams, FaceMode},
        mask_jobs::{MaskJobs, MaskSharing},
        Affine2, ColorPlan, ViewportConfig,
    };

    fn draws(f: &DrawableFrame) -> Vec<(TargetItem, DrawParams)> {
        let mut scene = ScenePlan::default();
        scene.update(f, &textures()).unwrap();
        let view = ViewportConfig {
            transform: Affine2 {
                origin: Vec2::new(16., 8.),
                ..Affine2::IDENTITY
            },
            target_extent: Vec2::new(64., 32.),
            mask_scale: 1.,
        };
        let color = ColorPlan::new(&scene, view, (64, 32), false, false).unwrap();
        let masks = MaskJobs::fit(
            &scene,
            view,
            4096,
            color.layout.bytes_with_output(),
            MaskSharing::ResolvedLayout,
        )
        .unwrap();
        let mut result = Vec::new();
        let batches = color.batches(None, Some);
        for ((pass, items), batch) in color.passes().zip(batches) {
            assert_eq!(batch.target, color.slot(pass.target));
            assert_eq!(
                batch.clear_before_copy,
                pass.clear && pass.snapshot.is_some()
            );
            assert_eq!(batch.clear_on_load, pass.clear && pass.snapshot.is_none());
            let mut draws = batch.draws(f, &masks, |id| id == "atlas");
            for (index, &item) in items.iter().enumerate() {
                let (_, destination, params) = draws.next().unwrap().unwrap();
                assert_eq!(params.blend.reads_destination(), destination.is_some());
                assert_eq!(destination, pass.snapshot.filter(|_| index == 0).map(Some));
                result.push((item, params));
            }
            assert!(draws.next().is_none());
        }
        result
    }

    #[test]
    fn blend_selection_and_snapshots_agree_for_mesh_and_group_zero() {
        let mut f = frame();
        f.drawables[0].blend_mode = BlendMode::Multiplicative;
        f.drawables[2].blend_mode = BlendMode::Additive;
        f.drawables[2].raw_blend_mode = Some(0);
        f.drawables[3].blend_mode = BlendMode::Additive;
        f.offscreens[0].blend_mode = 0;
        let p = draws(&f);
        assert_eq!(p[0].1.blend.legacy_code(), 2);
        assert_eq!(p[2].1.blend, DrawBlend::Extended { color: 0, alpha: 0 });
        assert_eq!(p[2].1.blend.legacy_code(), 0);
        assert_eq!(p[3].1.blend, DrawBlend::Legacy(BlendMode::Normal));
        assert_eq!(p[4].1.blend.legacy_code(), 1);
        f.offscreens[0].blend_mode = 0x0411;
        let p = draws(&f);
        assert_eq!(p[3].1.blend.raw_modes(), [17, 4]);
    }

    #[test]
    fn masked_child_and_group_share_coverage_in_different_coordinates() {
        let mut f = frame();
        f.drawables[1].visible = false;
        let child = &mut f.drawables[2];
        child.masks = vec!["source".into()];
        child.dark_color = [0.2, 0.3, 0.4];
        child.opacity = 1.25;
        child.inverted_mask = true;
        child.texture_repeat = Some(false);
        child.double_sided = false;
        f.offscreens[0].flags = 8;
        f.offscreens[0].multiply_color = [0.5; 4];
        f.offscreens[0].screen_color = [0.1; 4];
        let p = draws(&f);
        let (item, child) = p[1];
        assert_eq!(item, TargetItem::Draw(MeshId(2)));
        assert_eq!(child.dark_color, [0.2, 0.3, 0.4, 0.]);
        assert_eq!(child.opacity, 1.25);
        assert!(!child.composite && !child.repeat && !child.double_sided);
        assert!(p[0].1.repeat);
        let (item, group) = p[2];
        assert_eq!(item, TargetItem::Composite(TargetId(1)));
        assert!(group.composite && group.double_sided && !group.repeat);
        assert_eq!(group.multiply_color, [0.5; 4]);
        assert_eq!(group.screen_color, [0.1; 4]);
        assert_eq!(group.dark_color, [0.; 4]);
        let (a, b) = (child.mask.unwrap(), group.mask.unwrap());
        assert_eq!(a.slot, b.slot);
        assert!(a.inverted && b.inverted);
        assert_eq!(a.view, Affine2::IDENTITY);
        assert_eq!(
            b.view.transform_point(Vec2::default()),
            Vec2::new(-child.view.origin.x, -child.view.origin.y)
        );
        assert_eq!(b.view.a.x, child.size.0 as f32);
        assert_eq!(b.view.b.y, child.size.1 as f32);
    }

    #[test]
    fn raw_masks_ignore_color_and_use_projected_winding_and_material_sampling() {
        let mut d = mesh("mask");
        d.visible = false;
        d.opacity = 0.;
        d.double_sided = false;
        d.texture_repeat = Some(true);
        d.dark_color = [1.; 3];
        d.raw_blend_mode = Some(0x0411);
        let f = zipzi_core::DrawableFrame {
            drawables: vec![d],
            ..Default::default()
        };
        let mut p = DrawParams::mask_source((8, 4), Affine2::IDENTITY, &f, 0, |_| {
            panic!("explicit repeat")
        });
        assert!(p.repeat && !p.double_sided && p.mask.is_none());
        assert_eq!(p.blend, DrawBlend::Legacy(BlendMode::Normal));
        assert_eq!(p.opacity, 1.);
        assert_eq!(p.dark_color, [0.; 4]);
        let [x, y] = p.clip_rows();
        assert_eq!(x, [0.25, 0., 0., -1.]);
        assert_eq!(y, [0., -0.5, 0., 1.]);
        assert_eq!(FaceMode::from_clip_rows(false, x, y), FaceMode::CullBackCw);
        assert_eq!(FaceMode::from_clip_rows(true, x, y), FaceMode::DoubleSided);
        p.view.b.y = -1.;
        let [x, y] = p.clip_rows();
        assert_eq!(FaceMode::from_clip_rows(false, x, y), FaceMode::CullBackCcw);
    }
}
