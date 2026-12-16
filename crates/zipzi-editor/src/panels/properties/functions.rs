//! Read the dependency list on demand, without sampling the program on every redraw.
use super::*;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use zipzi_animation::Participation;
use zipzi_core::function::{SourceKind as S, SourceStatus};
use zipzi_editor_core::{EditTarget, ObjectKind, PanelKind};

fn number(value: f32) -> String {
    format!("{value:.6}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string()
}

fn source_label(row: &zipzi_editor_core::FunctionContribution) -> String {
    let mut label = format!("{}  →  {}", row.source, row.target);
    if let Some(route) = &row.route {
        let kind = match route.source.kind {
            S::Shape | S::Control => t!("timeline.source_axis"),
            S::Expression => t!("timeline.source_expression"),
            S::AutoEyeBlink => t!("timeline.source_auto_eye_blink"),
            S::Cursor => t!("timeline.source_cursor"),
            S::Breath => t!("timeline.source_breath"),
            S::MotionEffect | S::Motion => t!("timeline.source_motion"),
            S::PhysicsInput => t!("timeline.source_input"),
            S::PhysicsOutput if route.open_node => t!("timeline.source_node"),
            S::PhysicsOutput => t!("timeline.source_output"),
            S::PoseEntry | S::PoseLink => t!("timeline.source_pose"),
            S::RigConstraint => t!("timeline.source_constraint"),
            S::Slider => "Slider".into(),
        };
        label = format!("{kind}   {label}");
        if let Some(n) = route.activation {
            label.push_str(&format!("  #{}", n + 1));
        }
        if let Some(n) = route.substep {
            label.push_str(&format!("  {} {n}", t!("timeline.source_step")));
        }
        if let Some(value) = route.value
            && (row.after.is_none() || route.source.kind == S::Expression)
        {
            label.push_str(&format!("  ({})", number(value)));
        }
        let reason = match (&route.source.status, route.participation) {
            (SourceStatus::Disabled, _) => Some(t!("timeline.source_disabled")),
            (SourceStatus::Shadowed { .. }, _) => Some(t!("timeline.source_shadowed")),
            (SourceStatus::Available, Some(Participation::Inactive)) => {
                Some(t!("timeline.source_inactive"))
            }
            (SourceStatus::Available, Some(Participation::Bypassed)) => {
                Some(t!("timeline.source_bypassed"))
            }
            (SourceStatus::Available, Some(Participation::NoStep)) => {
                Some(t!("timeline.source_no_step"))
            }
            (SourceStatus::Available, _) => None,
            _ => Some(t!("timeline.source_missing")),
        };
        if let Some(text) = reason {
            label.push_str(&format!("  ·  {text}"));
        }
    }
    if let Some(after) = row.after {
        if let Some(before) = row.before {
            label.push_str(&format!("   {} → {}", number(before), number(after)));
        } else {
            label.push_str(&format!("   {}", number(after)));
        }
    }
    if let Some(weight) = row.weight
        && weight != 1.
    {
        label.push_str(&format!("   × {}", number(weight)));
    }
    label
}

impl PropertiesPanel {
    pub(super) fn function_sources(
        &self,
        state: &EditorView,
        object: &ObjectRef,
    ) -> Option<AnyElement> {
        let editor = &state.editor;

        let token = editor.inspection_context_token()?;
        let doc = editor.active_id()?;
        let target = editor.edit_target();
        use ObjectKind as K;
        match target {
            EditTarget::Unavailable | EditTarget::SetupWeights => return None,
            _ if matches!(
                object.kind,
                K::Mesh
                    | K::Part
                    | K::Parameter
                    | K::MeshBinding
                    | K::Expression
                    | K::ExpressionEntry
                    | K::ModelParameterGroup
                    | K::ModelParameterMember
                    | K::PhysicsGroup
                    | K::PhysicsInput
                    | K::PhysicsOutput
                    | K::PhysicsNode
                    | K::PoseEntry
                    | K::PoseLink
            ) => {}
            EditTarget::Motion | EditTarget::Result => {
                let p = editor.timeline_projection()?;
                if !p.channels.iter().any(|c| {
                    c.id.object().as_ref() == Some(object) && p.call_field_source(&c.id).is_some()
                }) {
                    return None;
                }
            }
            _ => return None,
        }
        let object = object.clone();
        let owner = self.owner.clone();
        Some(
            compact::header_button(Button::new("inspector-function-sources"))
                .label(t!("timeline.dependencies"))
                .dropdown_menu(move |m, _, cx| {
                    let mut menu = compact::menu(m);
                    let Some(host) = owner.upgrade() else {
                        return menu;
                    };
                    let e = &host.read(cx).editor;
                    if e.inspection_context_token() != Some(token) {
                        return menu;
                    }
                    let rows = match e.function_contributions(&object) {
                        Ok(rows) => rows,
                        Err(err) => {
                            return menu.item(PopupMenuItem::new(err.to_string()).disabled(true));
                        }
                    };
                    if rows.is_empty() {
                        return menu.item(
                            PopupMenuItem::new(t!("timeline.no_dependencies").into_owned())
                                .disabled(true),
                        );
                    }
                    if target == EditTarget::Result {
                        menu = menu.item(
                            PopupMenuItem::new(t!("timeline.open_source").into_owned())
                                .disabled(true),
                        );
                    }
                    for (i, row) in rows.into_iter().enumerate() {
                        let label = source_label(&row);
                        let owner = owner.clone();
                        let id = SharedString::from(format!("function-source-{i}"));
                        menu = menu.item(
                            PopupMenuItem::element(move |_, _| {
                                div().id(id.clone()).test_support().child(label.clone())
                            })
                            .disabled(row.route.as_ref().map_or(
                                target == EditTarget::Character && row.input.is_none(),
                                |route| {
                                    matches!(route.source.kind, S::Shape | S::Control)
                                        && route.source.inputs.is_empty()
                                },
                            ))
                            .on_click(move |_, w, cx| {
                                let _ = owner.update(cx, |o, cx| {
                                    if o.editor.inspection_context_token() != Some(token)
                                        || !o.prepare_property_inputs(doc, w, cx)
                                    {
                                        return;
                                    }
                                    let result = if let Some(route) = &row.route {
                                        o.editor.open_function_source(doc, route)
                                    } else if let Some(input) = &row.input {
                                        o.editor.open_character_axis(doc, input)
                                    } else {
                                        if target == EditTarget::Result {
                                            if let Err(err) = o.editor.set_animation_preview_mode(
                                                doc,
                                                zipzi_editor_core::AnimationPreviewMode::Editing,
                                            ) {
                                                o.complete_edit(Err(err), cx);
                                                return;
                                            }
                                        }
                                        o.editor.enter_function(doc, &row.call)
                                    };
                                    if result.is_ok() {
                                        o.show_panel(PanelKind::FunctionEditor, w, cx);
                                    }
                                    o.complete_edit(result, cx);
                                });
                            }),
                        );
                    }
                    menu
                })
                .into_any_element(),
        )
    }
}
