//! Parameter mappings for motion effects and mouse input.
use super::*;
use crate::properties::cursor_mapping::{MOTION_EFFECT_FIELDS, field_keys, parameter_choices};
use crate::properties::{Choice, cursor_mapping::Preset};
use gpui_kit::assets::IconName;
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectState};
use gpui_kit::component::tooltip::Tooltip;
use zipzi_editor_core::{CursorPreviewAxis, CursorPreviewBinding, CursorPreviewBindings};

const WIDTHS: [Option<f32>; 5] = [None, Some(68.), Some(50.), Some(26.), Some(26.)];

pub(super) struct CursorMappingPicker {
    document: DocumentId,
    add: Entity<SelectState<SearchableVec<Choice>>>,
    choices: Vec<Choice>,
    _subscription: Subscription,
}

impl PropertiesPanel {
    pub(crate) fn reveal_parameter_mapping(
        &mut self,
        context: zipzi_editor_core::InspectionContextToken,
        cx: &mut Context<Self>,
    ) {
        self.mapping_context = Some(context);
        self.locked_target = None;
        cx.notify();
    }
}

pub(super) struct CursorMappingView {
    owner: WeakEntity<EditorView>,
    parent: WeakEntity<PropertiesPanel>,
    picker: Option<CursorMappingPicker>,
    preset: Option<Preset>,
}

impl Render for CursorMappingView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(parent) = self.parent.upgrade() else {
            return Empty.into_any_element();
        };
        let Some(owner) = self.owner.upgrade() else {
            return Empty.into_any_element();
        };
        let Some(document) = owner.read(cx).editor.document() else {
            return Empty.into_any_element();
        };
        let parameters = document.parameters();
        let id = owner.read(cx).editor.active_id().unwrap();
        let model = document.skeletal_document();
        let state = model.editor_state();
        let mut presets = div().flex().items_center().gap_1().child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(t!("physics.motion_effect_mapping")),
        );
        for (preset, key, label) in [
            (Preset::Breath, "auto-breath", t!("physics.breath_settings")),
            (Preset::Blink, "auto-blink", t!("physics.blink_settings")),
        ] {
            let open = self.preset == Some(preset);
            presets = presets.child(
                compact::header_button(Button::new(key))
                    .label(label)
                    .selected(open)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.preset = (!open).then_some(preset);
                        cx.notify();
                    })),
            );
        }
        let settings = self.preset.map(|preset| {
            let customized = match preset {
                Preset::Breath => state.breath_preset.is_some(),
                Preset::Blink => state.blink_timing.is_some(),
            };
            let fields = parent.update(cx, |panel, cx| {
                preset
                    .fields()
                    .map(|(spec, _)| panel.render_field(spec.key, window, cx))
            });
            div()
                .flex()
                .flex_col()
                .gap(compact::rem(compact::GAP))
                .children(fields)
                .child(
                    compact::header_button(Button::new("auto-reset"))
                        .label(t!("timeline.auto_reset"))
                        .disabled(!customized || parent.read(cx).disabled)
                        .on_click(cx.listener(move |this, _, w, cx| {
                            if this.preset != Some(preset) || !this.allowed(id, w, cx) {
                                return;
                            }
                            let _ = this.owner.update(cx, |view, cx| {
                                let result = properties::cursor_mapping::edit_preset(
                                    &mut view.editor,
                                    id,
                                    Some(preset),
                                    Default::default(),
                                );
                                view.complete_edit(result, cx);
                            });
                        })),
                )
        });
        let effects = parent.update(cx, |panel, cx| {
            MOTION_EFFECT_FIELDS.map(|key| panel.render_field(key, window, cx))
        });
        let actions = self.cursor_mapping_actions(window, cx);
        let labels = [
            t!("physics.parameter"),
            t!("physics.cursor_axis"),
            "%".into(),
            "±".into(),
            "".into(),
        ];
        let help = [
            t!("physics.parameter"),
            t!("physics.cursor_axis"),
            t!("physics.cursor_influence"),
            t!("physics.reflect"),
            t!("physics.cursor_remove"),
        ];
        let mut header = table::header(cx);
        for (index, (width, (label, help))) in WIDTHS
            .into_iter()
            .zip(labels.into_iter().zip(help))
            .enumerate()
        {
            let help: SharedString = help.into();
            header = header.child(table::cell(
                width,
                div()
                    .id(SharedString::from(format!("cursor-mapping-column-{index}")))
                    .test_support()
                    .role(gpui::Role::ColumnHeader)
                    .aria_label(help.clone())
                    .truncate()
                    .child(label)
                    .tooltip(move |window, cx| Tooltip::new(help.clone()).build(window, cx)),
                cx,
            ));
        }
        let width: f32 = WIDTHS
            .into_iter()
            .map(|width| width.unwrap_or(table::FLEX_MIN_WIDTH))
            .sum();
        let mut rows = div().flex().flex_col().w_full();
        for parameter in parameters {
            let fields = field_keys(&parameter.id);
            if parent.read(cx).form.fields.contains_key(&fields[0]) {
                rows = rows.child(self.cursor_mapping_row(parameter, fields, window, cx));
            }
        }
        let mappings = div()
            .size_full()
            .flex()
            .flex_col()
            .p(compact::rem(compact::PADDING))
            .gap(compact::rem(compact::PADDING))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(compact::rem(compact::GAP))
                    .child(presets)
                    .children(effects)
                    .children(settings),
            )
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t!("physics.cursor_mapping")),
            )
            .child(actions)
            .child(
                div()
                    .id("cursor-mapping-table")
                    .test_support()
                    .role(gpui::Role::Table)
                    .aria_label(t!("physics.cursor_mapping"))
                    .flex_shrink_0()
                    .w_full()
                    .min_w_0()
                    .child(
                        div()
                            .w_full()
                            .child(
                                div()
                                    .w_full()
                                    .min_w(compact::rem(width))
                                    .flex()
                                    .flex_col()
                                    .pb(compact::rem(compact::PADDING))
                                    .child(header)
                                    .child(rows),
                            )
                            .overflow_x_scrollbar(),
                    ),
            )
            .overflow_y_scrollbar();
        div()
            .id("object-properties")
            .test_support()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(mappings)
            .into_any_element()
    }
}

