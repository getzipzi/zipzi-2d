//! Source discovery for a resolved property. Only the requested page
//! performs edit validation. No trial builder is published or retained.
use super::*;
use crate::state::DocumentState;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct FunctionConnections {
    #[serde(flatten)]
    pub slot: PropertySlot,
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
            Some(FunctionDef::Table(t)) => GridLayout::new(&t.axes)
                .active()
                .map(|a| (a.id.as_str(), Unit::Control))
                .collect(),
            Some(FunctionDef::ScalarGrid(grid)) => GridLayout::new(&grid.table.axes)
                .active()
                .map(|a| (a.id.as_str(), Unit::Control))
                .collect(),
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

    /// Choose an input axis for each local call, following argument chains.
    /// Prefer the selected axis whenever it reaches a call, otherwise return
    /// the first available axis for navigating back from a driven property.
    pub fn call_input_axes(&self, owner: &str, preferred: &str) -> HashMap<&str, &str> {
        let mut axes = HashMap::new();
        if let Some(FunctionDef::Composite(body)) = self.definition(owner) {
            let coordinates: HashSet<_> = body
                .inputs
                .iter()
                .filter(|p| p.domain.is_axis())
                .map(|p| p.id.as_str())
                .collect();
            let mut sources = HashMap::new();
            for &index in &self.schedules[owner].order {
                let call = &body.calls[index];
                let mut select = |output: &str| {
                    let mut selected = None;
                    for (formal, arg) in &call.arguments {
                        if !Schedule::reads(&self.schedules, call, formal, output) {
                            continue;
                        }
                        let axis = match arg {
                            Argument::Input(id) if coordinates.contains(id.as_str()) => id.as_str(),
                            Argument::Output { call_id, output_id } => {
                                let Some(&axis) =
                                    sources.get(&(call_id.as_str(), output_id.as_str()))
                                else {
                                    continue;
                                };
                                axis
                            }
                            _ => continue,
                        };
                        selected.get_or_insert(axis);
                        if axis == preferred {
                            selected = Some(axis);
                            break;
                        }
                    }
                    if let Some(axis) = selected {
                        if axis == preferred {
                            axes.insert(call.id.as_str(), axis);
                        } else {
                            axes.entry(call.id.as_str()).or_insert(axis);
                        }
                    }
                    selected
                };
                if let Some(FunctionDef::Composite(child)) = self.definition(&call.function_id) {
                    let resolved: Vec<_> = child
                        .outputs
                        .iter()
                        .filter_map(|output| {
                            select(&output.id)
                                .map(|axis| ((call.id.as_str(), output.id.as_str()), axis))
                        })
                        .collect();
                    sources.extend(resolved);
                } else if let Some(axis) = select("") {
                    for (output, _) in self.scalar_outputs(&call.function_id) {
                        sources.insert((call.id.as_str(), output), axis);
                    }
                }
            }
        }
        axes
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

/// Resolved on one snapshot. Replacing the source keeps the destination's
/// identity, application order, blend and sampled output intact.
#[derive(Debug, Clone)]
pub struct FunctionBinding {
    pub current: FunctionValue,
    pub unit: Unit,
    pub before_mapping: Option<FunctionValue>,
    destination: Destination,
}

#[derive(Debug, Clone)]
enum Destination {
    Argument {
        owner: String,
        call: String,
        port: String,
    },
    Bone {
        channel: crate::skeleton::BoneChannel,
        id: String,
        call: String,
        output: String,
        bone: String,
    },
    Weight {
        id: String,
        call: String,
        output: String,
        parameter: String,
        blend: crate::document::ExpressionBlend,
    },
}

impl FunctionBinding {
    fn owner(&self) -> &str {
        match &self.destination {
            Destination::Argument { owner, .. } => owner,
            Destination::Bone { .. } | Destination::Weight { .. } => CHARACTER_INSTANCE,
        }
    }

    pub fn connect(&self, value: FunctionValue) -> FunctionEdit {
        match &self.destination {
            Destination::Argument { owner, call, port } => FunctionEdit::SetArgument {
                owner: owner.clone(),
                call: call.clone(),
                argument: FunctionArgument {
                    port: port.clone(),
                    value,
                },
            },
            Destination::Bone {
                id,
                call,
                output,
                bone,
                channel,
            } => FunctionEdit::ApplyBone {
                channel: *channel,
                id: id.clone(),
                call: call.clone(),
                output: output.clone(),
                bone: bone.clone(),
                weight: value,
            },
            Destination::Weight {
                id,
                call,
                output,
                parameter,
                blend,
            } => FunctionEdit::ApplyControl {
                id: id.clone(),
                call: call.clone(),
                output: output.clone(),
                parameter: parameter.clone(),
                blend: *blend,
                weight: value,
            },
        }
    }

    /// Insert a local Remap without changing the previous producer. This
    /// also handles same-unit adapters such as retiming one motion instance.
    pub fn remap(
        &self,
        source: FunctionValue,
        input: Unit,
        from: [f32; 2],
        to: [f32; 2],
    ) -> Vec<FunctionEdit> {
        let (op, output) = mapping(self.owner(), self.unit, source, input, from, to);
        vec![op, self.connect(output)]
    }
}

fn mapping(
    owner: &str,
    unit: Unit,
    source: FunctionValue,
    input: Unit,
    from: [f32; 2],
    to: [f32; 2],
) -> (FunctionEdit, FunctionValue) {
    let literal = |port: &str, unit, value| FunctionArgument {
        port: port.into(),
        value: FunctionValue::Constant { unit, value },
    };
    let id = uuid::Uuid::new_v4().to_string();
    (
        FunctionEdit::AddScalarOp {
            owner: owner.into(),
            id: id.clone(),
            function: uuid::Uuid::new_v4().to_string(),
            operation: ScalarOp::Remap { input, unit },
            arguments: vec![
                FunctionArgument {
                    port: "x".into(),
                    value: source,
                },
                literal("from", input, from[0]),
                literal("to", input, from[1]),
                literal("start", unit, to[0]),
                literal("end", unit, to[1]),
            ],
        },
        FunctionValue::Output {
            call: id,
            output: ScalarOp::OUTPUT.into(),
        },
    )
}

impl PropertySlot {
    pub fn remap(
        &self,
        source: FunctionValue,
        input: Unit,
        from: [f32; 2],
        to: [f32; 2],
    ) -> Result<Vec<FunctionEdit>, Status> {
        let (op, output) = mapping(self.owner(), self.unit, source, input, from, to);
        let mut edits = vec![op];
        edits.extend(self.edits(Some(output))?);
        Ok(edits)
    }
}

impl FunctionProgram {
    fn binding(
        &self,
        scope: &Composite,
        destination: Destination,
        unit: Unit,
        current: &Argument,
    ) -> FunctionBinding {
        let before_mapping = match current {
            Argument::Output { call_id, .. } => scope
                .calls
                .iter()
                .find(|c| c.id == *call_id)
                .filter(|c| {
                    matches!(self.definition(&c.function_id),
                    Some(FunctionDef::ScalarOp(ScalarOp::Remap { input, .. })) if *input == unit)
                })
                .map(|c| FunctionValue::from(&c.arguments["x"])),
            _ => None,
        };
        FunctionBinding {
            unit,
            current: current.into(),
            before_mapping,
            destination,
        }
    }

    pub fn argument_binding(
        &self,
        owner: &str,
        call: &str,
        port: &str,
    ) -> Result<FunctionBinding, Status> {
        let Some(FunctionDef::Composite(scope)) = self.definition(owner) else {
            return Err(Status::error("MISSING_COMPOSITE", owner));
        };
        let dest = scope
            .calls
            .iter()
            .find(|c| c.id == call)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", call))?;
        let unit = self
            .scalar_inputs(&dest.function_id)
            .into_iter()
            .find(|(p, _)| *p == port)
            .map(|(_, u)| u)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_INPUT", port))?;
        Ok(self.binding(
            scope,
            Destination::Argument {
                owner: owner.into(),
                call: call.into(),
                port: port.into(),
            },
            unit,
            &dest.arguments[port],
        ))
    }

    pub fn weight_binding(&self, id: &str) -> Result<FunctionBinding, Status> {
        let Some(FunctionDef::Composite(scope)) = self.definition(CHARACTER_INSTANCE) else {
            return Err(Status::error("MISSING_COMPOSITE", CHARACTER_INSTANCE));
        };
        let app = self
            .instances()
            .get(CHARACTER_INSTANCE)
            .and_then(|i| i.applications.iter().find(|a| a.id == id))
            .ok_or_else(|| Status::error("MISSING_CONTROL_APPLICATION", id))?;
        let export = scope
            .outputs
            .iter()
            .find(|e| e.id == app.output_id)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", &app.output_id))?;
        if let Some((bone, channel)) = app.bone_channel() {
            return Ok(self.binding(
                scope,
                Destination::Bone {
                    id: id.into(),
                    call: export.call_id.clone(),
                    output: export.output_id.clone(),
                    bone: bone.into(),
                    channel,
                },
                Unit::Weight,
                app.bone_weight.as_ref().unwrap_or(&Argument::Constant {
                    unit: Unit::Weight,
                    value: 1.,
                }),
            ));
        }
        let Target::Control { input_id, .. } = &app.target else {
            return Err(Status::error("INVALID_CONTROL_APPLICATION", id));
        };
        // Calls that inherit a motion's targets omit the mix. Match the
        // control pass until the author explicitly changes the weight.
        let implicit = ControlMix {
            blend: crate::document::ExpressionBlend::Overwrite,
            weight: Argument::Constant {
                unit: Unit::Weight,
                value: 1.,
            },
        };
        let mix = app.control.as_ref().unwrap_or(&implicit);
        Ok(self.binding(
            scope,
            Destination::Weight {
                id: id.into(),
                call: export.call_id.clone(),
                output: export.output_id.clone(),
                parameter: input_id.clone(),
                blend: mix.blend,
            },
            Unit::Weight,
            &mix.weight,
        ))
    }
}

impl DocumentState {
    pub fn plan_function_source(
        &self,
        address: &PropertyAddress,
        source: Option<FunctionValue>,
    ) -> Result<Vec<FunctionEdit>, Status> {
        let edits = self.property_slot(address)?.edits(source)?;
        let mut trial = self.builder();
        trial.edit_function_batch(edits.clone())?;
        trial.preview()?;
        Ok(edits)
    }

    pub fn function_connections(
        &self,
        address: &PropertyAddress,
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
        let slot = self.resolve_property(&program, address)?;
        let owner = slot.owner();
        let Some(FunctionDef::Composite(scope)) = program.definition(owner) else {
            return Err(Status::error("MISSING_COMPOSITE", owner));
        };
        let unit = slot.unit;
        let mut sources = program.scalar_sources(owner, scope).skip(offset);
        let mut records = Vec::new();
        for mut source in sources.by_ref().take(limit) {
            let mismatch = unit != source.unit;
            let plan = if mismatch {
                source.error = Some(Status::error(
                    "INCOMPATIBLE_FUNCTION_INPUT",
                    format!("{address:?} ({:?} → {unit:?})", source.unit),
                ));
                source.suggested_mapping = Some(ScalarOp::Remap {
                    input: source.unit,
                    unit,
                });
                slot.remap(source.value.clone(), source.unit, [0., 1.], [0., 1.])
            } else {
                slot.edits(Some(source.value.clone()))
            };
            let mut trial = self.builder();
            if let Err(error) = plan
                .and_then(|edits| trial.edit_function_batch(edits))
                .and_then(|_| trial.preview())
            {
                source.suggested_mapping = None;
                source.error = Some(error);
            }
            if source.requires_session {
                source.suggested_mapping = None;
            }
            records.push(source);
        }
        let next_offset = sources.next().map(|_| offset + records.len());
        drop(sources);
        Ok(FunctionConnections {
            slot,
            records,
            next_offset,
        })
    }
}
