use super::*;
use zipzi_core::{
    function::{GridLayout, PropertyKey},
    skeleton::{Bone, BoneChannel as C},
    state::SceneFunction,
    BindingAxisEditing,
};

#[test]
fn pending_axis_activation_reads_current_bone_base_and_keeps_identity() {
    let mut s = base();
    let target = id(1601);
    let binding = id(1602);
    let pending = BindingAxis::new("", vec![0., 1.]);
    let axis = pending.id.clone();
    s.edit("bone", |e| {
        e.create_bone(
            None,
            Bone {
                id: target.clone(),
                ..Default::default()
            },
        )
    })
    .unwrap();
    apply(
        &mut s,
        E::Grid(G::Create {
            id: binding.clone(),
            target: T::Scene(target.clone()),
        }),
    );
    op(&mut s, &binding, O::AddAxis { axis: pending });
    let waiting = roundtrip(&s);
    let Some(SceneFunction::Properties(pending)) = waiting.scene_function(&binding) else {
        panic!("missing bone function")
    };
    assert!(pending.definition.axes[0].unassigned);
    assert!(pending.call.arguments.is_empty());
    assert!(pending.definition.outputs.values().all(|v| v.cells() == 0));
    assert!(s
        .snapshot()
        .document()
        .scene_binding(&binding)
        .unwrap()
        .track
        .is_empty());
    let mut t = s.snapshot().document().bone(&target).unwrap().clone();
    t.setup.rotation = 42.;
    s.edit("latest base", |e| e.set_bone_definition(t)).unwrap();
    op(
        &mut s,
        &binding,
        O::SetParameter {
            axis_id: axis.clone(),
            parameter_id: PARAMETER_ID.into(),
            reduction: None,
        },
    );
    let b = s.snapshot().document().scene_binding(&binding).unwrap();
    assert_eq!(b.axes[0].id, axis);
    assert!((0..2).all(|i| b
        .track
        .properties()
        .unwrap()
        .bone_local(i, Default::default())
        .unwrap()
        .rotation
        == 42.));
    let active = s.snapshot().document().scene_function(&binding);
    let Some(SceneFunction::Properties(source)) = active else {
        panic!("missing bone function")
    };
    assert_eq!(source.call.function_id, pending.call.function_id);
    assert!(!source.definition.axes[0].unassigned);
    assert_eq!(source.call.arguments[&axis].input().unwrap(), PARAMETER_ID);
    assert_eq!(
        source.definition.outputs["rotation"].shape_value(1),
        Some(ShapeValue::Scalar { value: 42. })
    );
    assert_eq!(roundtrip(&s).scene_function(&binding), active);
    let samples = GridLayout::new(&b.axes).sample_ids(1).unwrap();
    s.edit("pose", |e| {
        e.set_scene_keyform(
            &binding,
            SceneKeyform::Property {
                samples,
                key: PropertyKey::Bone {
                    bone: target.clone(),
                    channel: C::Rotation,
                },
                value: ShapeValue::Scalar { value: 62. },
            },
        )
    })
    .unwrap();
    op(
        &mut s,
        &binding,
        O::RemoveAxis {
            axis_id: axis.clone(),
            reduction: Some(R::Resample(0.25)),
            keep_pending: true,
        },
    );
    assert_eq!(
        s.snapshot()
            .document()
            .bone(&target)
            .unwrap()
            .setup
            .rotation,
        47.
    );
    assert!(s
        .snapshot()
        .document()
        .scene_binding(&binding)
        .unwrap()
        .track
        .is_empty());
    roundtrip(&s);
    op(
        &mut s,
        &binding,
        O::SetParameter {
            axis_id: axis.clone(),
            parameter_id: PARAMETER_ID.into(),
            reduction: None,
        },
    );
    let table = s
        .snapshot()
        .document()
        .scene_binding(&binding)
        .unwrap()
        .track
        .properties()
        .unwrap();
    assert_eq!(table.len(), 2);
    assert!((0..2).all(|i| table.bone_local(i, Default::default()).unwrap().rotation == 47.));
}

#[test]
fn bone_reflection_resampling_keeps_the_first_selected_sample() {
    let mut s = base();
    let t = id(1610);
    let b = id(1611);
    s.edit("bone", |e| {
        e.create_bone(
            None,
            Bone {
                id: t.clone(),
                ..Default::default()
            },
        )
    })
    .unwrap();
    apply(
        &mut s,
        E::Grid(G::Create {
            id: b.clone(),
            target: T::Scene(t.clone()),
        }),
    );
    op(
        &mut s,
        &b,
        O::AddAxis {
            axis: BindingAxis::new(PARAMETER_ID, vec![0., 1.]),
        },
    );
    let binding = s.snapshot().document().scene_binding(&b).unwrap();
    let axis = binding.axes[0].id.clone();
    let samples = GridLayout::new(&binding.axes).sample_ids(1).unwrap();
    s.edit("reflect", |e| {
        e.set_scene_keyform(
            &b,
            SceneKeyform::Property {
                samples,
                key: PropertyKey::Bone {
                    bone: t,
                    channel: C::ReflectX,
                },
                value: ShapeValue::Reflection { value: true },
            },
        )
    })
    .unwrap();
    let before = s.snapshot().document().clone();
    op(
        &mut s,
        &b,
        O::InsertSample {
            axis_id: axis,
            id: id(1612),
            value: 0.5,
        },
    );
    let binding = s.snapshot().document().scene_binding(&b).unwrap();
    let table = binding.track.properties().unwrap();
    let values = [0, 1, 2].map(|i| table.bone_local(i, Default::default()).unwrap().reflect_x);
    assert_eq!(values, [false, false, true]);
    assert_eq!(roundtrip(&s).scene_binding(&b), Some(binding));
    s.undo(s.version()).unwrap();
    assert_eq!(
        s.snapshot().document().scene_binding(&b),
        before.scene_binding(&b)
    );
}
