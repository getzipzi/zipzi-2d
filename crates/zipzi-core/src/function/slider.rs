//! A constraint owns the position in the solver. Its instance owns one
//! ordinary call. The legacy target used by the rig editor is a projection
//! of that call, never a second reference in the document.
use super::*;
use crate::skeleton::{ConstraintKind, RigConstraint};

pub fn slider_instance(id: &str) -> String {
    format!("slider/{id}")
}

fn binding(
    graph: &FunctionGraph,
    c: &RigConstraint,
    budget: &mut usize,
) -> Result<(FunctionDef, Instance), Status> {
    let missing = || {
        Status::error(
            "MISSING_SLIDER_MOTION",
            format!("{} / {}", c.name, c.target),
        )
    };
    let motion = graph.instances.get(&c.target).ok_or_else(missing)?;
    let Some(FunctionDef::Composite(source)) = graph.functions.get(&motion.function_id) else {
        return Err(missing());
    };
    let ConstraintKind::Slider { looping, .. } = c.kind else {
        unreachable!()
    };
    if !matches!(&source.inputs[..], [input] if input.id=="time" && matches!(input.domain,Domain::Seconds{..}))
    {
        return Err(missing());
    }
    *budget = budget
        .checked_sub(motion.applications.len() + 1)
        .ok_or_else(|| Status::error("RESOURCE_LIMIT", "Slider application limit exceeded"))?;
    let call = Call {
        id: "sample".into(),
        function_id: motion.function_id.clone(),
        arguments: BTreeMap::from([("time".into(), Argument::Input("time".into()))]),
        weights: None,
    };
    // At a rig position we can only consume skeletal outputs. In particular
    // calling Blink here must not overwrite an already resolved EyeOpen.
    let skeletal = motion.applications.iter().any(|app| {
        app.target.skeletal_channel().is_some() || app.target.selection().is_some() || app.mesh_deform().is_some() ||
        matches!(app.target,Target::Timeline{ref channel} if !matches!(channel,TimelineTarget::Events))
    });
    if !skeletal
        && motion
            .applications
            .iter()
            .any(|a| a.target.control_id().is_some())
    {
        return Err(Status::error(
            "UNSUPPORTED_SLIDER_TARGET",
            format!("{} / {} / no skeletal output", c.name, c.target),
        ));
    }
    // Multiple applications can consume one export. Events are player-only.
    let applications: Vec<_> = motion
        .applications
        .iter()
        .filter(|a| {
            a.target.control_id().is_none()
                && !matches!(
                    a.target,
                    Target::Timeline {
                        channel: TimelineTarget::Events
                    }
                )
        })
        .cloned()
        .collect();
    let mut seen = HashSet::new();
    let outputs = applications
        .iter()
        .filter(|a| seen.insert(&a.output_id))
        .map(|a| Export {
            id: a.output_id.clone(),
            call_id: call.id.clone(),
            output_id: a.output_id.clone(),
        })
        .collect();
    let def = FunctionDef::Composite(Composite {
        inputs: source.inputs.clone(),
        calls: vec![call],
        outputs,
    });
    Ok((
        def,
        Instance {
            mix_modes: Default::default(),
            function_id: slider_instance(&c.id),
            drivers: BTreeMap::from([("time".into(), Driver::Clock { looping })]),
            applications,
        },
    ))
}

/// Compile the same binding for queries, the solver and native storage.
pub fn bind_slider_calls<'a>(
    graph: &mut FunctionGraph,
    constraints: impl IntoIterator<Item = &'a RigConstraint>,
) -> Result<(), Status> {
    let mut budget = MAX_EXPANDED_CALLS;
    for c in constraints {
        if !matches!(c.kind, ConstraintKind::Slider { .. }) {
            continue;
        }
        let (def, inst) = binding(graph, c, &mut budget)?;
        let id = inst.function_id.clone();
        if graph.functions.contains_key(&id) || graph.instances.contains_key(&id) {
            return Err(Status::error("DUPLICATE_SLIDER_INSTANCE", id));
        }
        graph.functions.insert(id.clone(), def);
        graph.instances.insert(id, inst);
    }
    Ok(())
}

/// Only accept bindings the rig authoring projection can represent exactly.
/// An unknown argument, target, mix or extra call must never vanish on save.
pub fn restore_slider_calls(
    graph: &mut FunctionGraph,
    motions: &[String],
    constraints: &mut [RigConstraint],
) -> Result<(), Status> {
    let mut by_def = HashMap::new();
    for id in motions {
        let Some(inst) = graph.instances.get(id) else {
            continue;
        };
        if by_def.insert(inst.function_id.clone(), id).is_some() {
            return Err(Status::error("AMBIGUOUS_SLIDER_MOTION", id));
        }
    }
    let mut budget = MAX_EXPANDED_CALLS;
    for c in constraints {
        if !matches!(c.kind, ConstraintKind::Slider { .. }) {
            continue;
        }
        let id = slider_instance(&c.id);
        let invalid = || Status::error("INVALID_SLIDER_CALL", &id);
        if c.target != id {
            return Err(invalid());
        }
        let instance = graph.instances.remove(&id).ok_or_else(invalid)?;
        let def = graph.functions.remove(&id).ok_or_else(invalid)?;
        let FunctionDef::Composite(body) = &def else {
            return Err(invalid());
        };
        let call = body.calls.first().ok_or_else(invalid)?;
        c.target = (*by_def.get(&call.function_id).ok_or_else(invalid)?).clone();
        if binding(graph, c, &mut budget)? != (def, instance) {
            return Err(invalid());
        }
    }
    Ok(())
}