impl CursorMappingView {
    pub(super) fn new(owner: WeakEntity<EditorView>, parent: WeakEntity<PropertiesPanel>) -> Self {
        Self {
            owner,
            parent,
            picker: None,
            preset: None,
        }
    }

    fn allowed(&self, document: DocumentId, window: &mut Window, cx: &mut App) -> bool {
        self.parent
            .update(cx, |parent, cx| {
                parent.allowed(parent.epoch, window, cx)
                    && parent.target.as_ref().is_some_and(|target| {
                        target.document == document && target.is_parameter_mapping()
                    })
            })
            .unwrap_or(false)
    }

    fn cursor_mapping_actions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(owner) = self.owner.upgrade() else {
            return Empty.into_any_element();
        };
        let editor = &owner.read(cx).editor;
        let (Some(doc), Some(document)) = (editor.document(), editor.active_id()) else {
            return Empty.into_any_element();
        };
        let bindings = doc.cursor_preview_bindings();
        let customized = doc.has_custom_cursor_preview_bindings();
        let choices: Vec<_> = parameter_choices(doc)
            .into_iter()
            .filter(|choice| {
                bindings
                    .get(&choice.value)
                    .is_none_or(|binding| binding.axis == CursorPreviewAxis::Disabled)
            })
            .collect();
        let disabled = !self.allowed(document, window, cx);
        if self
            .picker
            .as_ref()
            .is_none_or(|picker| picker.document != document)
        {
            let add = cx.new(|cx| {
                SelectState::new(SearchableVec::new(choices.clone()), None, window, cx)
                    .searchable(true)
            });
            let subscription =
                cx.subscribe_in(&add, window, move |this, source, event, window, cx| {
                    let SelectEvent::Confirm(Some(id)) = event else {
                        return;
                    };
                    if this
                        .picker
                        .as_ref()
                        .is_none_or(|picker| picker.add != *source)
                    {
                        return;
                    }
                    this.change_cursor_mapping(document, window, cx, |mut bindings| {
                        bindings
                            .entry(id.clone())
                            .and_modify(|binding| binding.axis = CursorPreviewAxis::X)
                            .or_insert(CursorPreviewBinding {
                                axis: CursorPreviewAxis::X,
                                influence_percent: 100.,
                                reversed: false,
                            });
                        Some(bindings)
                    });
                    source.update(cx, |state, cx| state.set_selected_index(None, window, cx));
                });
            self.picker = Some(CursorMappingPicker {
                document,
                add,
                choices: choices.clone(),
                _subscription: subscription,
            });
        }
        let picker = self.picker.as_mut().unwrap();
        if picker.choices != choices {
            picker.add.update(cx, |state, cx| {
                state.set_items(SearchableVec::new(choices.clone()), window, cx);
            });
            picker.choices = choices;
        }

