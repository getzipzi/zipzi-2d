use super::*;
use zipzi_contract::{
    function::{ShapeSamples, WarpShape},
    model::{BindingSample, BlendShapeTargetKind, ConstraintSample, DeltaWarpKeyform},
};

fn model() -> CompiledModel {
    let mut controls = ControlInput::default();
    controls.parameters = ["x", "blend", "gate"]
        .map(|id| Parameter {
            id: id.into(),
            ..Default::default()
        })
        .into();
    let parent = Transform {
        id: "root".into(),
        warp: zipzi_contract::model::WarpTransform {
            quad: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let child = Transform {
        id: "child".into(),
        parent_id: Some(SpaceParentId::Warp(parent.id.clone())),
        ..Default::default()
    };
    let samples = [0., 1.].map(|value| BindingSample {
        id: value.to_string(),
        value,
    });
    let table = ShapeSamples::warp(
        parent.id.clone(),
        1,
        1,
        [0., 1.].map(|x| {
            let mut positions = parent.warp.points.clone();
            for p in &mut positions {
                p.x += x;
            }
            (
                WarpShape {
                    positions,
                    bezier: None,
                },
                Appearance {
                    opacity: 1. - x,
                    ..Default::default()
                },
            )
        }),
    );
    controls.scene_bindings.push(SceneBinding {
        id: "translate".into(),
        axes: vec![BindingAxis {
            id: "axis".into(),
            parameter_id: "x".into(),
            samples: samples.to_vec(),
            keys: vec![],
        }],
        track: SceneTrack::Properties(table),
    });
    controls.blend_tables.insert(
        "mix".into(),
        BlendShapeKeyTable {
            samples: samples.to_vec(),
            base_sample_id: "0".into(),
            id: "mix".into(),
            parameter_id: "blend".into(),
            keys: vec![],
            base_key_idx: 0,
        },
    );
    controls.blend_constraints.insert(
        "gate".into(),
        BlendShapeConstraint {
            samples: samples
                .map(|s| ConstraintSample {
                    id: s.id,
                    value: s.value,
                    weight: s.value,
                })
                .into(),
            id: "gate".into(),
            parameter_id: "gate".into(),
            keys: vec![],
            weights: vec![],
        },
    );
    controls.blends.push(BlendShapeBinding {
        id: "delta".into(),
        target_id: child.id.clone(),
        target_kind: BlendShapeTargetKind::Warp,
        key_table_id: "mix".into(),
        constraint_ids: vec!["gate".into()],
        constraint_mix: Default::default(),
        keyforms: DeltaKeyforms::Warp(vec![
            DeltaWarpKeyform::default(),
            DeltaWarpKeyform {
                points: vec![Vec2::new(0., 0.5); 4],
                ..Default::default()
            },
        ]),
    });
    controls.transforms = vec![child, parent];
    ModelInput {
        controls,
        metadata: Default::default(),
        namespace: "cache".into(),
        rig: Default::default(),
        meshes: vec![],
        textures: vec![],
        groups: vec![vec![]],
        motions: vec![],
        registrations: vec![],
    }
    .prepare()
    .unwrap()
}

fn update(f: &mut Frame, m: &CompiledModel, values: [f32; 3]) -> Result<(), Status> {
    let c = m.0.controls.as_deref().unwrap();
    f.sample(c, &m.0, &values, &mut vec![], &mut [], &mut [])?;
    f.spaces(c, &m.0, &[], &mut [], &[], &values, &mut [])
}

#[test]
fn warp_cache_tracks_parent_and_constraint_inputs() {
    let m = model();
    let mut f = Frame::default();
    update(&mut f, &m, [0., 1., 0.]).unwrap();
    update(&mut f, &m, [0., 1., 0.]).unwrap();
    assert!(f.warps.iter().all(|w| !w.moved));
    update(&mut f, &m, [0.5, 1., 0.]).unwrap();
    assert_eq!(f.transforms[0].points[..2], [0.5, 0.]);
    assert_eq!(f.transforms[0].branch.appearance.opacity, 0.5);
    update(&mut f, &m, [0.5, 1., 1.]).unwrap();
    assert!(!f.warps[1].moved);
    assert_eq!(f.transforms[0].points[..2], [0.5, 0.5]);
    update(&mut f, &m, [0.5, 0., 1.]).unwrap();
    assert_eq!(f.transforms[0].points[..2], [0.5, 0.]);
}

#[test]
fn released_overrides_and_failed_frames_cannot_leak_into_next_pose() {
    let m = model();
    let mut f = Frame::default();
    let base = [0.; 3];
    update(&mut f, &m, base).unwrap();
    let clean = f.transforms[0].points.clone();
    f.changes.insert(
        "root".into(),
        SceneDelta {
            warp: vec![Vec2::new(1., 0.); 4],
            ..Default::default()
        },
    );
    update(&mut f, &m, base).unwrap();
    assert_ne!(f.transforms[0].points, clean);
    f.changes.clear();
    update(&mut f, &m, base).unwrap();
    assert_eq!(f.transforms[0].points, clean);
    f.changes.insert(
        "child".into(),
        SceneDelta {
            warp: vec![Vec2::default()],
            ..Default::default()
        },
    );
    assert!(update(&mut f, &m, [1., 0., 0.]).is_err());
    f.changes.clear();
    update(&mut f, &m, base).unwrap();
    assert_eq!(f.transforms[0].points, clean);
}

#[test]
fn local_edit_invalidates_prepared_child_coordinates_before_parent_moves_again() {
    let m = model();
    let mut f = Frame::default();
    for values in [
        [0., 0., 1.],
        [0.5, 0., 1.],
        [0.5, 1., 1.],
        [0.25, 1., 1.],
        [0., 1., 1.],
    ] {
        update(&mut f, &m, values).unwrap();
        let mut cold = Frame::default();
        update(&mut cold, &m, values).unwrap();
        assert_eq!(f.transforms[0].points, cold.transforms[0].points);
    }
}
