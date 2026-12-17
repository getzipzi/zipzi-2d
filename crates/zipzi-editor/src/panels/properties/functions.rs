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
            S::Shape => t!("timeline.trace_shape"),
            S::Control => t!("timeline.source_axis"),
            S::Expression => t!("timeline.source_expression"),
            S::AutoEyeBlink => t!("timeline.source_auto_eye_blink"),
            S::Cursor => t!("timeline.source_cursor"),
            S::Breath => t!("timeline.source_breath"),
            S::MotionEffect | S::Motion => t!("timeline.source_motion"),
            S::PhysicsInput => t!("timeline.source_input"),
            S::PhysicsOutput if route.open_node => t!("timeline.source_node"),
            S::PhysicsOutput => t!("timeline.source_output"),
            S::PoseEntry | S::PoseLink => t!("timeline.source_pose"),
            S::Sequence => t!("sequence.title"),
            S::Attachment => t!("skeletal.slot"),
            S::Bone => t!("skeletal.bone"),
            S::ConstraintInput | S::RigConstraint => t!("timeline.source_constraint"),
            S::Slider => "Slider".into(),
        };
        label = format!("{kind}   {label}");
        if let Some(zipzi_core::skeleton::Channel::Constraint(ch)) = route.source.channel {
            label.push_str(&format!(
                " · {}",
                crate::panels::timeline::constraint_channel_name(ch)
            ));
        }
        if let Some(write) = &route.discrete {
            use zipzi_core::skeleton::DiscreteValue;
            let value = match &write.value {
                DiscreteValue::Sequence { frame } => format!("#{frame}"),
                DiscreteValue::Attachment { placeholder_id } => {
                    placeholder_id.clone().unwrap_or_else(|| "∅".into())
                }
            };
            label.push_str(&format!(
                "  {} s → ◆ {} s → {value}",
                number(write.seconds),
                number(write.key_time)
            ));
        }
        if let Some(position) = route.solver_position {
            label.push_str(&format!(
                " · {} {}",
                t!("timeline.source_step"),
                position + 1
            ));
        }
        for (name, value) in &route.solver_inputs {
            label.push_str(&format!(
                "  {name} = {}",
                value.map_or_else(|| "—".into(), number)
            ));
        }
        if let Some(n) = route.activation {
            label.push_str(&format!("  #{}", n + 1));
            if let Some(t) = route.elapsed {
                label.push_str(&format!("  {} s", number(t)));
            }
        }
        if let Some(n) = route.substep {
            label.push_str(&format!("  {} {n}", t!("timeline.source_step")));
        } else if route.request.is_some()
            && route.source.kind == S::PhysicsOutput
            && row.after.is_some()
        {
            label.push_str(&format!("  {}", t!("timeline.trace_end")));
        }
        if let Some(value) = route.value
            && (row.after.is_none()
                || matches!(
                    route.source.kind,
                    S::Expression | S::ConstraintInput | S::RigConstraint
                ))
        {
            label.push_str(&format!("  ({})", number(value)));
        }
        let reason = match (&route.source.status, route.participation) {
            (SourceStatus::Disabled, _) => Some(t!("timeline.source_disabled")),
            (SourceStatus::Shadowed { .. }, _) => Some(t!("timeline.source_shadowed")),
            (SourceStatus::Available, Some(Participation::Disabled)) => {
                Some(t!("timeline.source_disabled"))
            }
            (SourceStatus::Available, Some(Participation::NotExecuted)) => {
                Some(t!("timeline.source_not_executed"))
            }
            (SourceStatus::Available, Some(Participation::Overridden)) => {
                Some(t!("timeline.source_overridden"))
            }
            (SourceStatus::Available, Some(Participation::ZeroWeight)) => {
                Some(t!("timeline.source_zero_weight"))
            }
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
            if let Some(writer) = &route.overridden_by {
                label.push_str(&format!(" ({writer})"));
            }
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
        && (weight != 1.
            || row.route.as_ref().is_some_and(|route| {
                route.source.kind == S::RigConstraint && route.source.channel.is_some()
            }))
    {
        label.push_str(&format!("   × {}", number(weight)));
    }
    label
}

pub(crate) struct FrozenTrace {
    doc: DocumentId,
    revision: u64,
    object: ObjectRef,
    position: (u64, u64, f32),
    rows: Arc<[zipzi_editor_core::FunctionContribution]>,
}

