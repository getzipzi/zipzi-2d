//! Edit a project, save to a new path, then reopen and compare graph and host data.
//! function_roundtrip input.zipzi new-output.zipzi [upgrade|share|detach|edit-shared|edit-blink|edit-joy|edit-narrow|smile|turn|look|happy|soften|grid|center|dynamic|edit-add|edit-physics|edit-pose|edit-slider]
#[path = "function_roundtrip/look.rs"]
mod look;
#[path = "function_roundtrip/smile.rs"]
mod smile;
#[path = "function_roundtrip/stages.rs"]
mod stages;
use std::{path::PathBuf, sync::Arc};
use zipzi_sdk::{AuthoringSession, ProjectIo};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let input = std::path::absolute(PathBuf::from(args.next().ok_or("missing source")?))?;
    let output = std::path::absolute(PathBuf::from(args.next().ok_or("missing destination")?))?;
    if output.try_exists()? {
        return Err("use a new path for the copy".into());
    }
    let mut io = ProjectIo::new(
        output.parent().ok_or("missing parent")?.join("cache"),
        Default::default(),
    );
    let (mut session, diagnostics) = AuthoringSession::open(&io, &input, || true)?;
    if !diagnostics.is_empty() {
        return Err(format!("{diagnostics:?}").into());
    }
    let read = session.project().unwrap().document_version();
    match args
        .next()
        .as_deref()
        .map(|s| s.to_string_lossy())
        .as_deref()
    {
        None => {}
        Some("upgrade") => io = io.for_upgrade_copy(),
        Some("share") => stages::share(&mut session)?,
        Some("detach") => stages::detach(&mut session)?,
        Some("verify") => {
            stages::verify(session.snapshot().document());
        }
        Some("edit-blink") => {
            let doc = session.snapshot().document();
            let mut blink = doc
                .motion_order()
                .iter()
                .filter_map(|id| doc.motion(id))
                .find(|m| m.name == "Blink")
                .ok_or("missing Blink")?
                .clone();
            let rig = blink.skeletal.as_mut().ok_or("missing Blink rig")?;
            let track = Arc::make_mut(&mut rig.channels)
                .scalars
                .first_mut()
                .ok_or("missing Lid")?;
            let point = &mut Arc::make_mut(&mut track.curve.segments)
                .first_mut()
                .ok_or("missing key")?
                .end;
            if (point.time - 10. / 30.).abs() > 0.00001 {
                return Err("unexpected source key".into());
            }
            point.value = 24.;
            let mut draft = session.begin_draft();
            draft.batch(draft.source(), |c| c.replace_motion(blink))?;
            session.publish(draft.prepare("Change Blink eyelid angle")?)?;
        }
        Some("soften") => {
            use zipzi_core::function::{ExtractionScope, FunctionEdit};
            let mut draft = session.begin_draft();
            draft.batch(draft.source(), |c| {
                c.edit_function(FunctionEdit::ExtractPure {
                    owner: smile::RESPONSE.into(),
                    definition: "Soften".into(),
                    name: "Soften".into(),
                    call: "soft".into(),
                    calls: vec!["eyeRatio".into()],
                    scope: ExtractionScope::Selected,
                })
            })?;
            session.publish(draft.prepare("Extract eye ratio")?)?;
        }
        Some(mode @ ("smile" | "happy" | "look" | "turn" | "grid" | "center" | "dynamic")) => {
            let mut draft = session.begin_draft();
            let edit = match mode {
                "turn" => smile::turn,
                "look" => look::create,
                "happy" => smile::happy,
                "grid" => smile::grid,
                "center" => smile::center,
                "smile" => smile::create,
                _ => smile::dynamic,
            };
            draft.batch(draft.source(), edit)?;
            session.publish(draft.prepare(mode)?)?;
        }
        Some("edit-narrow") => {
            use zipzi_core::function::{FunctionEdit, Unit};
            let mut draft = session.begin_draft();
            draft.batch(draft.source(), |c| {
                c.edit_function(FunctionEdit::ScalarKey {
                    owner: "NarrowEyes".into(),
                    call: "gain".into(),
                    axis: "x".into(),
                    unit: Unit::Ratio,
                    coordinate: 1.,
                    value: 0.25,
                })
            })?;
            session.publish(draft.prepare("Adjust the shared eye ratio")?)?;
        }
        Some("edit-joy") => {
            use zipzi_core::function::{FunctionEdit, Unit};
            let mut draft = session.begin_draft();
            draft.batch(draft.source(), |c| {
                c.edit_function(FunctionEdit::ScalarKey {
                    owner: "HappyFace".into(),
                    call: "delta".into(),
                    axis: "x".into(),
                    unit: Unit::Control,
                    coordinate: 1.,
                    value: 0.4,
                })
            })?;
            session.publish(draft.prepare("Halve the smile at maximum Joy")?)?;
        }
        Some("edit-add") => {
            let doc = session.snapshot().document();
            let mut add = doc
                .expression_order()
                .iter()
                .filter_map(|id| doc.expression(id))
                .find(|e| e.name == "Add")
                .ok_or("missing Add")?
                .clone();
            let entry = add.entries.first_mut().ok_or("missing contribution")?;
            entry.value = if entry.value == 0.2 { 0.4 } else { 0.2 };
            let mut draft = session.begin_draft();
            draft.batch(draft.source(), |c| c.replace_expression(add))?;
            session.publish(draft.prepare("Change Add contribution")?)?;
        }
        Some("edit-shared") => {
            let doc = session.snapshot().document();
            let links = doc.physics_links();
            let (right, left) = links.iter().next().ok_or("missing shared rig")?;
            let mut asset = doc.physics().as_deref().unwrap().clone();
            let group = Arc::make_mut(
                asset
                    .data
                    .settings
                    .iter_mut()
                    .find(|g| g.id == *right)
                    .unwrap(),
            );
            group.vertices[1].mobility = 0.37;
            let mut draft = session.begin_draft();
            draft.batch(draft.source(), |c| c.replace_physics(Some(asset)))?;
            session.publish(draft.prepare("Tune shared mobility")?)?;
            for g in &session
                .snapshot()
                .document()
                .physics()
                .as_ref()
                .unwrap()
                .data
                .settings
            {
                if &g.id == left || &g.id == right {
                    assert_eq!(g.vertices[1].mobility, 0.37);
                }
            }
        }
        Some("edit-physics") => {
            let mut asset = session
                .snapshot()
                .document()
                .physics()
                .as_deref()
                .ok_or("missing physics")?
                .clone();
            let group = Arc::make_mut(asset.data.settings.first_mut().ok_or("missing group")?);
            group.enabled = !group.enabled;
            let mut draft = session.begin_draft();
            draft.batch(draft.source(), |c| c.replace_physics(Some(asset)))?;
            session.publish(draft.prepare("Toggle physics group")?)?;
        }
        Some("edit-pose") => {
            let mut pose = session
                .snapshot()
                .document()
                .pose()
                .as_deref()
                .ok_or("missing Pose")?
                .clone();
            pose.fade_in = Some(if pose.fade_in == Some(0.35) {
                0.5
            } else {
                0.35
            });
            let mut draft = session.begin_draft();
            draft.batch(draft.source(), |c| c.replace_pose(Some(pose)))?;
            session.publish(draft.prepare("Retune Pose fade")?)?;
        }
        Some("edit-slider") => {
            let doc = session.snapshot().document();
            let id = &doc
                .rig()
                .ok_or("missing rig")?
                .constraints
                .iter()
                .find(|c| c.name == "pose")
                .ok_or("missing pose slider")?
                .target;
            let mut motion = doc.motion(id).ok_or("missing target")?.clone();
            let rig = motion.skeletal.as_mut().ok_or("missing target channels")?;
            let track = Arc::make_mut(&mut rig.channels)
                .scalars
                .first_mut()
                .ok_or("missing lid")?;
            let key = &mut Arc::make_mut(&mut track.curve.segments)
                .first_mut()
                .ok_or("missing end key")?
                .end;
            key.value = if key.value == 20. { 24. } else { 20. };
            let mut draft = session.begin_draft();
            draft.batch(draft.source(), |c| c.replace_motion(motion))?;
            session.publish(draft.prepare("Move slider target key")?)?;
        }
        Some(_) => return Err("unknown round-trip edit".into()),
    }
    let before = session.snapshot().clone();
    let expected = before.document().function_data()?;
    session.save_as(&io, &output, None, || true)?;
    let (reopened, diagnostics) = AuthoringSession::open(&io, &output, || true)?;
    let doc = reopened.snapshot().document();
    assert!(diagnostics.is_empty());
    assert_eq!(doc.function_data()?, expected);
    assert_eq!(
        doc.function_snapshot()?.graph(),
        before.document().function_snapshot()?.graph()
    );
    assert_eq!(doc.physics(), before.document().physics());
    assert_eq!(doc.pose(), before.document().pose());
    assert_eq!(doc.rig(), before.document().rig());
    for id in before.document().expression_order() {
        assert_eq!(doc.expression(id), before.document().expression(id));
    }
    for id in before.document().motion_order() {
        assert_eq!(doc.motion(id), before.document().motion(id));
    }
    println!(
        "v{read} -> v{}  {}",
        reopened.project().unwrap().document_version(),
        output.display()
    );
    if doc.function_program().is_some_and(|p| p.drives_controls()) {
        let mut inputs = doc
            .parameter_order()
            .iter()
            .filter(|id| doc.parameter(id).unwrap().name == "Joy")
            .map(|id| (id.clone(), 1.))
            .collect();
        let frame = doc.apply_character_controls(&mut inputs)?.unwrap();
        for row in &frame.contributions {
            println!(
                "{} {:?} {} -> {}",
                doc.parameter(&row.parameter).unwrap().name,
                row.source.path,
                row.before,
                row.after
            );
        }
    }
    for id in doc.motion_order() {
        let motion = doc.motion(id).unwrap();
        if doc.function_calls(id).next().is_none() {
            continue;
        }
        for frame in [20, 30, 40, 48] {
            let values: Vec<_> = doc
                .sample_motion_calls(id, frame as f32 / 30.)?
                .iter()
                .map(|(_, sample)| sample.scalar())
                .collect();
            println!("{} {frame} {values:?}", motion.name);
        }
    }
    Ok(())
}
