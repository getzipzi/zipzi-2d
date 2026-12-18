use super::*;
use crate::FunctionView;
use zipzi_core::function::{Domain, FunctionDef, FunctionEdit, FunctionSample, Input};

/// Unregistered composites are sampled directly, with no playback clock.
/// The root arguments belong to the occurrence, not to the definition.
#[derive(Clone, Debug, PartialEq)]
pub struct DefinitionView {
    pub definition: String,
    pub inputs: Vec<Input>,
    pub axis: Option<String>,
    pub values: Arguments,
    pub path: Vec<String>,
    root: String,
    pub instance: Option<String>,
    pub(crate) parent_values: Arguments,
}

impl DefinitionView {
    pub(super) fn valid(&self, model: &zipzi_core::state::DocumentState) -> bool {
        model.function_program().is_some_and(|program| {
            program.definition_at(&self.root, &self.path).ok() == Some(self.definition.as_str())
                && matches!(program.definition(&self.definition), Some(FunctionDef::Composite(body)) if body.inputs == self.inputs)
        })
    }

    pub fn axis_view(&self) -> Option<(FunctionView, f32)> {
        let axis = self
            .inputs
            .iter()
            .find(|i| self.axis.as_ref() == Some(&i.id))?
            .clone();
        let mut fixed = self.values.clone();
        let at = fixed.remove(&axis.id)?;
        Some((
            FunctionView {
                instance: self.instance.clone(),
                path: self.path.clone(),
                definition: self.definition.clone(),
                axis,
                fixed,
            },
            at,
        ))
    }
}

impl Editor {
    pub fn definition_view(&self) -> Option<&DefinitionView> {
        let tabs = &self.active_session()?.document.tabs;
        if tabs.mode != TargetMode::Function {
            return None;
        }
        match &tabs.current()?.source {
            Source::Definition(view) => Some(view),
            _ => None,
        }
    }

    pub fn open_function_definition(&mut self, doc: DocumentId, definition: &str) -> Result<()> {
        self.open_definition_at(doc, definition, None, Arguments::default(), vec![], None)
    }

    /// Evaluate the edge at the current local coordinates. Following the edge
    /// a second time replaces only the occurrence and inputs of the shared tab.
    pub fn open_definition_call(&mut self, doc: DocumentId, call_id: &str) -> Result<()> {
        ensure!(self.active_id() == Some(doc), "Document changed");
        let (definition, local, root, instance, parent, mut path) = match self.edit_target() {
            EditTarget::Character => {
                let view = self
                    .document()
                    .unwrap()
                    .parameter_timeline()
                    .ok_or_else(|| anyhow!("Missing axis"))?;
                let mut values = view.context.fixed;
                values.insert(view.context.axis.id, view.cursor);
                (
                    CHARACTER_INSTANCE.to_owned(),
                    values.clone(),
                    CHARACTER_INSTANCE.to_owned(),
                    Some(CHARACTER_INSTANCE.into()),
                    values,
                    vec![],
                )
            }
            EditTarget::Motion => {
                let (root, parent) = self.function_root_inputs()?;
                let projection = self
                    .timeline_projection()
                    .ok_or_else(|| anyhow!("Missing timeline"))?;
                let context = &projection.context;
                let mut local = context.fixed.clone();
                local.insert(
                    context.axis.id.clone(),
                    self.animation()
                        .unwrap()
                        .edit_time
                        .min(projection.duration as f32),
                );
                (
                    context.definition.clone(),
                    local,
                    root,
                    context.instance.clone(),
                    parent,
                    context.path.clone(),
                )
            }
            EditTarget::Definition => {
                let view = self.definition_view().unwrap();
                (
                    view.definition.clone(),
                    view.values.clone(),
                    view.root.clone(),
                    view.instance.clone(),
                    view.parent_values.clone(),
                    view.path.clone(),
                )
            }
            _ => anyhow::bail!("Choose a function caller"),
        };
        let args = {
            let model = self.document().unwrap().model();
            let program = model
                .function_program()
                .ok_or_else(|| anyhow!("Missing program"))?;
            program.arguments_at(&definition, &local, &[call_id.to_owned()])?
        };
        path.push(call_id.to_owned());
        self.follow_source(|this| {
            this.open_definition_at(doc, &root, instance, parent, path, Some(args))
        })
    }

