//! Reconcile document changes without rebuilding unchanged row entities.
//! Each row owns the controls and subscriptions for one parameter in one document.
use super::view::MotionRowState;
use super::*;
use crate::ui::keyframe_mark::KeyframeMark;

impl ParametersPanel {
    pub(super) fn sync_with_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            (
                owner.editor.active_id(),
                doc.map_or_else(Vec::new, |doc| {
                    let mut params = doc.parameters();
                    if self.animation {
                        for p in &mut params {
                            p.value = owner
                                .editor
                                .motion_field_value(
                                    &zipzi_editor_core::TimelineChannelId::Parameter(p.id.clone()),
                                )
                                .unwrap_or(p.default_value);
                        }
                    }
                    params
                }),
                doc.map(|doc| doc.evaluation_layout_id()),
                doc.map(|doc| doc.model_generation()),
                doc.map(|doc| {
                    format!(
                        "{:?}/{:?}",
                        doc.context().selections,
                        doc.context().active_binding
                    )
                }),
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
            if self.animation {
                return parameters
                    .iter()
                    .map(|p| {
                        (
                            p.id.clone(),
                            ParameterVisual {
                                kind: Default::default(),
                                repeat: false,
                                keys: vec![],
                            },
                        )
                    })
                    .collect();
            }
            owner
                .read(cx)
                .editor
                .document()
                .map_or_else(HashMap::new, |doc| doc.parameter_visuals())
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
                        self.create_row(parameter, visual, window, cx)
                    }
                })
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
            for row in &self.rows {
                if row.view.read(cx).motion.is_some() {
                    row.view.update(cx, |v, cx| {
                        v.motion = None;
                        cx.notify();
                    });
                }
            }
        }
        self.sync_navigation(cx);
    }

    pub(super) fn sync_motion_values(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let rows = match self.drag.motion_row() {
            Some(index) => self.rows.get_mut(index..=index).unwrap_or_default(),
            None => self.rows.as_mut_slice(),
        };
        for row in rows {
            let editor = &owner.read(cx).editor;
            let channel = zipzi_editor_core::TimelineChannelId::Parameter(row.parameter.id.clone());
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
            if row.view.read(cx).motion.as_ref() != Some(&motion) {
                row.view.update(cx, |v, cx| {
                    v.motion = Some(motion);
                    cx.notify();
                });
            }
        }
    }
    fn create_row(
        &self,
        parameter: ParameterValue,
        visual: Option<&ParameterVisual>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ParameterRow {
        let document_id = self.document_id;
        let panel = cx.weak_entity();
        let visual = visual.cloned().unwrap_or_else(|| ParameterVisual {
            kind: Default::default(),
            repeat: false,
            keys: Vec::new(),
        });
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
        let view = cx.new(|cx| ParameterRowView {
            panel: panel.clone(),
            document_id,
            parameter: parameter.clone(),
            visual: visual.clone(),
            slider: slider.clone(),
            input: input.clone(),
            number_input: number_input.clone(),
            disabled: self.rows_disabled,
            motion: None,
            summary: String::new(),
            directly_related: false,
            indirectly_related: false,
            selected: false,
            cursor: false,
            depth: 0,
            linked: None,
            _observe: cx.observe(&slider, |_, _, cx| cx.notify()),
            _partner_observe: None,
            sorting: self.sorting.clone(),
            _sorting_observe: cx.observe(&self.sorting, |_, _, cx| cx.notify()),
        });
        let parameter_id = parameter.id.clone();
        let slide_subscription = cx.subscribe_in(
            &number_input,
            window,
            move |this: &mut Self, source, event: &SlideNumberChange, window, cx| {
                let Some(document_id) = document_id else {
                    return;
                };
                if this
                    .rows
                    .iter()
                    .any(|row| row.parameter.id == parameter_id && &row.number_input == source)
                {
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
                  _,
                  event: &crate::ui::slide_number_input::SlideNumberGesture,
                  _,
                  cx| {
                use crate::ui::slide_number_input::SlideNumberGesture;
                let Some(document) = document_id.filter(|_| this.animation) else {
                    return;
                };
                let _ = this.owner.update(cx, |owner, cx| match event {
                    SlideNumberGesture::Begin => {
                        if !owner.editor.motion_head_editable() {
                            return;
                        }
                        let channel =
                            zipzi_editor_core::TimelineChannelId::Parameter(gesture_id.clone());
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
                let Some(row) = this
                    .rows
                    .iter_mut()
                    .find(|row| row.parameter.id == parameter_id && &row.input == source)
                else {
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
        ParameterRow {
            view,
            parameter,
            visual,
            slider,
            input,
            number_input,
            input_dirty: false,
            desired: None,
            _subscriptions: [slide_subscription, input_subscription, gesture_subscription],
        }
    }

    fn refresh_binding_hints(&self, owner: &Entity<EditorView>, cx: &mut Context<Self>) {
        if let Some(doc) = owner.read(cx).editor.document() {
            let index = doc.object_index();
            let selection = doc.context().selections.clone();
            for row in &self.rows {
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
                let view = row.view.read(cx);
                if view.directly_related == directly_related
                    && view.indirectly_related == indirectly_related
                    && view.summary == summary
                {
                    continue;
                }
                row.view.update(cx, |v, cx| {
                    v.directly_related = directly_related;
                    v.indirectly_related = indirectly_related;
                    v.summary = summary;
                    cx.notify();
                });
            }
        }
    }
}

impl ParameterRow {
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
        let visual = visual.filter(|visual| self.visual != **visual);
        if self.view.read(cx).parameter != parameter || visual.is_some() {
            if let Some(visual) = visual {
                self.visual = visual.clone();
            }
            self.view.update(cx, |view, cx| {
                view.parameter = parameter.clone();
                if let Some(visual) = visual {
                    view.visual = visual.clone();
                }
                cx.notify();
            });
        }
        self.parameter = parameter;
        self.sync_value_display(true, window, cx);
    }
}