fn frozen<'a>(o: &'a EditorView, object: &ObjectRef) -> Option<(&'a FrozenTrace, bool)> {
    let trace = o.source_trace.as_ref()?;
    if o.editor.active_id() != Some(trace.doc)
        || &trace.object != object
        || o.editor.edit_target() != EditTarget::Result
    {
        return None;
    }
    let stale = o.editor.function_trace_position() != Some(trace.position)
        || o.editor.document()?.model_generation() != trace.revision;
    Some((trace, stale))
}

fn can_open(row: &zipzi_editor_core::FunctionContribution, target: EditTarget) -> bool {
    row.route.as_ref().map_or(
        target != EditTarget::Character || row.input.is_some(),
        |route| {
            !matches!(route.source.status, SourceStatus::MissingOwner)
                && (!matches!(route.source.kind, S::Shape | S::Control)
                    || !route.source.inputs.is_empty())
        },
    )
}

fn jump(
    o: &mut EditorView,
    token: zipzi_editor_core::InspectionContextToken,
    doc: DocumentId,
    row: &zipzi_editor_core::FunctionContribution,
    w: &mut Window,
    cx: &mut Context<EditorView>,
) {
    if o.editor.inspection_context_token() != Some(token) || !o.prepare_property_inputs(doc, w, cx)
    {
        return;
    }
    let result = if let Some(route) = &row.route {
        o.editor.open_function_source(doc, route)
    } else if let Some(input) = &row.input {
        o.editor.open_character_axis(doc, input)
    } else {
        if o.editor.edit_target() == EditTarget::Result {
            if let Err(err) = o
                .editor
                .set_animation_preview_mode(doc, zipzi_editor_core::AnimationPreviewMode::Editing)
            {
                o.complete_edit(Err(err), cx);
                return;
            }
        }
        o.editor.enter_function(doc, &row.call)
    };
    if result.is_ok() {
        o.show_panel(PanelKind::FunctionEditor, w, cx)
    }
    o.complete_edit(result, cx);
}

