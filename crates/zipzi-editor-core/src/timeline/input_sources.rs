//! Trace a composite output back to coordinates on its caller. If an
//! argument is remapped, visit the mapping's own keys, never the callee's
//! local key times. Work from output ports so sibling calls stay separate.
use std::collections::HashSet;
use zipzi_core::{
    function::{Argument, Call, FunctionDef, FunctionProgram, StepTrack},
    state::DocumentState,
};

pub(crate) struct InputSource<'a> {
    pub axis: &'a str,
    pub definition: &'a FunctionDef,
    pub formal: &'a str,
    pub direct: bool,
    pub owner: Option<(&'a str, &'a str)>,
}

impl InputSource<'_> {
    pub fn samples(&self) -> Option<Vec<f32>> {
        let Self {
            definition: def,
            formal,
            ..
        } = *self;
        match def {
            FunctionDef::Curve(curve) if formal == curve.input_id => Some(
                std::iter::once(curve.initial.time)
                    .chain(curve.segments.iter().map(|s| s.end.time))
                    .collect(),
            ),
            FunctionDef::Steps(track) if formal == StepTrack::INPUT => {
                Some(track.keys.iter().map(|k| k.coordinate).collect())
            }
            FunctionDef::Table(t) => t
                .axes
                .iter()
                .find(|a| !a.unassigned && a.id == formal)
                .map(|a| a.samples.iter().map(|s| s.value).collect()),
            _ => None,
        }
    }
}

pub(crate) fn trace_inputs<'a>(
    model: &'a DocumentState,
    program: &'a FunctionProgram,
    root: &'a str,
    first: &'a Call,
    port: &'a str,
    mut visit: impl FnMut(InputSource<'a>),
) {
    let mut pending = vec![(vec![first], port, true)];
    let mut seen = HashSet::new();
    while let Some((mut path, port, direct)) = pending.pop() {
        let Some(call) = path.last().copied() else {
            continue;
        };
        if !seen.insert((path.iter().map(|c| &c.id).collect::<Vec<_>>(), port, direct)) {
            continue;
        }
        let Some(def) = program.definition(&call.function_id) else {
            continue;
        };
        if matches!(def, FunctionDef::Composite(_)) {
            if let Ok((child, output)) = program.output_call(&call.function_id, port) {
                path.push(child);
                pending.push((path, output, direct));
            }
            continue;
        }
        for (formal, arg) in &call.arguments {
            let mut arg = arg;
            let mut parents = &path[..path.len() - 1];
            let mut owner = None;
            while let (Argument::Input(input), Some((parent, rest))) = (arg, parents.split_last()) {
                let Some(value) = parent.arguments.get(input) else {
                    break;
                };
                // Only follow unchanged input coordinates to the closest
                // named definition. Never project a remapped time as an axis key.
                if owner.is_none() && model.function_catalog().contains_key(&parent.function_id) {
                    owner = Some((parent.function_id.as_str(), input.as_str()));
                }
                arg = value;
                parents = rest;
            }
            match arg {
                Argument::Output { call_id, output_id } => {
                    let scope = parents.last().map_or(root, |c| c.function_id.as_str());
                    if let Some(producer) = program.call(scope, call_id) {
                        let mut next = parents.to_vec();
                        next.push(producer);
                        pending.push((next, output_id, false));
                    }
                }
                Argument::Input(axis) if parents.is_empty() => {
                    // Direct sampled layouts still own editable keys and paired-pad cells.
                    if direct && matches!(def, FunctionDef::Table(_) | FunctionDef::Steps(_)) {
                        owner = None;
                    }
                    visit(InputSource {
                        axis,
                        definition: def,
                        formal,
                        direct,
                        owner,
                    });
                }
                _ => {}
            }
        }
    }
}
