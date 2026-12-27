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