/// Both the inspector and local connection view read this same immutable snapshot.
pub(crate) fn trace_panel(
    state: &EditorView,
    owner: WeakEntity<EditorView>,
    object: &ObjectRef,
    wide: bool,
) -> Option<AnyElement> {
    let e = &state.editor;
    if e.edit_target() != EditTarget::Result {
        return None;
    }
    let doc = e.active_id()?;
    let token = e.inspection_context_token()?;
    let snapshot = frozen(state, object);
    let target = object.clone();
    let host = owner.clone();
    let mut header = div().flex().items_center().gap_1().flex_shrink_0().child(
        compact::header_button(Button::new(if wide {
            "flow-trace-frame"
        } else {
            "trace-frame"
        }))
        .label(if snapshot.is_some() {
            t!("timeline.trace_refresh")
        } else {
            t!("timeline.trace_frame")
        })
        .disabled(e.function_trace_position().is_none())
        .on_click(move |_, _, cx| {
            let _ = host.update(cx, |o, cx| {
                let e = &o.editor;
                if e.inspection_context_token() != Some(token) || e.active_id() != Some(doc) {
                    return;
                }
                let Some(position) = e.function_trace_position() else {
                    return;
                };
                let result = e.function_contributions(&target).map(|rows| FrozenTrace {
                    doc,
                    revision: e.document().unwrap().model_generation(),
                    object: target.clone(),
                    position,
                    rows: rows.into(),
                });
                match result {
                    Ok(trace) => {
                        o.source_trace = Some(trace);
                        o.redraw(cx);
                    }
                    Err(error) => o.complete_edit(Err(error), cx),
                }
            });
        }),
    );
    let mut panel = div()
        .flex()
        .flex_col()
        .min_w_0()
        .w_full()
        .text_xs()
        .flex_shrink_0();
    if let Some((trace, stale)) = snapshot {
        let (_, cycle, time) = trace.position;
        let host = owner.clone();
        header = header
            .child(
                div().min_w_0().flex_1().overflow_hidden().child(
                    t!(
                        "timeline.trace_position",
                        cycle = cycle + 1,
                        time = number(time)
                    )
                    .into_owned(),
                ),
            )
            .child(
                Button::new(if wide {
                    "flow-trace-close"
                } else {
                    "trace-close"
                })
                .ghost()
                .xsmall()
                .icon(gpui_kit::assets::IconName::X)
                .on_click(move |_, _, cx| {
                    let _ = host.update(cx, |o, cx| {
                        o.source_trace = None;
                        o.redraw(cx);
                    });
                }),
            );
        let mut cards = div()
            .id(if wide { "flow-stages" } else { "trace-stages" })
            .test_support()
            .overflow_y_scroll()
            .max_h(compact::rem(if wide { 280. } else { 164. }))
            .px_1();
        if trace.rows.is_empty() {
            cards = cards.child(t!("timeline.trace_empty").into_owned());
        }
        // The upstream query starts at the selection. Present its dependencies
        // in evaluation stages, keeping the original order within each stage.
        let mut ordered: Vec<_> = trace.rows.iter().enumerate().collect();
        ordered.sort_by_key(|(_, row)| match row.route.as_ref().map(|r| r.source.kind) {
            Some(S::Motion | S::MotionEffect) => 0,
            Some(S::Expression) => 1,
            Some(S::PhysicsInput) => 3,
            Some(S::PhysicsOutput) => 4,
            Some(S::Shape) => 6,
            Some(S::RigConstraint | S::PoseEntry | S::PoseLink) => 5,
            _ => 2,
        });
        for (order, (i, row)) in ordered.into_iter().enumerate() {
            let host = owner.clone();
            let label = source_label(row);
            let rows = trace.rows.clone();
            let position = trace.position;
            let key = if wide { "flow-stage" } else { "trace-stage" };
            let enabled = !stale && can_open(row, EditTarget::Result);
            cards = cards.child(
                div()
                    .id(SharedString::from(format!("{key}-{i}")))
                    .test_support()
                    .border_b_1()
                    .py_1()
                    .px_1()
                    .opacity(if enabled { 1. } else { 0.55 })
                    .child(format!(
                        "{}  {} {}",
                        order + 1,
                        label,
                        if enabled { "↗" } else { "" }
                    ))
                    .when(enabled, |card| {
                        card.cursor_pointer().on_click(move |_, w, cx| {
                            let _ = host.update(cx, |o, cx| {
                                if o.editor.function_trace_position() == Some(position) {
                                    jump(o, token, doc, &rows[i], w, cx)
                                }
                            });
                        })
                    }),
            );
        }
        panel = panel
            .child(header)
            .when(stale, |p| {
                p.child(
                    div()
                        .id("trace-stale")
                        .test_support()
                        .px_2()
                        .child(t!("timeline.trace_stale").into_owned()),
                )
            })
            .child(cards);
    } else {
        panel = panel.child(header);
    }
    Some(panel.into_any_element())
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
                    | K::Slot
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
            EditTarget::Result if matches!(object.kind, K::Bone | K::RigConstraint) => {}
            EditTarget::Setup | EditTarget::Character if object.kind == K::Bone => {}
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
        let rotation = (object.kind == K::Bone
            && matches!(target, EditTarget::Setup | EditTarget::Character))
        .then(|| {
            let (bone, owner) = (object.id.clone(), owner.clone());
            compact::header_button(Button::new("bone-rotation-sources"))
                .label(format!("{} · °", t!("timeline.property_source")))
                .dropdown_menu(move |m, w, cx| {
                    crate::panels::timeline::source_picker::rotation(m, owner.clone(), &bone, w, cx)
                })
        });
        let trace = trace_panel(state, owner.clone(), &object, false);
        Some(
            div()
                .flex()
                .flex_col()
                .w_full()
                .flex_shrink_0()
                .child(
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
                            let rows = match frozen(host.read(cx), &object)
                                .filter(|(_, stale)| !*stale)
                                .map_or_else(
                                    || e.function_contributions(&object),
                                    |(trace, _)| Ok(trace.rows.to_vec()),
                                ) {
                                Ok(rows) => rows,
                                Err(err) => {
                                    return menu
                                        .item(PopupMenuItem::new(err.to_string()).disabled(true));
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
                                    .disabled(!can_open(&row, target))
                                    .on_click(
                                        move |_, w, cx| {
                                            let _ = owner.update(cx, |o, cx| {
                                                jump(o, token, doc, &row, w, cx)
                                            });
                                        },
                                    ),
                                );
                            }
                            menu
                        }),
                )
                .children(rotation)
                .children(trace)
                .into_any_element(),
        )
    }
}
