//! Reconcile document changes without rebuilding unchanged row entities.
//! Each row owns the controls and subscriptions for one parameter in one document.
use super::view::MotionRowState;
use super::*;
use crate::ui::keyframe_mark::KeyframeMark;
use zipzi_core::function::PropertyKey as StateProperty;

impl ParametersPanel {
    pub(crate) fn sync_with_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        if self.drag.active() && !self.parameter_drag_valid(window, cx) {
            self.cancel_parameter_drag(window, cx);
        }
        let (document_id, parameters, revision, link_revision, selection) = {
            let owner = owner.read(cx);
            let animation = owner.editor.editing_context()
                == Some(zipzi_editor_core::EditingContext::Animation);
            if animation != self.animation {
                self.link_revision = None;
                self.visual_revision = None;
            }
            self.animation = animation;
            self.owner_disabled = owner.modal || owner.editor.is_busy();
            if owner.editor.is_busy() && self.document_id == owner.editor.active_id() {
                return;
            }
            let doc = owner.editor.document();
            let mut parameters = doc.map_or_else(Vec::new, |doc| doc.parameters());
            if animation
                && owner.editor.motion_head_editable()
                && let Some(projection) = owner.editor.timeline_projection()
            {
                for parameter in &mut parameters {
                    let id =
                        zipzi_editor_core::TimelineChannelId::Property(StateProperty::Parameter {
                            parameter: parameter.id.clone(),
                        });
                    if let Some(channel) = projection.channel(&id) {
                        // Ratios have no hard limit. Only the slider needs a finite span.
                        (parameter.minimum, parameter.maximum) =
                            channel.input_range().unwrap_or((-2., 2.));
                        parameter.default_value = channel.default_value;
                    }
                }
            }
            (
                owner.editor.active_id(),
                parameters,
                doc.map(|doc| doc.evaluation_layout_id()),
                doc.map(|doc| doc.model_generation()),
                doc.map(|_| owner.editor.workspace_selection().to_vec()),
            )
        };
        let structure_changed = self.document_id != document_id
            || self.rows.len() != parameters.len()
            || self.rows.iter().zip(&parameters).any(|(row, parameter)| {
                row.parameter.id != parameter.id || !row.accepts_range(parameter)
            });
        let layout_changed = structure_changed
            || self.visual_revision != revision
            || self
                .rows
                .iter()
                .zip(&parameters)
                .any(|(row, parameter)| row.parameter.group_id != parameter.group_id);
        if layout_changed {
            self.cancel_parameter_drag(window, cx);
            if self.document_id != document_id {
                self.collapsed_groups.clear();
            }
            let groups = owner
                .read(cx)
                .editor
                .document()
                .map_or_else(Vec::new, |doc| doc.parameter_groups());
            self.collapsed_groups.retain(|id| {
                id.as_ref()
                    .is_none_or(|id| groups.iter().any(|group| &group.id == id))
            });
            self.layout = ParameterLayout::new(&groups, &parameters, &t!("parameter.ungrouped"));
        }
        let mut links_changed = false;
        if layout_changed || self.link_revision != link_revision {
            let links = owner
                .read(cx)
                .editor
                .document()
                .filter(|_| !self.animation)
                .map_or_else(Vec::new, |doc| doc.parameter_links());
            links_changed = links != self.links;
            self.links = links;
            self.link_revision = link_revision;
        }
        let visuals_changed = structure_changed
            || self.visual_revision != revision
            || self.visual_selection != selection;
        let visuals = visuals_changed.then(|| {
            let editor = &owner.read(cx).editor;
            editor.document().map_or_else(Arc::default, |doc| {
                if self.animation {
                    let targets = editor
                        .workspace_selection()
                        .iter()
                        .map(|object| object.id.clone())
                        .collect::<Vec<_>>();
                    doc.parameter_visuals_for_targets(&targets)
                } else {
                    doc.parameter_visuals()
                }
            })
        });
        self.visual_revision = revision;
        self.visual_selection = selection;

