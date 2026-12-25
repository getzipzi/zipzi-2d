//! Dynamic contributions use activation-local seconds. The queue applies fades
//! after sampling. Legacy value edits change the initial key and keep the tail.
use super::*;
use crate::function::{Curve, CurveSignature, Domain, Driver, FunctionProgram, Input};

const TIME: &str = "time";

impl Contribution {
    pub(crate) fn curve(&self) -> Option<&Curve> {
        match &self.value {
            ContributionValue::Animated(c) => Some(c),
            _ => None,
        }
    }

    fn animate(&mut self, mut curve: Curve) -> Result<(), Status> {
        let ContributionValue::Fixed(c) = &self.value else {
            unreachable!()
        };
        let Some(CurveSignature {
            domain: Domain::Seconds { .. },
            output,
        }) = curve.signature
        else {
            return Err(Status::error(
                "INVALID_FUNCTION_COORDINATE",
                &self.call.function_id,
            ));
        };
        if curve.input_id != TIME
            || curve.output_id != Constant::OUTPUT
            || curve.initial.time != 0.
            || curve.segments.is_empty()
            || output != c.unit
        {
            return Err(Status::error(
                "INVALID_CONTRIBUTION_CURVE",
                &self.call.function_id,
            ));
        }
        curve.initial.value = c.value;
        self.value = ContributionValue::Animated(Arc::new(curve));
        self.call.arguments.insert(TIME.into(), TIME.into());
        Ok(())
    }
}

impl ExpressionSource {
    pub(super) fn bind_clock(&self, body: &mut Composite, instance: &mut Instance) {
        let longest = self
            .calls
            .iter()
            .filter_map(|c| c.curve()?.signature)
            .filter_map(|s| match s.domain {
                Domain::Seconds { duration, .. } => Some((duration, s.domain)),
                _ => None,
            })
            .max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, domain)) = longest {
            body.inputs.push(Input {
                id: TIME.into(),
                name: TIME.into(),
                domain,
            });
            instance
                .drivers
                .insert(TIME.into(), Driver::Clock { looping: false });
        }
    }
}

impl DocumentState {
    pub fn expression_curve(&self, expression: &str, entry: &str) -> Option<&Curve> {
        self.expression_function(expression)?
            .calls
            .iter()
            .find(|c| c.call.id == entry)?
            .curve()
    }

    pub fn check_expression_export(&self, id: &str) -> Result<(), Status> {
        self.expression_export_conflicts(id)
            .into_iter()
            .next()
            .map_or(Ok(()), |m| {
                Err(Status::error("FUNCTION_EXPORT_UNSUPPORTED", m))
            })
    }

    pub(in crate::state) fn expression_export_conflicts(&self, id: &str) -> Vec<String> {
        let mut issues = Vec::new();
        for link in self.expression_calls(id) {
            issues.push(format!(
                "expression/{id}/{} → {}: exp3 cannot represent a shared call",
                link.id, link.function
            ));
        }
        if let Some(source) = self.expression_function(id) {
            for item in source.calls.iter().filter(|c| c.curve().is_some()) {
                issues.push(format!(
                    "{} → {:?}: exp3 cannot represent an animated contribution",
                    item.call.function_id, item.application.target
                ));
            }
        }
        issues
    }

    pub(in crate::state) fn restore_contribution_curves(
        self,
        graph: &FunctionGraph,
    ) -> Result<Self, Status> {
        let mut b = self.builder();
        for id in self.expression_order() {
            let links = self.expression_function(id).unwrap().read_links(graph)?;
            if !links.is_empty() {
                b.expression_calls.insert(id.clone(), links);
                b.touched
                    .entry(RecordDomain::Expression)
                    .or_default()
                    .insert(id.clone());
            }
            for c in &self.expression_function(id).unwrap().calls {
                if let Some(FunctionDef::Curve(curve)) = graph.functions.get(&c.call.function_id) {
                    b.contribution_edits
                        .insert(c.call.id.clone(), Some(curve.clone()));
                    b.touched
                        .entry(RecordDomain::Expression)
                        .or_default()
                        .insert(id.clone());
                }
            }
        }
        if b.contribution_edits.is_empty() && b.expression_calls.is_empty() {
            Ok(self)
        } else {
            // Links are part of the saved document, including on locked entries.
            Ok(b.freeze_inner(FreezeMode::Load)?.state)
        }
    }
}

