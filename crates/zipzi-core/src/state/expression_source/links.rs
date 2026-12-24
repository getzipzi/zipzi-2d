//! Library calls belong to the expression root. Application IDs continue
//! to own the publication order, extension data and disconnected value.
use super::*;
use crate::function::{
    Argument, Curve, CurveSignature, Domain, Driver, ExpressionCall, ExpressionInput, Input,
};
use std::collections::BTreeSet;

const ELAPSED: &str = "elapsed";
const PARAM: &str = "before/";
fn invalid(id: &str) -> Status {
    Status::error("INVALID_EXPRESSION_CALL", id)
}

impl ExpressionSource {
    pub(super) fn append_links(
        &self,
        graph: &mut FunctionGraph,
        body: &mut Composite,
        instance: &mut Instance,
    ) -> Result<(), Status> {
        if self.links.is_empty() {
            return Ok(());
        }
        let root = &self.binding.instance_id;
        let mut outputs: HashMap<_, _> =
            body.outputs.iter_mut().map(|e| (e.id.clone(), e)).collect();
        let mut params = BTreeSet::new();
        let mut clock = false;
        for link in self.links.values() {
            if link.id.is_empty() || link.outputs.is_empty() {
                return Err(invalid(&link.id));
            }
            let mut call = Call {
                id: link.id.clone(),
                function_id: link.function.clone(),
                ..Default::default()
            };
            for (port, source) in &link.arguments {
                let arg = match source {
                    ExpressionInput::Parameter { parameter } => {
                        let id = format!("{PARAM}{parameter}");
                        params.insert(id.clone());
                        Argument::Input(id)
                    }
                    ExpressionInput::Elapsed => {
                        clock = true;
                        Argument::Input(ELAPSED.into())
                    }
                    ExpressionInput::Constant { unit, value } => Argument::Constant {
                        unit: *unit,
                        value: *value,
                    },
                    ExpressionInput::Curve {
                        unit,
                        fps,
                        initial,
                        segments,
                    } => {
                        let duration = segments.last().ok_or_else(|| invalid(port))?.end.time;
                        let id = format!("curve/{}/{}/{}", link.id.len(), link.id, port);
                        let leaf = format!("{root}/{id}");
                        let curve = Curve {
                            before_first: zipzi_contract::function::BeforeFirst::Evaluate,
                            signature: Some(CurveSignature {
                                domain: Domain::Seconds {
                                    duration,
                                    fps: *fps,
                                    restricted_beziers: false,
                                },
                                output: *unit,
                            }),
                            input_id: "time".into(),
                            output_id: Constant::OUTPUT.into(),
                            initial: crate::document::MotionKey {
                                id: leaf.clone(),
                                time: 0.,
                                value: *initial,
                            },
                            segments: Arc::new(segments.clone()),
                        };
                        if graph
                            .functions
                            .insert(leaf.clone(), FunctionDef::Curve(curve))
                            .is_some()
                        {
                            return Err(invalid(&leaf));
                        }
                        clock = true;
                        body.calls.push(Call {
                            id: id.clone(),
                            function_id: leaf,
                            arguments: BTreeMap::from([(
                                "time".into(),
                                Argument::Input(ELAPSED.into()),
                            )]),
                            ..Default::default()
                        });
                        Argument::Output {
                            call_id: id,
                            output_id: Constant::OUTPUT.into(),
                        }
                    }
                };
                call.arguments.insert(port.clone(), arg);
            }
            for (entry, port) in &link.outputs {
                let export = outputs.remove(entry).ok_or_else(|| invalid(entry))?;
                export.call_id.clone_from(&link.id);
                export.output_id.clone_from(port);
            }
            body.calls.push(call);
        }
        if clock {
            body.inputs.push(Input {
                id: ELAPSED.into(),
                name: ELAPSED.into(),
                domain: Domain::Value {
                    unit: Unit::Seconds,
                },
            });
            instance
                .drivers
                .insert(ELAPSED.into(), Driver::Clock { looping: false });
        }
        for id in params {
            body.inputs.push(Input {
                id: id.clone(),
                name: id.clone(),
                domain: Domain::Value {
                    unit: Unit::Control,
                },
            });
            instance.drivers.insert(id, Driver::KeyedValue);
        }
        Ok(())
    }