        if structure_changed {
            if self.document_id != document_id {
                self.rows.clear();
                self.scroll = UniformListScrollHandle::new();
            }
            let mut previous = std::mem::take(&mut self.rows)
                .into_iter()
                .map(|row| (row.parameter.id.clone(), row))
                .collect::<HashMap<_, _>>();
            self.document_id = document_id;
            self.rows = parameters
                .into_iter()
                .map(|parameter| {
                    let visual = visuals
                        .as_ref()
                        .and_then(|values| values.get(&parameter.id));
                    if let Some(mut row) = previous
                        .remove(&parameter.id)
                        .filter(|row| row.accepts_range(&parameter))
                    {
                        row.update(parameter, visual, window, cx);
                        row
                    } else {
                        ParameterRowModel::new(parameter, visual)
                    }
                })
                .collect();
            self.active_rows = self
                .rows
                .iter()
                .enumerate()
                .filter_map(|(index, row)| row.controls.as_ref().map(|_| index))
                .collect();
        } else {
            for (row, parameter) in self.rows.iter_mut().zip(parameters) {
                let visual = visuals
                    .as_ref()
                    .and_then(|values| values.get(&parameter.id));
                row.update(parameter, visual, window, cx);
            }
        }
        if visuals_changed {
            self.refresh_binding_hints(&owner, cx);
        }
        if layout_changed || links_changed || (self.only_related && visuals_changed) {
            self.refresh_visible_rows(window, cx);
        } else if visuals_changed {
            self.refresh_linked_rows(cx);
        }
        if !self.animation {
            for &index in &self.active_rows {
                let controls = self.rows[index].controls.as_ref().unwrap();
                if controls.view.read(cx).motion.is_some() {
                    controls.view.update(cx, |v, cx| {
                        v.motion = None;
                        cx.notify();
                    });
                }
            }
        }
        self.sync_linked_values(cx);
        self.sync_navigation(cx);
    }

    // Keep the editable thumb on the incoming value. A separate label shows
    // the final value, so dragging a driven parameter never bakes in a mix.
    pub(in crate::panels) fn sync_linked_values(&mut self, cx: &mut Context<Self>) {
        let mut next = HashMap::new();
        if !self.animation
            && let Some(owner) = self.owner.upgrade()
            && let Some(doc) = owner.read(cx).editor.document()
        {
            let model = doc.skeletal_document();
            if let Some(program) = model.function_program().filter(|p| p.drives_controls()) {
                let mut args = self
                    .rows
                    .iter()
                    .map(|row| (row.parameter.id.clone(), row.parameter.value))
                    .collect();
                if let Ok(frame) = program.apply_controls(&mut args) {
                    for row in frame.contributions {
                        next.insert(row.parameter, row.after);
                    }
                }
            }
        }
        let isolated_inputs = self
            .owner
            .upgrade()
            .and_then(|h| {
                h.read(cx).editor.document().map(|d| {
                    d.shape_slice()
                        .keys()
                        .cloned()
                        .collect::<std::collections::HashSet<_>>()
                })
            })
            .unwrap_or_default();
        if next == self.linked_values && isolated_inputs == self.isolated_inputs {
            return;
        }
        let previous = std::mem::replace(&mut self.linked_values, next);
        let old_isolated = std::mem::replace(&mut self.isolated_inputs, isolated_inputs);
        for &i in &self.active_rows {
            let row = &self.rows[i];
            let applied = self.linked_values.get(&row.parameter.id).copied();
            let isolated = self.isolated_inputs.contains(&row.parameter.id);
            if let Some(controls) = &row.controls
                && (previous.get(&row.parameter.id).copied() != applied
                    || old_isolated.contains(&row.parameter.id) != isolated)
            {
                controls.view.update(cx, |v, cx| {
                    v.isolated = isolated;
                    v.applied = applied;
                    cx.notify();
                });
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn linked_value_in_test(&self, id: &str) -> Option<f32> {
        self.linked_values.get(id).copied()
    }

    pub(super) fn sync_motion_values(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let dragging = self.drag.motion_row();
        let indices = dragging
            .as_ref()
            .map_or(self.active_rows.as_slice(), std::slice::from_ref);
        for &index in indices {
            let row = &mut self.rows[index];
            let Some(controls) = &row.controls else {
                continue;
            };
            let editor = &owner.read(cx).editor;
            let channel =
                zipzi_editor_core::TimelineChannelId::Property(StateProperty::Parameter {
                    parameter: row.parameter.id.clone(),
                });
            let value = editor
                .motion_field_value(&channel)
                .unwrap_or(row.parameter.default_value);
            let key_error = editor
                .toggle_motion_key(&channel, None)
                .err()
                .map(|error| error.to_string());
            let motion = MotionRowState {
                mark: KeyframeMark::from(editor.motion_field_key_at_head(&channel)),
                value_disabled: !editor.motion_head_editable() || key_error.is_some(),
                key_error,
            };
            if value != row.parameter.value {
                row.parameter.value = value;
                row.sync_value_display(true, window, cx);
            }
            if controls.view.read(cx).motion.as_ref() != Some(&motion) {
                controls.view.update(cx, |v, cx| {
                    v.motion = Some(motion);
                    cx.notify();
                });
            }
        }
    }
    pub(super) fn create_controls(
        &self,
        row: &ParameterRowModel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ParameterControls {
        let document_id = self.document_id;
        let panel = cx.weak_entity();
        let parameter = &row.parameter;
        let visual = &row.visual;
        let object = ObjectRef::new(zipzi_editor_core::ObjectKind::Parameter, &parameter.id);
        let selected = self.navigation.inspected.as_ref() == Some(&object);
        let cursor = self.navigation_focused
            && self.navigation.cursor.as_ref() == Some(&ParameterCursor::Object(object));
        let slider = cx.new(|_| {
            let span = parameter.maximum - parameter.minimum;
            SliderState::new()
                .min(parameter.minimum)
                .max(parameter.maximum)
                .step(
                    10_f32
                        .powi(-(parameter.decimal_places as i32))
                        .min(span)
                        .max(span / 1000.)
                        .max(f32::EPSILON),
                )
                .default_value(parameter.value)
        });
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .step(0.1)
                .default_value(format_value(parameter.value))
        });
        let number_input = cx.new(|cx| {
            SlideNumberInput::new(
                input.clone(),
                parameter.name.clone(),
                slide_number_options(&parameter, parameter.value, false),
                window,
                cx,
            )
        });
        let isolated = self.owner.upgrade().is_some_and(|h| {
            h.read(cx)
                .editor
                .document()
                .is_some_and(|d| d.shape_slice().contains_key(&parameter.id))
        });
        let view = cx.new(|cx| ParameterRowView {
            isolated,
            panel: panel.clone(),
            document_id,
            parameter: parameter.clone(),
            applied: self.linked_values.get(&parameter.id).copied(),
            visual: visual.clone(),
            slider: slider.clone(),
            input: input.clone(),
            number_input: number_input.clone(),
            disabled: self.rows_disabled,
            motion: None,
            summary: row.summary.clone(),
            directly_related: row.directly_related,
            indirectly_related: row.indirectly_related,
            selected,
            cursor,
            depth: row.depth,
            linked: None,
            _observe: cx.observe(&slider, |_, _, cx| cx.notify()),
            _partner_observe: None,
            sorting: self.sorting.clone(),
        });
        let parameter_id = parameter.id.clone();
        let slide_subscription = cx.subscribe_in(
            &number_input,
            window,
            move |this: &mut Self, source, event: &SlideNumberChange, window, cx| {
                let Some(document_id) = document_id else {
                    return;
                };
                if this.rows.iter().any(|row| {
                    row.parameter.id == parameter_id
                        && row
                            .controls
                            .as_ref()
                            .is_some_and(|c| &c.number_input == source)
                }) {
                    this.apply_values(
                        document_id,
                        &[(parameter_id.clone(), event.0 as f32)],
                        window,
                        cx,
                    );
                }
            },
        );
        let parameter_id = parameter.id.clone();
        let gesture_id = parameter_id.clone();
        let gesture_subscription = cx.subscribe_in(
            &number_input,
            window,
            move |this: &mut Self,
                  source,
                  event: &crate::ui::slide_number_input::SlideNumberGesture,
                  _,
                  cx| {
                use crate::ui::slide_number_input::SlideNumberGesture;
                let Some(document) = document_id.filter(|_| {
                    this.animation
                        && this.rows.iter().any(|row| {
                            row.parameter.id == gesture_id
                                && row
                                    .controls
                                    .as_ref()
                                    .is_some_and(|c| &c.number_input == source)
                        })
                }) else {
                    return;
                };
                let _ = this.owner.update(cx, |owner, cx| match event {
                    SlideNumberGesture::Begin => {
                        if !owner.editor.motion_head_editable() {
                            return;
                        }
                        let channel = zipzi_editor_core::TimelineChannelId::Property(
                            StateProperty::Parameter {
                                parameter: gesture_id.clone(),
                            },
                        );
                        let result = owner
                            .editor
                            .motion_field_command(&channel, None)
                            .and_then(|_| {
                                owner
                                    .editor
                                    .inspect_animation_resource(document, channel.object().unwrap())
                            })
                            .and_then(|_| {
                                owner
                                    .editor
                                    .begin_timeline_edit(document, "Edit motion parameter")
                            });
                        if let Ok(token) = result {
                            this.number_edit = Some((document, gesture_id.clone(), token));
                        }
                    }
                    SlideNumberGesture::End | SlideNumberGesture::Cancel => {
                        if let Some((doc, id, token)) = this.number_edit.take()
                            && id == gesture_id
                            && owner
                                .editor
                                .timeline_edit()
                                .is_some_and(|e| e.identity.edit == token.edit)
                        {
                            let result = if matches!(event, SlideNumberGesture::End) {
                                owner.editor.finish_timeline_edit(doc, token)
                            } else {
                                owner.editor.cancel_timeline_edit_for(doc, token);
                                Ok(())
                            };
                            owner.complete_edit(result, cx);
                        }
                    }
                });
            },
        );
        let input_subscription = cx.subscribe_in(
            &input,
            window,
            move |this: &mut Self, source, event: &InputEvent, window, cx| {
                let Some(document_id) = document_id else {
                    return;
                };
                if this.document_id != Some(document_id) {
                    return;
                }
                let Some(row) = this.rows.iter_mut().find(|row| {
                    row.parameter.id == parameter_id
                        && row.controls.as_ref().is_some_and(|c| &c.input == source)
                }) else {
                    return;
                };
                match event {
                    InputEvent::Change => row.input_dirty = true,
                    InputEvent::PressEnter { .. } | InputEvent::Blur => {
                        this.commit_input(document_id, &parameter_id, window, cx)
                    }
                    InputEvent::Focus => {}
                }
            },
        );
        ParameterControls {
            view,
            slider,
            input,
            number_input,
            _subscriptions: [slide_subscription, input_subscription, gesture_subscription],
        }
    }

    fn refresh_binding_hints(&mut self, owner: &Entity<EditorView>, cx: &mut Context<Self>) {
        if let Some(doc) = owner.read(cx).editor.document() {
            let index = doc.object_index();
            let selection = self.visual_selection.as_deref().unwrap_or_default();
            for row in &mut self.rows {
                let bindings = index.parameter(&row.parameter.id);
                let summary = format!(
                    "· {} {} · {} {} · B{}",
                    t!("editor.direct_bindings"),
                    bindings.direct_count(&index),
                    t!("editor.indirect_influences"),
                    bindings.indirect_count(),
                    bindings.blend.len()
                );
                let directly_related = selection.iter().any(|r| {
                    bindings
                        .regular
                        .iter()
                        .chain(&bindings.blend)
                        .any(|reference| index.binding(reference).is_some_and(|b| &b.target == r))
                });
                let indirectly_related = selection
                    .iter()
                    .any(|r| bindings.indirect.iter().any(|path| &path.target == r));
                if row.directly_related == directly_related
                    && row.indirectly_related == indirectly_related
                    && row.summary == summary
                {
                    continue;
                }
                row.directly_related = directly_related;
                row.indirectly_related = indirectly_related;
                row.summary = summary;
                if let Some(controls) = &row.controls {
                    controls.view.update(cx, |v, cx| {
                        v.directly_related = directly_related;
                        v.indirectly_related = indirectly_related;
                        v.summary.clone_from(&row.summary);
                        cx.notify();
                    });
                }
            }
        }
    }
}

impl ParameterRowModel {
    fn new(parameter: ParameterValue, visual: Option<&ParameterVisual>) -> Self {
        Self {
            parameter,
            visual: visual.cloned().unwrap_or_else(|| ParameterVisual {
                kind: Default::default(),
                repeat: false,
                keys: Vec::new(),
            }),
            summary: String::new(),
            directly_related: false,
            indirectly_related: false,
            depth: 0,
            controls: None,
            input_dirty: false,
            desired: None,
        }
    }

    fn accepts_range(&self, parameter: &ParameterValue) -> bool {
        self.parameter.minimum == parameter.minimum
            && self.parameter.maximum == parameter.maximum
            && self.parameter.decimal_places == parameter.decimal_places
    }

    fn update(
        &mut self,
        parameter: ParameterValue,
        visual: Option<&ParameterVisual>,
        window: &mut Window,
        cx: &mut Context<ParametersPanel>,
    ) {
        let changed =
            parameter != self.parameter || visual.is_some_and(|visual| self.visual != *visual);
        if let Some(visual) = visual {
            self.visual.clone_from(visual);
        }
        self.parameter = parameter;
        if changed && let Some(controls) = &self.controls {
            controls.view.update(cx, |view, cx| {
                view.parameter.clone_from(&self.parameter);
                view.visual.clone_from(&self.visual);
                cx.notify();
            });
        }
        self.sync_value_display(true, window, cx);
    }
}