    fn open_definition_at(
        &mut self,
        doc: DocumentId,
        root: &str,
        instance: Option<String>,
        parent: Arguments,
        path: Vec<String>,
        arguments: Option<Arguments>,
    ) -> Result<()> {
        let tab = {
            let model = self
                .document()
                .ok_or_else(|| anyhow!("Document unavailable"))?
                .model();
            let program = model
                .function_program()
                .ok_or_else(|| anyhow!("Missing program"))?;
            let definition = program.definition_at(root, &path)?;
            let template = model
                .function_catalog()
                .get(definition)
                .ok_or_else(|| anyhow!("Unknown function"))?;
            let Some(FunctionDef::Composite(body)) = program.definition(definition) else {
                anyhow::bail!("Expected a composite")
            };
            let values = arguments.unwrap_or_else(|| {
                body.inputs
                    .iter()
                    .map(|i| (i.id.clone(), initial_value(i.domain)))
                    .collect()
            });
            program.sample(definition, &values)?;
            let view = DefinitionView {
                definition: definition.into(),
                root: root.into(),
                instance,
                parent_values: parent,
                path,
                values,
                inputs: body.inputs.clone(),
                axis: body
                    .inputs
                    .iter()
                    .find(|i| i.domain.is_axis())
                    .map(|i| i.id.clone()),
            };
            Tab {
                definition: definition.into(),
                name: template.name.clone(),
                show_parent: false,
                source: Source::Definition(view),
            }
        };
        self.show_definition(doc, tab)
    }

    pub(super) fn show_definition(&mut self, doc: DocumentId, tab: Tab) -> Result<()> {
        self.change_function_target(doc, EditingContext::Animation)?;
        self.remember_cursor();
        self.apply_animation_preview_mode(AnimationPreviewMode::Editing)?;
        self.clear_active_motion();
        self.active_session_mut()
            .unwrap()
            .document
            .tabs
            .activate(tab);
        Ok(())
    }

    pub fn set_function_input(
        &mut self,
        doc: DocumentId,
        input: &str,
        value: f32,
        select_axis: bool,
    ) -> Result<()> {
        ensure!(
            self.active_id() == Some(doc) && self.edit_target() == EditTarget::Definition,
            "Function changed"
        );
        let view = self.definition_view().unwrap();
        ensure!(
            view.inputs.iter().any(|i| i.id == input
                && (!select_axis || i.domain.is_axis())
                && i.domain.contains(value)),
            "Input outside function domain"
        );
        let session = self.active_session_mut().unwrap();
        if session.document.scalar_curve_owner().is_some() {
            session.document.cancel_edit();
            session.invalidate_scene();
        }
        session.animation.playback.rebuild();

        let tabs = &mut session.document.tabs;
        if let Source::Definition(view) = &mut tabs.current_mut().unwrap().source {
            view.values.insert(input.into(), value);
            if select_axis {
                view.axis = Some(input.into());
            }
        }
        Ok(())
    }

    pub fn definition_samples(&self, in_context: bool) -> Result<Vec<(String, FunctionSample)>> {
        let view = self
            .definition_view()
            .ok_or_else(|| anyhow!("Choose a definition"))?;
        let model = self.document().unwrap().model();
        ensure!(view.valid(&model), "Function path changed");
        let program = model.function_program().unwrap();
        let samples = if in_context && !view.path.is_empty() {
            let Some(FunctionDef::Composite(root)) = program.definition(&view.root) else {
                anyhow::bail!("Missing caller")
            };
            let mut outputs=Vec::new();
            for export in &root.outputs{
                if program.output_path(&view.root,&export.id)?.starts_with(&view.path){
                    outputs.push(export.id.as_str());
                }
            }
            program.sample_in_context(
                &view.root,
                &view.parent_values,
                &outputs,
                &view.path,
                &view.values,
            )?
        } else {
            program.sample(&view.definition, &view.values)?
        };
        Ok(samples.into_iter().collect())
    }