impl DocumentBuilder {
    // Resolve by stable entry ID so moves between expressions and edits made
    // in one draft keep their curves even when the registration changes.
    pub(in crate::state) fn prepare_contribution_curves(&mut self) -> Result<(), Status> {
        let Some(ids) = self.touched.get(&RecordDomain::Expression) else {
            return Ok(());
        };
        let mut curves = std::mem::take(&mut self.contribution_edits);
        let mut links = std::mem::take(&mut self.expression_calls);
        for id in ids {
            if let Some(source) = self.base.expression_function(id) {
                if !source.links.is_empty() {
                    let next = links
                        .entry(id.clone())
                        .or_insert_with(|| source.links.clone());
                    if let Some(asset) = self.expression(id) {
                        for old in &source.calls {
                            let entry = old.entry();
                            if next.values().any(|l| l.outputs.contains_key(&entry.id))
                                && source
                                    .links
                                    .values()
                                    .any(|l| l.outputs.contains_key(&entry.id))
                            {
                                let proposed = asset.entries.iter().find(|e| e.id == entry.id);
                                if proposed.is_none_or(|e| e.value != entry.value)
                                    || curves.contains_key(&entry.id)
                                {
                                    return Err(Status::error(
                                        "EXPRESSION_SOURCE_CONNECTED",
                                        &entry.id,
                                    ));
                                }
                            }
                        }
                    }
                }
                for item in &source.calls {
                    if let Some(curve) = item.curve() {
                        curves
                            .entry(item.call.id.clone())
                            .or_insert_with(|| Some(curve.clone()));
                    }
                }
            }
        }
        if curves.is_empty() && links.is_empty() {
            return Ok(());
        }
        for id in ids {
            let Some(asset) = self.expression(id) else {
                continue;
            };
            if !links.contains_key(id) && !asset.entries.iter().any(|e| curves.contains_key(&e.id))
            {
                continue;
            }
            let mut source = asset
                .clone()
                .into_source(self.base.content.expressions.source_at(id));
            if let Some(next) = links.remove(id) {
                source.links = next;
            }
            for item in &mut source.calls {
                if let Some(Some(curve)) = curves.remove(&item.call.id) {
                    Arc::make_mut(item).animate(curve)?;
                }
            }
            let mut graph = FunctionGraph::default();
            source.append_graph(&mut graph)?;
            // Shared definitions are checked against the full candidate after
            // the ordinary library edits in this batch have also been applied.
            if source.links.is_empty() {
                FunctionProgram::compile(Arc::new(graph))?;
            }
            self.content.expressions.insert(
                id.clone(),
                FunctionRecord::Published {
                    source: Arc::new(source),
                    view: Default::default(),
                },
            );
        }
        Ok(())
    }
}

impl DocumentBuilder {
    pub(in crate::state) fn drive_contribution(
        &mut self,
        entry: &str,
        fps: f32,
        segments: Vec<crate::document::MotionSegment>,
    ) -> Result<(), Status> {
        let (asset, row) = self
            .expression_entry(entry)
            .ok_or_else(|| Status::error("MISSING_EXPRESSION_ENTRY", entry))?;
        for id in [&asset.id, &row.id] {
            if self.editor_state().get(id).locked {
                return Err(Status::error("OBJECT_LOCKED", id));
            }
        }
        let owner = asset.id.clone();
        let curve = segments
            .last()
            .map(|last| last.end.time)
            .map(|duration| Curve {
                before_first: zipzi_contract::function::BeforeFirst::Evaluate,
                signature: Some(CurveSignature {
                    domain: Domain::Seconds {
                        duration,
                        fps,
                        restricted_beziers: false,
                    },
                    output: if row.blend == Some(ExpressionBlend::Multiply) {
                        Unit::Ratio
                    } else {
                        Unit::Control
                    },
                }),
                input_id: TIME.into(),
                output_id: Constant::OUTPUT.into(),
                initial: crate::document::MotionKey {
                    id: row.id.clone(),
                    time: 0.,
                    value: row.value,
                },
                segments: Arc::new(segments),
            });
        self.touched
            .entry(RecordDomain::Expression)
            .or_default()
            .insert(owner);
        self.contribution_edits.insert(entry.to_owned(), curve);
        Ok(())
    }
}