    // Reconstruct the local links from export references. The complete
    // regenerated stage graph is compared with the archive after restore.
    pub(super) fn read_links(
        &self,
        graph: &FunctionGraph,
    ) -> Result<BTreeMap<String, ExpressionCall>, Status> {
        let id = &self.binding.instance_id;
        let Some(FunctionDef::Composite(body)) = graph.functions.get(id) else {
            return Err(invalid(id));
        };
        let mut result = BTreeMap::new();
        let local: HashMap<_, _> = body.calls.iter().map(|c| (c.id.as_str(), c)).collect();
        let mut by_call: BTreeMap<&str, BTreeMap<String, String>> = BTreeMap::new();
        for e in &body.outputs {
            if e.call_id != e.id {
                by_call
                    .entry(&e.call_id)
                    .or_default()
                    .insert(e.id.clone(), e.output_id.clone());
            }
        }
        for (key, outputs) in by_call {
            let call = local.get(key).ok_or_else(|| invalid(key))?;
            let mut arguments = BTreeMap::new();
            for (port, arg) in &call.arguments {
                let source = match arg {
                    Argument::Constant { unit, value } => ExpressionInput::Constant {
                        unit: *unit,
                        value: *value,
                    },
                    Argument::Input(name) if name == ELAPSED => ExpressionInput::Elapsed,
                    Argument::Input(name) => ExpressionInput::Parameter {
                        parameter: name
                            .strip_prefix(PARAM)
                            .ok_or_else(|| invalid(name))?
                            .into(),
                    },
                    Argument::Output { call_id, .. } => {
                        let curve = local
                            .get(call_id.as_str())
                            .ok_or_else(|| invalid(call_id))?;
                        let Some(FunctionDef::Curve(c)) = graph.functions.get(&curve.function_id)
                        else {
                            return Err(invalid(call_id));
                        };
                        let Some(CurveSignature {
                            domain: Domain::Seconds { fps, .. },
                            output,
                        }) = c.signature
                        else {
                            return Err(invalid(call_id));
                        };
                        ExpressionInput::Curve {
                            unit: output,
                            fps,
                            initial: c.initial.value,
                            segments: c.segments.as_ref().clone(),
                        }
                    }
                };
                arguments.insert(port.clone(), source);
            }
            result.insert(
                key.into(),
                ExpressionCall {
                    id: key.into(),
                    function: call.function_id.clone(),
                    arguments,
                    outputs,
                },
            );
        }
        Ok(result)
    }
}

impl DocumentState {
    pub fn expression_calls(&self, expression: &str) -> impl Iterator<Item = &ExpressionCall> {
        self.expression_function(expression)
            .into_iter()
            .flat_map(|s| s.links.values())
    }