    pub fn definition_key(&self, call: &str, value: f32) -> Result<FunctionEdit> {
        let view = self
            .definition_view()
            .ok_or_else(|| anyhow!("Choose a definition"))?;
        let model = self.document().unwrap().model();
        ensure!(view.valid(&model), "Function path changed");
        let program = model.function_program().unwrap();
        let Some(FunctionDef::Composite(body)) = program.definition(&view.definition) else {
            anyhow::bail!("Missing definition")
        };
        let edge = body
            .calls
            .iter()
            .find(|c| c.id == call)
            .ok_or_else(|| anyhow!("Missing source"))?;
        use zipzi_core::function::Timeline;
        let def = program
            .definition(&edge.function_id)
            .ok_or_else(|| anyhow!("Missing source"))?;
        let input = match def {
            FunctionDef::Curve(curve) => curve.input_id.as_str(),
            FunctionDef::Timeline(Timeline::Scalar { .. }) => Timeline::INPUT,
            _ => anyhow::bail!("Open the source function"),
        };
        let axis = edge
            .arguments
            .get(input)
            .and_then(|a| a.input())
            .ok_or_else(|| anyhow!("Open the connected source"))?;
        ensure!(Some(axis) == view.axis.as_deref(), "Select the source axis");
        let coordinate = view.values[axis];
        // Detached motion channels have no standalone signature. Editing an
        // existing key still addresses the original source key identity.
        let replace = |key: Option<&str>| -> Result<FunctionEdit> {
            Ok(FunctionEdit::MoveKey {
                definition: edge.function_id.clone(),
                key: key
                    .ok_or_else(|| anyhow!("Select an existing source key"))?
                    .into(),
                coordinate,
                value,
            })
        };
        let unit = match def {
            FunctionDef::Curve(curve) => match curve.signature {
                Some(signature) => signature.output,
                None => {
                    return replace(
                        std::iter::once(&curve.initial)
                            .chain(curve.segments.iter().map(|s| &s.end))
                            .find(|key| key.time == coordinate)
                            .map(|key| key.id.as_str()),
                    );
                }
            },
            FunctionDef::Timeline(Timeline::Scalar {
                initial_key_id,
                curve,
            }) => {
                return replace(
                    std::iter::once((initial_key_id, curve.initial))
                        .chain(curve.segments.iter().map(|s| (&s.key_id, s.end)))
                        .find(|(_, key)| key.time == coordinate)
                        .map(|(id, _)| id.as_str()),
                );
            }
            _ => unreachable!(),
        };
        Ok(FunctionEdit::ScalarKey {
            owner: view.definition.clone(),
            call: call.into(),
            axis: axis.into(),
            unit,
            coordinate: view.values[axis],
            value,
        })
    }
}

impl FunctionTabs {
    /// A declaration edit can change the signature while the tab is in use.
    /// Preserve coordinates by port ID, including across Undo and Redo.
    pub(crate) fn refresh_definition_inputs(&mut self, model: &zipzi_core::state::DocumentState) {
        let Some(program) = model.function_program() else {
            return;
        };
        for tab in &mut self.entries {
            let Source::Definition(view) = &mut tab.source else {
                continue;
            };
            let Some(FunctionDef::Composite(body)) = program.definition(&view.definition) else {
                continue;
            };
            if body.inputs == view.inputs {
                continue;
            }
            if program.definition_at(&view.root, &view.path).ok() != Some(view.definition.as_str())
            {
                continue;
            }
            let occurrence = if view.path.is_empty() {
                None
            } else {
                program
                    .arguments_at(&view.root, &view.parent_values, &view.path)
                    .ok()
            };
            view.values = body
                .inputs
                .iter()
                .map(|p| {
                    let value = view
                        .values
                        .get(&p.id)
                        .copied()
                        .filter(|&v| {
                            p.domain.contains(v)
                                && view.inputs.iter().any(|old| {
                                    old.id == p.id && old.domain.unit() == p.domain.unit()
                                })
                        })
                        .or_else(|| {
                            occurrence
                                .as_ref()?
                                .get(&p.id)
                                .copied()
                                .filter(|&v| p.domain.contains(v))
                        })
                        .unwrap_or_else(|| initial_value(p.domain));
                    (p.id.clone(), value)
                })
                .collect();
            if !view.axis.as_ref().is_some_and(|id| {
                body.inputs
                    .iter()
                    .any(|p| p.id == *id && p.domain.is_axis())
            }) {
                view.axis = body
                    .inputs
                    .iter()
                    .find(|i| i.domain.is_axis())
                    .map(|p| p.id.clone());
            }
            view.inputs.clone_from(&body.inputs);
            self.generation = self.generation.wrapping_add(1);
        }
    }
}

fn initial_value(domain: Domain) -> f32 {
    match domain {
        Domain::Control(d) | Domain::Degrees(d) => d.default_value,
        Domain::Seconds { .. } | Domain::Weight | Domain::Value { .. } => 0.,
    }
}
