//! Reproducible reader-first checkpoint. Build once before the default-version
//! switch and keep a copy of the executable outside Cargo's rebuild path.
//! function_roundtrip input.zipzi new-output.zipzi [edit-blink|edit-joy]
use std::{path::PathBuf, sync::Arc};
use zipzi_sdk::{AuthoringSession, ProjectIo};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let input = std::path::absolute(PathBuf::from(args.next().ok_or("missing source")?))?;
    let output = std::path::absolute(PathBuf::from(args.next().ok_or("missing destination")?))?;
    if output.try_exists()? {
        return Err("use a new path for the copy".into());
    }
    let io = ProjectIo::new(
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
        Some(_) => return Err("expected edit-blink or edit-joy".into()),
    }
    let expected = session.snapshot().document().function_data()?;
    session.save_as(&io, &output, None, || true)?;
    let (reopened, diagnostics) = AuthoringSession::open(&io, &output, || true)?;
    let doc = reopened.snapshot().document();
    assert!(diagnostics.is_empty());
    assert_eq!(doc.function_data()?, expected);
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
