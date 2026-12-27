use super::*;
use zipzi_contract::kernel_commands::MeshBindingEdit;
use zipzi_core::{
    skeleton::{Bone, BoneChannel, BoneLocal, Inherit},
    SceneBinding, SceneTrack, ShapeSamples, SpaceParentId, WarpTransform,
};

fn scene() -> AuthoringSession {
    let mut s = session();
    image(&mut s, &ResourceStore::default(), [255; 4]);
    let mut mesh = s.snapshot().document().mesh(&id(3)).unwrap().clone();
    mesh.parent_id = SpaceParentId::bone(id(9));
    edit(&mut s, |c| {
        c.create_parameter(Parameter {
            id: id(10),
            minimum: 0.,
            maximum: 1.,
            ..Default::default()
        })?;
        for (n, shift) in [(5, 11.), (6, 7.), (7, 13.)] {
            let setup = if n == 5 {
                BoneLocal {
                    x: 20.,
                    y: 30.,
                    scale_x: 2.,
                    scale_y: 4.,
                    ..Default::default()
                }
            } else {
                BoneLocal {
                    x: -4.,
                    ..Default::default()
                }
            };
            c.create_bone(
                Some(id(2).into()),
                Bone {
                    id: id(n),
                    name: format!("Driver {n}"),
                    setup,
                    ..Default::default()
                },
            )?;
            c.create_scene_binding(SceneBinding {
                id: id(100 + n),
                axes: vec![BindingAxis::new(id(10), vec![0., 1.])],
                track: SceneTrack::Properties(ShapeSamples::bone(
                    id(n),
                    false,
                    &[BoneChannel::X],
                    &[
                        setup,
                        BoneLocal {
                            x: setup.x + shift,
                            ..setup
                        },
                    ],
                )),
            })?;
        }
        crate::support::insert_transform(
            c,
            Transform {
                id: id(21),
                name: "Lattice".into(),
                part_id: Some(id(2).into()),
                parent_id: SpaceParentId::bone(id(5)),
                warp: WarpTransform {
                    rows: 1,
                    columns: 1,
                    quad: true,
                    points: vec![
                        Vec2::new(0., 0.),
                        Vec2::new(1., 0.),
                        Vec2::new(0., 1.),
                        Vec2::new(1., 1.),
                    ],
                    bezier: None,
                },
                ..Default::default()
            },
        )?;
        for (n, parent_id) in [
            (8, SpaceParentId::warp(id(21))),
            (9, SpaceParentId::bone(id(8))),
        ] {
            c.create_bone(
                None,
                Bone {
                    id: id(n),
                    name: format!("Pivot {n}"),
                    parent_id,
                    inherit: Inherit::Direction,
                    setup: BoneLocal {
                        x: 0.25,
                        y: 0.75,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )?;
        }
        c.replace_mesh(mesh)
    });
    s
}

fn frame(s: &AuthoringSession, p: f32) -> DrawableFrame {
    let mut f = DrawableFrame::default();
    zipzi_core::evaluation::evaluate_frame_including_hidden(
        s.snapshot().document(),
        &[(id(10), p)].into(),
        &mut f,
    )
    .into_result()
    .unwrap();
    f
}

fn bind(s: &mut AuthoringSession) {
    edit(s, |c| {
        for (target, bone) in [(21, 6), (3, 7)] {
            c.edit_mesh_binding(
                &id(target),
                MeshBindingEdit::Bind {
                    bones: vec![id(bone)],
                },
                &[(id(10), 0.25)].into(),
                Default::default(),
                &Default::default(),
            )?;
        }
        Ok(())
    })
}

#[test]
fn nested_bindings_preserve_both_bone_parents_and_apply_each_motion_once() {
    let mut s = scene();
    let before = frame(&s, 0.25);
    let original = s.snapshot().document().clone();
    bind(&mut s);
    let doc = s.snapshot().document();
    for target in [21, 3] {
        let parent = doc.scene_deformer_parent(&id(target)).unwrap();
        assert_eq!(parent, original.scene_deformer_parent(&id(target)).unwrap());
        let reference = doc
            .geometry_skinning(&id(target))
            .unwrap()
            .reference
            .unwrap();
        let b = before.bones.iter().find(|b| b.id == parent).unwrap();
        assert_eq!(
            reference,
            [
                b.origin[0],
                b.origin[1],
                b.x_axis[0],
                b.x_axis[1],
                b.y_axis[0],
                b.y_axis[1]
            ]
        );
    }
    assert_eq!(
        doc.mesh(&id(3)).unwrap().base_positions,
        original.mesh(&id(3)).unwrap().base_positions
    );
    assert_eq!(
        doc.transform(&id(21)).unwrap().warp,
        original.transform(&id(21)).unwrap().warp
    );
    let reopened = AuthoringSession::new(crate::support::roundtrip(s.snapshot()));
    for p in [0.25, 0., 0.5, 1.] {
        let f = frame(&s, p);
        let other = frame(&reopened, p);
        let check = |a: Vec2, b: Vec2, d: f32| {
            assert!(
                (b.x - a.x - d * (p - 0.25)).hypot(b.y - a.y) < 0.00002,
                "p={p}: {a:?} -> {b:?}, gain={d}"
            );
        };
        // Parent translation 11, lattice influence 7, mesh influence 13.
        for (&a, &b) in before.deformers[0]
            .points
            .iter()
            .zip(&f.deformers[0].points)
        {
            check(a, b, 18.)
        }
        for i in 0..3 {
            check(vertex(&before, i), vertex(&f, i), 31.);
            assert_eq!(vertex(&f, i), vertex(&other, i));
        }
    }
    s.undo(s.version()).unwrap();
    assert_eq!(s.snapshot().content_id(), original.content_id());
    s.redo(s.version()).unwrap();
    assert_eq!(vertex(&frame(&s, 1.), 1), vertex(&frame(&reopened, 1.), 1));
}

#[test]
fn delayed_pivots_cannot_enter_a_binding_by_auto_paint_or_a_zero_weight_record() {
    let mut s = scene();
    let doc = s.snapshot().document();
    assert_eq!(
        doc.solver_bone_ids().cloned().collect::<Vec<_>>(),
        [id(5), id(6), id(7)]
    );
    assert!(!doc.is_solver_bone(&id(9)));
    bind(&mut s);
    for target in [3, 21] {
        for op in ["auto", "paint", "record"] {
            let content = s.snapshot().content_id();
            let history = s.history_state();
            let result = crate::support::prepared(&s, |c| {
                let target = id(target);
                match op {
                    "auto" => c.edit_mesh_binding(
                        &target,
                        MeshBindingEdit::Bind { bones: vec![id(9)] },
                        &Default::default(),
                        Default::default(),
                        &Default::default(),
                    ),
                    "paint" => c.adjust_mesh_weights(&target, &id(9), &[(1, 0.3)]),
                    _ => {
                        let mut skin = s
                            .snapshot()
                            .document()
                            .geometry_skinning(&target)
                            .unwrap()
                            .clone();
                        let mut extra = skin.vertices[0].influences[0].clone();
                        extra.id = 400;
                        extra.bind.bone_id = id(9);
                        extra.bind.weight = 0.;
                        skin.vertices[0].influences.push(extra);
                        let grid = (target == id(21)).then_some([1, 1]);
                        c.set_geometry_weights(&target, Some(skin), grid)
                    }
                }
            });
            let err = result.err().unwrap();
            assert_eq!(err.code, "BONE_UNDER_WARP", "{target} {op}: {err:?}");
            for key in [target, 9, 8, 21] {
                assert!(err.message.contains(&id(key)), "{err:?}");
            }
            assert_eq!(s.snapshot().content_id(), content);
            assert_eq!(s.history_state(), history);
        }
    }
}

#[test]
fn duplicate_chain_clones_connector_and_samples_while_leaving_external_influences_shared() {
    let mut s = scene();
    bind(&mut s);
    let (root, _) = s
        .edit("Duplicate mixed chain", |c| {
            c.duplicate_bone_subtree(&id(5))
        })
        .unwrap();
    let doc = s.snapshot().document();
    assert_eq!(doc.bone_order().len(), 8);
    assert_eq!(doc.transform_order().len(), 2);
    assert_eq!(doc.mesh_order(), [id(3)]);
    let warp = doc
        .transform_order()
        .iter()
        .find(|w| w.as_str() != id(21))
        .unwrap();
    assert_eq!(doc.transform(warp).unwrap().parent(), root);
    assert_eq!(doc.geometry_skinning(warp), doc.geometry_skinning(&id(21)));
    assert_eq!(doc.scene_binding_ids(&root).len(), 1);
    assert_ne!(doc.scene_binding_ids(&root), doc.scene_binding_ids(&id(5)));
    let copied_child = doc
        .bone_order()
        .iter()
        .find(|b| doc.bone(b).unwrap().parent() == warp)
        .unwrap();
    let pivot = doc
        .bone_order()
        .iter()
        .find(|b| doc.bone(b).unwrap().parent() == copied_child)
        .unwrap();
    let reopened = AuthoringSession::new(crate::support::roundtrip(s.snapshot()));
    for model in [&s, &reopened] {
        for p in [0., 0.3, 1.] {
            let f = frame(model, p);
            let origin = |id: &str| f.bones.iter().find(|b| b.id == id).unwrap().origin;
            assert_eq!(origin(pivot), origin(&id(9)));
        }
    }
    s.undo(s.version()).unwrap();
    assert_eq!(s.snapshot().document().transform_order(), [id(21)]);
}

#[test]
fn part_move_follows_mixed_descendants_and_leaves_a_shared_lattice_in_its_part() {
    for shared in [false, true] {
        let mut s = scene();
        if shared {
            bind(&mut s);
        }
        let before = frame(&s, 0.7);
        edit(&mut s, |c| {
            c.create_part(zipzi_core::Part {
                id: id(33),
                runtime_id: "Other".into(),
                ..Default::default()
            })?;
            c.move_bone_subtree(&id(5), id(33).into(), None)
        });
        let doc = s.snapshot().document();
        for n in [5, 8, 9] {
            assert_eq!(doc.bone_record(&id(n)).unwrap().part(), id(33));
        }
        assert_eq!(
            doc.transform(&id(21)).unwrap().part(),
            id(if shared { 2 } else { 33 })
        );
        assert_eq!(doc.mesh(&id(3)).unwrap().part_id, id(2));
        assert_eq!(doc.bone(&id(8)).unwrap().parent(), id(21));
        let reopened = AuthoringSession::new(crate::support::roundtrip(s.snapshot()));
        assert_eq!(vertex(&before, 1), vertex(&frame(&reopened, 0.7), 1));
        s.undo(s.version()).unwrap();
        assert!(s
            .snapshot()
            .document()
            .bone_record(&id(8))
            .unwrap()
            .part_id
            .is_none());
    }
}

#[test]
fn dissolving_a_joint_promotes_a_warp_and_preserves_the_geometry_below_it() {
    use zipzi_core::document::{HierarchyProjection, ReparentEdit, SceneEdit};
    let mut s = scene();
    edit(&mut s, |c| {
        c.create_bone(
            Some(id(2).into()),
            Bone {
                id: id(40),
                name: "Middle".into(),
                parent_id: SpaceParentId::bone(id(5)),
                setup: BoneLocal {
                    x: 3.,
                    y: 1.5,
                    ..Default::default()
                },
                ..Default::default()
            },
        )?;
        c.edit_scene(
            SceneEdit::Reparent {
                edit: ReparentEdit::keep_local(vec![id(21)], id(40)),
            },
            Default::default(),
            &Default::default(),
        )?;
        Ok(())
    });
    let before = [0., 0.5, 1.].map(|p| frame(&s, p));
    use zipzi_core::document::{DeletionRequest, DeletionTarget};
    let report = s
        .snapshot()
        .document()
        .builder()
        .review_deletion(
            &DeletionRequest {
                roots: vec![DeletionTarget::RemoveBone(id(40))],
                ..Default::default()
            },
            Default::default(),
            &Default::default(),
        )
        .unwrap()
        .report;
    assert!(report.decisions.is_empty(), "{:?}", report.decisions);
    // Vary the intermediate joint itself. Its offset no longer cancels,
    // and a different preservation strategy must be selected explicitly.
    let mut independent = AuthoringSession::new(s.snapshot().clone());
    let setup = s.snapshot().document().bone(&id(40)).unwrap().setup;
    edit(&mut independent, |c| {
        c.create_scene_binding(SceneBinding {
            id: id(140),
            axes: vec![BindingAxis::new(id(10), vec![0., 1.])],
            track: SceneTrack::Properties(ShapeSamples::bone(
                id(40),
                false,
                &[BoneChannel::X],
                &[
                    setup,
                    BoneLocal {
                        x: setup.x + 10.,
                        ..setup
                    },
                ],
            )),
        })
    });
    let rejected = independent
        .snapshot()
        .document()
        .builder()
        .review_deletion(
            &DeletionRequest {
                roots: vec![DeletionTarget::RemoveBone(id(40))],
                ..Default::default()
            },
            Default::default(),
            &Default::default(),
        )
        .unwrap()
        .report;
    assert!(rejected.decisions.iter().any(|d| d.object.id == id(21)));
    edit(&mut s, |c| {
        c.dissolve_bone(&id(40), Default::default(), &Default::default())
    });
    let reopened = AuthoringSession::new(crate::support::roundtrip(s.snapshot()));
    for model in [&s, &reopened] {
        let doc = model.snapshot().document();
        assert!(doc.bone(&id(40)).is_none());
        for projection in [HierarchyProjection::Bone, HierarchyProjection::Deformer] {
            assert_eq!(
                doc.hierarchy_layout(projection).parent(&id(21)),
                Some(id(5).as_str())
            );
        }
        for (prior, p) in before.iter().zip([0., 0.5, 1.]) {
            let f = frame(model, p);
            assert_eq!(prior.deformers[0].points, f.deformers[0].points);
            assert_eq!(vertex(prior, 0), vertex(&f, 0));
        }
    }
    s.undo(s.version()).unwrap();
    assert_eq!(
        s.snapshot().document().transform(&id(21)).unwrap().parent(),
        id(40)
    );
}

fn static_parent() -> AuthoringSession {
    let mut s = session();
    image(&mut s, &ResourceStore::default(), [255; 4]);
    let mut mesh = s.snapshot().document().mesh(&id(3)).unwrap().clone();
    mesh.parent_id = SpaceParentId::bone(id(5));
    edit(&mut s, |c| {
        for (n, rotation) in [(5, 0.), (6, 90.), (7, 0.)] {
            c.create_bone(
                Some(id(2).into()),
                Bone {
                    id: id(n),
                    name: format!("Parent {n}"),
                    setup: BoneLocal {
                        x: f64::from(n),
                        rotation,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )?;
        }
        c.replace_mesh(mesh)
    });
    s
}

fn keep(setup: BoneLocal) -> SceneContentEdit {
    SceneContentEdit::BoneKeepChildren {
        bone_id: id(5),
        setup,
    }
}

#[test]
fn keeping_children_checks_skin_references_and_sequence_positions_before_the_first_move() {
    let mut skinned = static_parent();
    edit(&mut skinned, |c| {
        c.edit_mesh_binding(
            &id(3),
            MeshBindingEdit::Bind { bones: vec![id(7)] },
            &Default::default(),
            Default::default(),
            &Default::default(),
        )
    });
    for (s, code) in [
        (skinned, "SKINNING_REQUIRES_REFERENCE"),
        (mesh_sequence(1., false, false), "ATTACHMENT_OWNS_GEOMETRY"),
    ] {
        let content = s.snapshot().content_id();
        let history = s.history_state();
        let setup = s.snapshot().document().bone(&id(5)).unwrap().setup;
        for next in [
            setup,
            BoneLocal {
                x: setup.x + 1.,
                ..setup
            },
        ] {
            let error = crate::support::prepared(&s, |c| {
                c.edit_scene_content(keep(next), Default::default(), &Default::default())
            })
            .err()
            .expect("unsafe preservation");
            assert_eq!(error.code, code, "{error:?}");
            assert!(error.message.contains(&id(3)), "{error:?}");
            assert_eq!(s.snapshot().content_id(), content);
            assert_eq!(s.history_state(), history);
        }
    }
}

#[test]
fn mesh_motion_keeps_translation_but_rejects_new_axes_on_bone_edits_and_reparent() {
    use zipzi_contract::document::{ReparentEdit, ReparentStrategy, SceneEdit};
    let mut s = static_parent();
    edit(&mut s, |c| {
        c.edit_motion(MotionEdit::Create {
            id: id(10),
            name: "Deform".into(),
            registration_id: id(11),
            destination: MotionContainer::Root,
        })?;
        c.edit_motion_curve(
            &id(10),
            MotionCurveEdit::WriteMeshDeformKey {
                mesh: id(3),
                vertex_id: 1,
                time: 0.5,
                offset: Vec2::new(2., 1.),
                track_id: id(20),
                key_id: id(21),
            },
        )
    });
    let reparent = |n| SceneEdit::Reparent {
        edit: ReparentEdit {
            sources: vec![id(3)],
            parent_id: id(n),
            strategy: ReparentStrategy::PreserveEditState,
            placement: None,
            tolerance: 0.001,
            relative_tolerance: 1e-6,
            context: Some(Default::default()),
        },
    };
    let before = s.snapshot().clone();
    let history = s.history_state();
    let setup = before.document().bone(&id(5)).unwrap().setup;
    for reattach in [false, true] {
        let error = crate::support::prepared(&s, |c| {
            if reattach {
                c.edit_scene(reparent(6), Default::default(), &Default::default())?;
            } else {
                c.edit_scene_content(
                    keep(BoneLocal {
                        rotation: 90.,
                        ..setup
                    }),
                    Default::default(),
                    &Default::default(),
                )?;
            }
            Ok(())
        })
        .err()
        .expect("the offsets would rotate");
        assert_eq!(error.code, "REPARENT_MOTION_SPACE", "{error:?}");
        let path = format!(
            "Motion {} -> Track {} -> {} · MeshGeometry",
            id(10),
            id(20),
            id(3)
        );
        assert_eq!(
            error.message.lines().next(),
            Some(path.as_str()),
            "{error:?}"
        );
        assert_eq!(s.snapshot().content_id(), before.content_id());
        assert_eq!(s.history_state(), history);
    }
    let sample = |s: &AuthoringSession| {
        let mut preview = MotionEditingPreview::new(s.snapshot().document());
        preview.sample(Some(&id(10)), 0.5).unwrap();
        vertex(&preview.evaluate_drawables().unwrap(), 0)
    };
    let posed = sample(&s);
    edit(&mut s, |c| {
        c.edit_scene_content(
            keep(BoneLocal { x: -17., ..setup }),
            Default::default(),
            &Default::default(),
        )
        .map(|_| ())
    });
    assert_eq!(sample(&s), posed);
    edit(&mut s, |c| {
        c.edit_scene(reparent(7), Default::default(), &Default::default())
            .map(|_| ())
    });
    assert_eq!(sample(&s), posed);
    assert_eq!(
        s.snapshot().document().motion(&id(10)),
        before.document().motion(&id(10))
    );
}

#[test]
fn keep_children_checks_animated_axes_along_the_parent_chain() {
    for (n, channel, value, changes_basis) in [
        (5, BoneChannel::Rotation, 90., true),
        (7, BoneChannel::ScaleX, 2., true),
        (5, BoneChannel::X, 2., false),
        (7, BoneChannel::Opacity, 0.5, false),
    ] {
        let mut s = static_parent();
        edit(&mut s, |c| {
            c.reparent_bone(&id(5), SpaceParentId::bone(id(7)), Default::default())?;
            c.edit_motion(MotionEdit::Create {
                id: id(10),
                name: "Pose".into(),
                registration_id: id(11),
                destination: MotionContainer::Root,
            })?;
            c.edit_motion_curve(
                &id(10),
                MotionCurveEdit::WriteBoneKey {
                    bone: id(n),
                    channel,
                    track_id: id(20),
                    key_id: id(21),
                    time: 0.,
                    value: Some(value),
                },
            )
        });
        let before = s.snapshot().clone();
        let history = s.history_state();
        let mut setup = before.document().bone(&id(5)).unwrap().setup;
        setup.x += 7.;
        let result = s.edit("Preserve", |c| {
            c.edit_scene_content(keep(setup), Default::default(), &Default::default())
                .map(|_| ())
        });
        if changes_basis {
            let err = result.unwrap_err();
            assert_eq!(err.code, "DRIVEN_BONE_PRESERVATION_UNPROVEN", "{err:?}");
            for key in [n, 10, 20] {
                assert!(err.message.contains(&id(key)), "{err:?}");
            }
            assert_eq!(s.snapshot().content_id(), before.content_id());
            assert_eq!(s.history_state(), history);
        } else {
            result.unwrap();
            let sample = |doc: &zipzi_core::state::DocumentState| {
                let mut preview = MotionEditingPreview::new(doc);
                preview.sample(Some(&id(10)), 0.).unwrap();
                vertex(&preview.evaluate_drawables().unwrap(), 0)
            };
            assert_eq!(sample(before.document()), sample(s.snapshot().document()));
        }
    }
}

#[test]
fn keep_children_detects_a_deforming_warp_above_a_bone() {
    let mut s = static_parent();
    let warp = WarpTransform::default();
    let mut offsets = vec![Vec2::default(); warp.points.len()];
    offsets[0] = Vec2::new(0.2, 0.1);
    edit(&mut s, |c| {
        crate::support::insert_transform(
            c,
            Transform {
                id: id(30),
                name: "Warp".into(),
                part_id: Some(id(2).into()),
                warp,
                ..Default::default()
            },
        )?;
        c.reparent_bone(&id(5), SpaceParentId::warp(id(30)), Default::default())?;
        c.edit_motion(MotionEdit::Create {
            id: id(10),
            name: "Lattice".into(),
            registration_id: id(11),
            destination: MotionContainer::Root,
        })?;
        c.edit_motion_curve(
            &id(10),
            MotionCurveEdit::WriteWarpKey {
                deformer: id(30),
                track_id: id(20),
                key_id: id(21),
                time: 0.,
                offsets: Some(offsets),
                bezier: None,
            },
        )
    });
    let setup = s.snapshot().document().bone(&id(5)).unwrap().setup;
    let history = s.history_state();
    let err = s
        .edit("Preserve", |c| {
            c.edit_scene_content(
                keep(BoneLocal {
                    x: setup.x + 0.2,
                    ..setup
                }),
                Default::default(),
                &Default::default(),
            )
        })
        .unwrap_err();
    assert_eq!(err.code, "DRIVEN_BONE_PRESERVATION_UNPROVEN", "{err:?}");
    for n in [30, 10, 20] {
        assert!(err.message.contains(&id(n)), "{err:?}");
    }
    assert_eq!(s.history_state(), history);
}

#[test]
fn moving_an_ancestor_reports_each_blocked_skinning_path_once() {
    let mut s = scene();
    // One descendant drives a lattice and the other drives its final mesh.
    // Each vertex registers the same influence. Neither needs to be selected.
    edit(&mut s, |c| {
        c.create_bone(
            None,
            Bone {
                id: id(37),
                name: "Group".into(),
                ..Default::default()
            },
        )?;
        for n in [6, 7] {
            c.reparent_bone(&id(n), SpaceParentId::bone(id(37)), [(id(10), 0.)].into())?;
        }
        Ok(())
    });
    bind(&mut s);
    let before = s.snapshot().clone();
    let history = s.history_state();
    let dest = SpaceParentId::Warp(id(21));
    let preflight = before
        .document()
        .validate_bone_parent_dependencies(&id(37), &dest)
        .unwrap_err();
    let err = s
        .edit("Move ancestor", |c| {
            c.reparent_bone(&id(37), Some(dest), [(id(10), 0.25)].into())
        })
        .unwrap_err();
    assert_eq!(err.code, "BONE_UNDER_WARP", "{err:?}");
    assert_eq!(preflight.message, err.message);
    for (target, bone) in [(21, 6), (3, 7)] {
        let path = [id(target), id(bone), id(37), id(21)].join(" -> ");
        assert_eq!(err.message.matches(&path).count(), 1, "{err:?}");
    }
    assert_eq!(s.snapshot().content_id(), before.content_id());
    assert_eq!(s.history_state(), history);
}
