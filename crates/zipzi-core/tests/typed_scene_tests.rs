mod support;

use support::prepare;
use zipzi_core::state::{DocumentState, RecordDomain};

use zipzi_core::*;

fn id(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012x}")
}
fn document() -> DocumentState {
    let doc =
        DocumentState::new(id(1), Canvas::new(100., 100., Vec2::default(), 1.).into()).unwrap();
    let mut builder = doc.builder();
    builder
        .create_parameter(Parameter {
            id: id(2),
            ..Default::default()
        })
        .unwrap();
    builder
        .create_transform(Transform {
            id: id(3),
            runtime_id: "Warp".into(),
            warp: WarpTransform {
                bezier: None,
                rows: 1,
                columns: 1,
                quad: true,
                points: vec![
                    Vec2::new(0., 0.),
                    Vec2::new(1., 0.),
                    Vec2::new(0., 1.),
                    Vec2::new(1., 1.),
                ],
            },
            ..Default::default()
        })
        .unwrap();
    builder.freeze().unwrap().state
}
fn axes() -> Vec<BindingAxis> {
    vec![BindingAxis {
        id: Default::default(),
        samples: Default::default(),
        parameter_id: id(2),
        keys: vec![-1., 1.],
    }]
}

#[test]
fn warp_shape_changes_record_one_transform_and_keep_context() {
    use zipzi_core::document::{SceneField as F, SceneFieldValue as V};
    let before = document();
    let mut warp = before.transform(&id(3)).unwrap().clone();
    let grid = &mut warp.warp;
    grid.points[0].x = -1.;
    let edited = prepare(&before, |builder| builder.replace_transform(warp)).unwrap();
    assert_eq!(edited.writes.records().len(), 1);
    assert_eq!(edited.writes.records()[0].domain, RecordDomain::Transform);
    assert_eq!(edited.writes.records()[0].id, id(3));
    let after = edited.state;
    assert_ne!(
        before.scene_field(&id(3), F::Warp),
        after.scene_field(&id(3), F::Warp)
    );

    let mut warp = after.transform(&id(3)).unwrap().clone();
    let grid = &mut warp.warp;
    grid.columns = 2;
    grid.points = vec![Vec2::default(); 6];
    let after = prepare(&after, |builder| builder.replace_transform(warp))
        .unwrap()
        .state;
    assert_eq!(after.transform(&id(3)).unwrap().warp.columns, 2);
    assert_eq!(
        before.scene_field(&id(3), F::Context),
        after.scene_field(&id(3), F::Context)
    );
    assert_eq!(
        V::Context {
            part_id: None,
            parent_id: None
        }
        .into_references(),
        Some(vec![
            SceneReference::Unspecified,
            SceneReference::Unspecified
        ]),
    );
}

#[test]
fn wrong_track_and_single_form_types_fail_without_mutation() {
    let doc = document();
    let invalid = SceneBinding {
        id: id(4),
        axes: axes(),
        track: SceneTrack::Properties(ShapeSamples::uniform_bone(id(3), &[Default::default(); 2])),
    };
    assert_eq!(
        prepare(&doc, |builder| builder.create_scene_binding(invalid))
            .unwrap_err()
            .code,
        "INVALID_BINDING_TARGET"
    );
    assert!(doc.scene_binding_order().is_empty());
    let positions = doc.transform(&id(3)).unwrap().warp.points.clone();
    let doc = prepare(&doc, |builder| {
        builder.create_scene_binding(SceneBinding {
            id: id(4),
            axes: axes(),
            track: SceneTrack::Properties(ShapeSamples::warp(
                id(3),
                1,
                1,
                (0..2).map(|_| {
                    (
                        WarpShape {
                            positions: positions.clone(),
                            bezier: None,
                        },
                        Default::default(),
                    )
                }),
            )),
        })
    })
    .unwrap()
    .state;
    let binding = doc.scene_binding(&id(4)).unwrap();
    let layout = zipzi_core::function::GridLayout::new(&binding.axes);
    for i in 0..2 {
        assert_eq!(
            layout.sample_ids(i).unwrap(),
            [binding.axes[0].samples[i].id.clone()]
        );
        assert_eq!(binding.axes[0].samples[i].value, [-1., 1.][i]);
    }
    let before = doc.content_id();
    let mut builder = doc.builder();
    assert_eq!(
        builder
            .set_scene_keyform(
                &id(4),
                SceneKeyform::Part(PartKeyform {
                    samples: Default::default(),
                    keys: vec![-1.],
                    draw_order: 2.,
                })
            )
            .unwrap_err()
            .code,
        "INVALID_KEYFORM_TYPE"
    );
    assert_eq!(builder.freeze().unwrap_err().code, "INVALID_KEYFORM_TYPE");
    assert_eq!(doc.content_id(), before);
}

#[test]
fn typed_parent_references_and_rotation_precision_survive_edits() {
    let doc = document();
    let origin = PreciseVec2::new(16777217.125, -16777217.375);
    let rotation = zipzi_core::skeleton::Bone {
        id: id(5),
        runtime_id: "Rotation".into(),
        parent_id: Some(zipzi_core::SpaceParentId::Warp(id(3).into())),
        base_angle: 12.,
        setup: zipzi_core::skeleton::BoneLocal {
            x: f64::from((origin).x),
            y: f64::from((origin).y),
            ..Default::default()
        },
        inherit: zipzi_core::skeleton::Inherit::Direction,
        part_visibility: true,
        ..Default::default()
    };
    let doc = prepare(&doc, |builder| builder.create_bone(None, rotation))
        .unwrap()
        .state;
    let mut changed = doc.bone(&id(5)).unwrap().clone();
    assert_eq!([changed.setup.x, changed.setup.y], [origin.x, origin.y]);
    changed.parent_id = Some(SpaceParentId::Warp(String::new()));
    assert_eq!(
        prepare(&doc, |builder| builder.replace_bone(changed, None))
            .unwrap_err()
            .code,
        "BONE_PARENT_CHANGED"
    );
    let doc = prepare(&doc, |builder| {
        builder
            .edit_scene(
                document::SceneEdit::Reparent {
                    edit: document::ReparentEdit::keep_local(vec![id(5)], String::new()),
                },
                Default::default(),
                &Default::default(),
            )
            .map(|_| ())
    })
    .unwrap()
    .state;
    let changed = doc.bone(&id(5)).unwrap();
    assert_eq!([changed.setup.x, changed.setup.y], [origin.x, origin.y]);
    assert!(changed.parent_id.is_none());
}