    pub(in crate::state) fn check_expression_calls(
        &self,
        base: &Self,
        loading: bool,
    ) -> Result<(), Status> {
        if !self
            .expression_order()
            .iter()
            .any(|id| self.expression_calls(id).next().is_some())
        {
            return Ok(());
        }
        let program = self.function_snapshot()?;
        for id in self.expression_order() {
            let source = self.expression_function(id).unwrap();
            if source.links.is_empty() {
                continue;
            }
            let root = &source.binding.instance_id;
            let types: HashMap<_, _> = program.scalar_outputs(root).into_iter().collect();
            let entries: HashMap<_, _> = source
                .calls
                .iter()
                .map(|c| (c.application.id.as_str(), c))
                .collect();
            for link in source.links.values() {
                if !self.function_catalog().contains_key(&link.function) {
                    return Err(invalid(&link.function));
                }
                for arg in link.arguments.values() {
                    if let ExpressionInput::Parameter { parameter } = arg {
                        if self.parameter(parameter).is_none() {
                            return Err(Status::error("MISSING_PARAMETER", parameter));
                        }
                    }
                }
                for (key, port) in &link.outputs {
                    let item = entries.get(key.as_str()).ok_or_else(|| invalid(key))?;
                    let Target::Expression { blend, .. } = &item.application.target else {
                        return Err(invalid(key));
                    };
                    let unit = if *blend == Some(ExpressionBlend::Multiply) {
                        Unit::Ratio
                    } else {
                        Unit::Control
                    };
                    if types.get(key.as_str()) != Some(&unit) {
                        return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", key));
                    }
                    if program.requires_session(root, key) {
                        return Err(Status::error("FUNCTION_SESSION_REQUIRED", key));
                    }
                    if !loading
                        && (base.editor_state().get(id).locked
                            || base.editor_state().get(key).locked)
                    {
                        let old = base
                            .expression_calls(id)
                            .find(|a| a.outputs.contains_key(key));
                        if !old.is_some_and(|c| {
                            c.id == link.id
                                && c.function == link.function
                                && c.arguments == link.arguments
                                && c.outputs.get(key) == Some(port)
                        }) || !base.function_program().is_some_and(|prev| {
                            prev.same_output(&program, &link.function, port, None)
                        }) {
                            return Err(Status::error("OBJECT_LOCKED", key));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

impl DocumentBuilder {
    fn current_links(&self, id: &str) -> Option<&BTreeMap<String, ExpressionCall>> {
        self.expression_calls
            .get(id)
            .or_else(|| self.base.expression_function(id).map(|s| &s.links))
    }

    fn editable_links(&mut self, id: &str) -> &mut BTreeMap<String, ExpressionCall> {
        self.touched
            .entry(RecordDomain::Expression)
            .or_default()
            .insert(id.into());
        self.expression_calls.entry(id.into()).or_insert_with(|| {
            self.base
                .expression_function(id)
                .map(|s| s.links.clone())
                .unwrap_or_default()
        })
    }
    pub(in crate::state) fn bind_expression(
        &mut self,
        id: &str,
        link: ExpressionCall,
    ) -> Result<(), Status> {
        let asset = self
            .expression(id)
            .ok_or_else(|| Status::error("MISSING_EXPRESSION", id))?;
        for key in link.outputs.keys() {
            if !asset.entries.iter().any(|e| &e.id == key) {
                return Err(invalid(key));
            }
            if self.editor_state().get(key).locked || self.editor_state().get(id).locked {
                return Err(Status::error("OBJECT_LOCKED", key));
            }
        }
        if let Some(old) = self.current_links(id).and_then(|links| links.get(&link.id)) {
            for entry in old.outputs.keys() {
                if self.editor_state().get(entry).locked
                    && (old.arguments != link.arguments
                        || old.function != link.function
                        || old.outputs.get(entry) != link.outputs.get(entry))
                {
                    return Err(Status::error("OBJECT_LOCKED", entry));
                }
            }
        }
        let links = self.editable_links(id);
        if links
            .values()
            .any(|l| l.id != link.id && l.outputs.keys().any(|k| link.outputs.contains_key(k)))
        {
            return Err(Status::error("BINDING_CONFLICT", &link.id));
        }
        links.insert(link.id.clone(), link);
        Ok(())
    }
    pub(in crate::state) fn disconnect_expression(&mut self, entry: &str) -> Result<(), Status> {
        let (owner, _) = self.expression_entry(entry).ok_or_else(|| invalid(entry))?;
        let id = owner.id.clone();
        if self.editor_state().get(entry).locked || self.editor_state().get(&id).locked {
            return Err(Status::error("OBJECT_LOCKED", entry));
        }
        let links = self.editable_links(&id);
        let call = links
            .values_mut()
            .find(|c| c.outputs.contains_key(entry))
            .ok_or_else(|| invalid(entry))?;
        call.outputs.remove(entry);
        links.retain(|_, c| !c.outputs.is_empty());
        Ok(())
    }
}

impl DocumentBuilder {
    // Remap applications as a group when the expression or a selection
    // of its entries is copied. Library definitions remain shared.
    pub(in crate::state) fn copy_expression_links(
        &mut self,
        clipboard: Option<&DocumentState>,
        map: &BTreeMap<String, String>,
    ) -> Result<(), Status> {
        if map.is_empty() {
            return Ok(());
        }
        // Copy from the live candidate on duplicate and the captured snapshot
        // on paste. Collect before installing copies in the same expression.
        let order = clipboard.map_or_else(|| self.expression_order(), |doc| doc.expression_order());
        let links: Vec<_> = order
            .iter()
            .filter_map(|id| match clipboard {
                Some(doc) => doc.expression_function(id).map(|s| &s.links),
                None => self.current_links(id),
            })
            .flat_map(|links| links.values())
            .filter(|link| link.outputs.keys().any(|key| map.contains_key(key)))
            .cloned()
            .collect();
        for link in links {
            let mut groups: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
            for (old, output) in &link.outputs {
                let Some(new) = map.get(old) else { continue };
                let (asset, _) = self.expression_entry(new).ok_or_else(|| invalid(new))?;
                groups
                    .entry(asset.id.clone())
                    .or_default()
                    .insert(new.clone(), output.clone());
            }
            for (owner, outputs) in groups {
                let mut copy = link.clone();
                if self.editable_links(&owner).contains_key(&link.id) {
                    copy.id = uuid::Uuid::new_v4().to_string();
                }
                copy.outputs = outputs;
                for input in copy.arguments.values_mut() {
                    if let ExpressionInput::Curve { segments, .. } = input {
                        for segment in segments {
                            segment.end.id = uuid::Uuid::new_v4().to_string();
                        }
                    }
                }
                self.bind_expression(&owner, copy)?;
            }
        }
        Ok(())
    }
}
