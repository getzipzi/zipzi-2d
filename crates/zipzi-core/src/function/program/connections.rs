//! Source discovery for an existing local argument. Only the requested page
//! performs edit validation. No trial builder is published or retained.
use super::*;
use crate::state::DocumentState;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct FunctionConnections {
    pub unit: Unit,
    pub current: FunctionValue,
    pub records: Vec<ConnectionSource>,
    pub next_offset: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct ConnectionSource {
    pub value: FunctionValue,
    pub unit: Unit,
    pub requires_session: bool,
    pub error: Option<Status>,
    pub suggested_mapping: Option<ScalarOp>,
}

impl FunctionProgram {
    /// The editable numeric signature in declaration order. Curves without a
    /// signature are owned by their native track and have no editable ports.
    pub fn scalar_inputs(&self, id: &str) -> Vec<(&str, Unit)> {
        match self.definition(id) {
            Some(FunctionDef::ScalarOp(op)) => op.ports().collect(),
            Some(FunctionDef::Composite(c)) => c
                .inputs
                .iter()
                .map(|p| (p.id.as_str(), p.domain.unit()))
                .collect(),
            Some(FunctionDef::Curve(curve)) => curve
                .signature
                .map(|s| (curve.input_id.as_str(), s.domain.unit()))
                .into_iter()
                .collect(),
            _ => vec![],
        }
    }

    fn scalar_sources<'a>(
        &'a self,
        owner: &'a str,
        scope: &'a Composite,
    ) -> impl Iterator<Item = ConnectionSource> + 'a {
        let inputs = scope.inputs.iter().map(|p| ConnectionSource {
            value: FunctionValue::Input {
                input: p.id.clone(),
            },
            unit: p.domain.unit(),
            requires_session: false,
            error: None,
            suggested_mapping: None,
        });
        let calls = scope.calls.iter().flat_map(move |call| {
            self.scalar_outputs(&call.function_id)
                .into_iter()
                .map(move |(output, unit)| ConnectionSource {
                    value: FunctionValue::Output {
                        call: call.id.clone(),
                        output: output.into(),
                    },
                    unit,
                    requires_session: self.schedules[owner].blocked_call(
                        &self.graph,
                        &self.schedules,
                        call,
                        output,
                    ),
                    error: None,
                    suggested_mapping: None,
                })
        });
        inputs.chain(calls)
    }
}

fn set_argument(owner: &str, call: &str, port: &str, value: FunctionValue) -> FunctionEdit {
    FunctionEdit::SetArgument {
        owner: owner.into(),
        call: call.into(),
        argument: FunctionArgument {
            port: port.into(),
            value,
        },
    }
}

impl ConnectionSource {
    /// Build the explicit adapter offered by the source menu. The caller
    /// chooses both endpoint pairs before submitting this as one edit batch.
    pub fn remap(
        &self,
        owner: &str,
        call: &str,
        port: &str,
        from: [f32; 2],
        to: [f32; 2],
    ) -> Result<Vec<FunctionEdit>, Status> {
        let Some(operation @ ScalarOp::Remap { input, unit }) = self.suggested_mapping else {
            return Err(Status::error("INCOMPATIBLE_FUNCTION_INPUT", port));
        };
        let literal = |port: &str, unit, value| FunctionArgument {
            port: port.into(),
            value: FunctionValue::Constant { unit, value },
        };
        let id = uuid::Uuid::new_v4().to_string();
        Ok(vec![
            FunctionEdit::AddScalarOp {
                owner: owner.into(),
                id: id.clone(),
                function: uuid::Uuid::new_v4().to_string(),
                operation,
                arguments: vec![
                    FunctionArgument {
                        port: "x".into(),
                        value: self.value.clone(),
                    },
                    literal("from", input, from[0]),
                    literal("to", input, from[1]),
                    literal("start", unit, to[0]),
                    literal("end", unit, to[1]),
                ],
            },
            set_argument(
                owner,
                call,
                port,
                FunctionValue::Output {
                    call: id,
                    output: ScalarOp::OUTPUT.into(),
                },
            ),
        ])
    }
}

impl DocumentState {
    /// Query an existing destination on a frozen document or Draft snapshot.
    /// Fixed values can always be entered separately in the destination unit.
    pub fn function_connections(
        &self,
        owner: &str,
        call: &str,
        port: &str,
        offset: usize,
        limit: usize,
    ) -> Result<FunctionConnections, Status> {
        if !(1..=32).contains(&limit) {
            return Err(Status::error(
                "RESOURCE_LIMIT",
                "Connection page size must be 1–32",
            ));
        }
        let program = self.function_snapshot()?;
        let Some(FunctionDef::Composite(scope)) = program.definition(owner) else {
            return Err(Status::error("MISSING_COMPOSITE", owner));
        };
        let dest = scope
            .calls
            .iter()
            .find(|c| c.id == call)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", call))?;
        let unit = program
            .scalar_inputs(&dest.function_id)
            .into_iter()
            .find(|(p, _)| *p == port)
            .map(|(_, u)| u)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_INPUT", port))?;
        let current = FunctionValue::from(&dest.arguments[port]);
        let mut sources = program.scalar_sources(owner, scope).skip(offset);
        let mut records = Vec::new();
        for mut source in sources.by_ref().take(limit) {
            if unit != source.unit {
                source.error = Some(Status::error(
                    "INCOMPATIBLE_FUNCTION_INPUT",
                    format!("{owner}/{call}/{port} ({:?} → {unit:?})", source.unit),
                ));
                if self.scalar_functions_enabled() && !source.requires_session {
                    source.suggested_mapping = Some(ScalarOp::Remap {
                        input: source.unit,
                        unit,
                    });
                    // A unit conversion cannot fix cycles or a locked target.
                    // Probe a valid interval before offering the mapping.
                    let mut trial = self.builder();
                    let edits = source.remap(owner, call, port, [0., 1.], [0., 1.])?;
                    if let Err(e) = trial
                        .edit_function_batch(edits)
                        .and_then(|_| trial.preview())
                    {
                        source.suggested_mapping = None;
                        source.error = Some(e);
                    }
                }
            } else {
                let mut builder = self.builder();
                source.error = builder
                    .edit_function(set_argument(owner, call, port, source.value.clone()))
                    .and_then(|_| builder.preview())
                    .err();
            }
            records.push(source);
        }
        let next_offset = sources.next().map(|_| offset + records.len());
        Ok(FunctionConnections {
            unit,
            current,
            records,
            next_offset,
        })
    }
}