        div()
            .id("cursor-mapping-actions")
            .test_support()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(compact::rem(compact::GAP))
            .child(compact::property_row(
                t!("physics.cursor_add"),
                controls::property_select(
                    Select::new(&picker.add)
                        .id("cursor-mapping-add")
                        .prefix(|| {
                            crate::ui::object_reference::object_icon(
                                zipzi_editor_core::ObjectKind::Parameter,
                            )
                            .xsmall()
                            .into_any_element()
                        })
                        .accessibility_label(t!("physics.cursor_add"))
                        .placeholder(t!("properties.add_effect_parameter"))
                        .disabled(disabled || picker.choices.is_empty()),
                ),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(compact::rem(compact::GAP))
                    .child(
                        compact::button(Button::new("cursor-mapping-defaults"))
                            .label(t!("physics.cursor_defaults"))
                            .disabled(disabled || !customized)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.change_cursor_mapping(document, window, cx, |_| None);
                            })),
                    )
                    .child(
                        compact::button(Button::new("cursor-mapping-clear"))
                            .label(t!("physics.cursor_clear"))
                            .disabled(disabled || bindings.is_empty())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.change_cursor_mapping(document, window, cx, |_| {
                                    Some(CursorPreviewBindings::new())
                                });
                            })),
                    ),
            )
            .into_any_element()
    }

    fn cursor_mapping_row(
        &mut self,
        parameter: zipzi_editor_core::ParameterValue,
        [axis, influence, reversed]: [PropertyKey; 3],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(parent) = self.parent.upgrade() else {
            return Empty.into_any_element();
        };
        let Some(document) = parent
            .read(cx)
            .target
            .as_ref()
            .map(|target| target.document)
        else {
            return Empty.into_any_element();
        };
        let label: SharedString = parameter.name.into();
        let parameter = parameter.id;
        let row = table::row(format!("cursor-mapping-row-{parameter}"), cx)
            .test_support()
            .aria_label(label.clone());
        let locate = self
            .owner
            .upgrade()
            .and_then(|v| crate::authoring::AuthoringContext::capture(&v.read(cx).editor))
            .map(|context| {
                crate::ui::object_reference::locate_button(
                    &format!("cursor-{parameter}"),
                    self.owner.clone(),
                    context,
                    ObjectRef::new(zipzi_editor_core::ObjectKind::Parameter, &parameter),
                )
            });
        let name = div()
            .id("cursor-mapping-parameter")
            .flex_1()
            .min_w_0()
            .truncate()
            .child(label.clone())
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx));
        let remove = compact::field_action(Button::new(format!("cursor-remove-{parameter}")))
            .icon(IconName::X)
            .tooltip(t!("physics.cursor_remove"))
            .accessibility_label(t!("physics.cursor_remove"))
            .disabled(parent.read(cx).disabled)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.change_cursor_mapping(document, window, cx, |mut bindings| {
                    bindings.remove(&parameter);
                    Some(bindings)
                });
            }));
        let [axis, influence, reversed] = parent.update(cx, |panel, cx| {
            [axis, influence, reversed].map(|key| panel.render_field_control(key, window, cx))
        });
        let cells = [
            div()
                .flex()
                .items_center()
                .min_w_0()
                .child(name)
                .when_some(locate, |row, b| row.child(b))
                .into_any_element(),
            axis,
            influence,
            reversed,
            div()
                .flex()
                .justify_center()
                .child(remove)
                .into_any_element(),
        ];
        row.children(
            WIDTHS
                .into_iter()
                .zip(cells)
                .map(|(width, content)| table::cell(width, content, cx)),
        )
        .into_any_element()
    }

    fn change_cursor_mapping(
        &mut self,
        document: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(CursorPreviewBindings) -> Option<CursorPreviewBindings>,
    ) {
        if !self.allowed(document, window, cx) {
            return;
        }
        let _ = self.owner.update(cx, |view, cx| {
            let result =
                properties::cursor_mapping::edit_bindings(&mut view.editor, document, |bindings| {
                    Ok(change(bindings))
                });
            view.complete_edit(result, cx);
        });
    }
}
