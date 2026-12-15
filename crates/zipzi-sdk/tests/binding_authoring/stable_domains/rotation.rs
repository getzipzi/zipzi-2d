use super::*;
use zipzi_core::BindingAxisEditing;
use zipzi_core::SceneTrackEvaluation;

#[test]
fn pending_axis_activation_reads_current_rotation_base_and_keeps_identity() {
    let mut s = base();
    let target = id(1601);
    let binding = id(1602);
    let pending = BindingAxis::new("", vec![0., 1.]);
    let axis = pending.id.clone();
    {
        let mut draft = s.begin_draft();
        draft
            .batch(draft.source(), |e| {
                crate::support::insert_transform(
                    e,
                    Transform {
                        id: target.clone(),
                        ..Default::default()
                    },
                )
            })
            .and_then(|value| {
                let prepared = draft.prepare("rotation")?;
                s.publish(prepared).map(|receipt| (value, receipt))
            })
    }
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
    let Some(zipzi_core::state::SceneFunction::Rotation(pending)) =
        waiting.scene_function(&binding)
    else {
        panic!("missing rotation function")
    };
    assert!(pending.definition.axes[0].unassigned);
    assert!(pending.call.arguments.is_empty());
    assert!(pending.definition.keyforms.is_empty());
    assert!(s
        .snapshot()
        .document()
        .scene_binding(&binding)
        .unwrap()
        .track
        .is_empty());
    let mut t = s.snapshot().document().transform(&target).unwrap().clone();
    t.rotation_mut().unwrap().pose.angle = 42.;
    {
        let mut draft = s.begin_draft();
        draft
            .batch(draft.source(), |e| e.replace_transform(t))
            .and_then(|value| {
                let prepared = draft.prepare("latest base")?;
                s.publish(prepared).map(|receipt| (value, receipt))
            })
    }
    .unwrap();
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
    assert!(b.track.samples().all(|s| s.rotation.angle == 42.));
    let active = s.snapshot().document().scene_function(&binding);
    let Some(zipzi_core::state::SceneFunction::Rotation(source)) = active else {
        panic!("missing rotation function")
    };
    assert_eq!(source.call.function_id, pending.call.function_id);
    assert!(!source.definition.axes[0].unassigned);
    assert_eq!(source.call.arguments[&axis].input().unwrap(), PARAMETER_ID);
    assert_eq!(source.definition.keyforms[1].rotation.angle, 42.);
    assert_eq!(roundtrip(&s).scene_function(&binding), active);
    let mut f = match &b.track {
        SceneTrack::Rotation { keyforms, .. } => keyforms[1].clone(),
        _ => panic!(),
    };
    f.rotation.angle = 62.;
    {
        let mut draft = s.begin_draft();
        draft
            .batch(draft.source(), |e| {
                e.set_scene_keyform(&binding, SceneKeyform::Rotation(f))
            })
            .and_then(|value| {
                let prepared = draft.prepare("pose")?;
                s.publish(prepared).map(|receipt| (value, receipt))
            })
    }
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
            .transform(&target)
            .unwrap()
            .rotation()
            .unwrap()
            .pose
            .angle,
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
    assert!(s
        .snapshot()
        .document()
        .scene_binding(&binding)
        .unwrap()
        .track
        .samples()
        .all(|s| s.rotation.angle == 47.));
}

#[test]
fn rotation_reflection_resampling_rejects_atomically() {
    let mut s = base();
    let t = id(1610);
    let b = id(1611);
    {
        let mut draft = s.begin_draft();
        draft
            .batch(draft.source(), |e| {
                crate::support::insert_transform(
                    e,
                    Transform {
                        id: t.clone(),
                        ..Default::default()
                    },
                )
            })
            .and_then(|value| {
                let prepared = draft.prepare("rotation")?;
                s.publish(prepared).map(|receipt| (value, receipt))
            })
    }
    .unwrap();
    apply(
        &mut s,
        E::Grid(G::Create {
            id: b.clone(),
            target: T::Scene(t),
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
    let mut f = match &binding.track {
        SceneTrack::Rotation { keyforms, .. } => keyforms[1].clone(),
        _ => panic!(),
    };
    f.rotation.reflect_x = true;
    {
        let mut draft = s.begin_draft();
        draft
            .batch(draft.source(), |e| {
                e.set_scene_keyform(&b, SceneKeyform::Rotation(f))
            })
            .and_then(|value| {
                let prepared = draft.prepare("reflect")?;
                s.publish(prepared).map(|receipt| (value, receipt))
            })
    }
    .unwrap();
    let v = s.version();
    let h = s.history_state();
    let error = crate::support::binding(
        &s,
        E::Grid(G::Edit {
            owner: b,
            operation: O::InsertSample {
                axis_id: axis,
                id: id(1612),
                value: 0.5,
            },
        }),
    )
    .unwrap_err();
    assert_eq!(error.code.as_str(), "DISCRETE_ROTATION_NOT_REPRESENTABLE");
    assert_eq!(s.version(), v);
    assert_eq!(s.history_state(), h);
}
