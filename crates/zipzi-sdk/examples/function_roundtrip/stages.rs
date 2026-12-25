//! Cross-build fixture authoring and executable state checks.
use super::*;
use zipzi_core::{
    document::{MotionCurve, MotionKey, MotionSegment, PhysicsProperty, PhysicsTarget},
    function::FunctionEdit,
    state::DocumentState,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn share(session: &mut AuthoringSession) -> Result<()> {
    let doc = session.snapshot().document();
    let mut asset = doc.physics().as_deref().ok_or("missing physics")?.clone();
    let id = || uuid::Uuid::new_v4().to_string();
    let target = |id: &str| PhysicsTarget::Resolved {
        parameter_id: id.to_string(),
    };
    let mut parameters = Vec::new();
    for name in ["HeadY", "LeftClip", "RightTip"] {
        let mut param = doc.parameter_by_runtime_id("ParamX").unwrap().clone();
        param.runtime_id = name.to_string();
        param.name = name.to_string();
        param.id = id();
        parameters.push(param);
    }
    let left = Arc::make_mut(&mut asset.data.settings[0]);
    let mut right = left.clone();
    right.id = id();
    right.external_id = "Right".into();
    right.inputs[0].id = id();
    right.inputs[0].source = target(&parameters[0].id);
    for v in &mut right.vertices {
        v.id = id();
    }
    right.outputs[0].id = id();
    right.outputs[0].destination = target(&parameters[2].id);
    right.outputs[0].node_id = right.vertices[1].id.clone();
    let mut clip = left.outputs[0].clone();
    clip.id = id();
    clip.destination = target(&parameters[1].id);
    left.outputs.push(clip);
    let share = FunctionEdit::SharePhysics {
        group: right.id.clone(),
        source: left.id.clone(),
    };
    asset
        .data
        .meta
        .dictionary
        .push(zipzi_core::physics::PhysicsDictionaryEntry {
            id: right.id.clone(),
            name: "Right".into(),
            extensions: Default::default(),
        });
    asset.data.settings.push(Arc::new(right));
    let add = doc.expression(&doc.expression_order()[0]).unwrap();
    let curve = FunctionEdit::ExpressionCurve {
        entry: add.entries[0].id.clone(),
        fps: 30.,
        segments: vec![MotionSegment::new(
            MotionKey {
                id: id(),
                time: 2.,
                value: 0.6,
            },
            MotionCurve::Linear {},
        )],
    };
    let mut draft = session.begin_draft();
    draft.batch(draft.source(), |c| {
        for p in parameters {
            c.create_parameter(p)?;
        }
        c.replace_physics(Some(asset))?;
        c.edit_function_batch(vec![share, curve])
    })?;
    session.publish(draft.prepare("Create two independent uses of one rig")?)?;
    verify(session.snapshot().document());
    Ok(())
}

pub fn verify(doc: &DocumentState) -> Vec<f32> {
    let groups = &doc.physics().as_ref().unwrap().data.settings;
    let (left, right) = (&groups[0], &groups[1]);
    let x = left.inputs[0].source.parameter_id().unwrap();
    let mut preview = zipzi_animation::MotionPreview::new(doc);
    let mut control = zipzi_animation::MotionPreview::new(doc);
    preview.schedule_parameter_input(x, 0.1, 1.).unwrap();
    preview.schedule_parameter_input(x, 0.2, 0.).unwrap();
    let mut trajectory = vec![];
    for _ in 0..120 {
        preview.advance(1. / 60.).unwrap();
        control.advance(1. / 60.).unwrap();
        let states = preview.function_states();
        assert_eq!(states.len(), 2);
        assert_ne!(states[0].address, states[1].address);
        assert_eq!(states[0].integrations, states[1].integrations);
        let read = |p: &zipzi_animation::MotionPreview, i: usize, output: &str| {
            p.physics_output(&p.function_states()[i].address, output)
                .unwrap()
                .raw
        };
        let tip = read(&preview, 0, &left.outputs[0].id);
        assert_eq!(tip, read(&preview, 0, &left.outputs[1].id));
        assert_eq!(
            read(&preview, 1, &right.outputs[0].id),
            read(&control, 1, &right.outputs[0].id)
        );
        assert_eq!(preview.function_states(), states);
        trajectory.push(tip);
    }
    assert!(trajectory.iter().any(|v| v.abs() > 0.001));
    trajectory
}

pub fn detach(session: &mut AuthoringSession) -> Result<()> {
    let doc = session.snapshot().document();
    let groups = &doc.physics().as_ref().unwrap().data.settings;
    assert!(groups.iter().all(|g| g.vertices[1].mobility == 0.37));
    let old = doc.native_stage_graph()?;
    let reference = verify(doc);
    let edit = FunctionEdit::IndependentPhysics {
        group: groups[1].id.clone(),
        changes: vec![PhysicsProperty::VertexMobility {
            id: groups[1].vertices[1].id.clone(),
            value: 0.61,
        }],
    };
    let mut draft = session.begin_draft();
    draft.batch(draft.source(), |c| c.edit_function(edit))?;
    session.publish(draft.prepare("Detach and tune the right strand")?)?;
    let changed = session.snapshot().document();
    assert!(changed.physics_links().is_empty());
    let groups = &changed.physics().as_ref().unwrap().data.settings;
    assert_eq!(groups[0].vertices[1].mobility, 0.37);
    assert_eq!(groups[1].vertices[1].mobility, 0.61);
    assert_eq!(verify(changed), reference);
    session.undo(session.version())?;
    assert_eq!(session.snapshot().document().native_stage_graph()?, old);
    session.redo(session.version())?;
    assert!(session.snapshot().document().physics_links().is_empty());
    Ok(())
}
