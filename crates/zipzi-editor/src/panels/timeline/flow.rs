//! Connections are projected from real call ports and active applications.
//! Local edits use a checked draft. Explicit source jumps use the editor's return stack.
use super::*;
use std::collections::{BTreeSet, HashSet};
use zipzi_core::{
    function::{Argument, CHARACTER_INSTANCE, Composite, FunctionDef},
    state::DocumentState,
};
use zipzi_editor_core::{
    EditTarget, Editor, FunctionChannels, ObjectKind as K, ObjectRef, PanelKind, ParameterTimeline,
};

#[derive(Clone)]
enum Open {
    Axis(String),
    Call(String),
    Motion(String),
    Mapped(String),
}

#[derive(Clone)]
struct Node {
    key: String,
    label: String,
    detail: String,
    object: Option<ObjectRef>,
    open: Option<Open>,
}
impl Node {
    fn new(key: impl Into<String>, label: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            detail: detail.into(),
            object: None,
            open: None,
        }
    }
    fn inspect(mut self, object: ObjectRef) -> Self {
        self.object = Some(object);
        self
    }
    fn jump(mut self, open: Open) -> Self {
        self.open = Some(open);
        self
    }
}
type Path = Vec<Node>;

fn number(v: f32) -> String {
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn parameter(model: &DocumentState, id: &str, detail: String) -> Node {
    Node::new(
        id,
        model.parameter(id).map_or(id, |p| p.name.as_str()),
        detail,
    )
    .inspect(ObjectRef::new(K::Parameter, id))
    .jump(Open::Axis(id.into()))
}

fn inputs(body: &Composite, call: &str) -> BTreeSet<String> {
    let mut pending = vec![call.to_owned()];
    let mut seen = HashSet::new();
    let mut roots = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        if let Some(edge) = body.calls.iter().find(|c| c.id == id) {
            for a in edge.arguments.values() {
                match a {
                    Argument::Input(k) => {
                        roots.insert(k.clone());
                    }
                    Argument::Output { call_id, .. } => pending.push(call_id.clone()),
                    Argument::Constant { .. } => {}
                }
            }
        }
    }
    roots
}

fn character(model: &DocumentState, view: &ParameterTimeline) -> Vec<Path> {
    use zipzi_core::document::ExpressionBlend as Blend;
    let axis = &view.context.axis.id;
    let mut raw = HashMap::new();
    let mut effective = HashMap::new();
    raw.insert(axis.clone(), view.input_cursor);
    effective.insert(axis.clone(), view.linked_cursor);
    let mut edges = vec![];
    if let Some(frame) = &view.controls
        && let Some(program) = model.function_program()
        && let Some(FunctionDef::Composite(body)) = program.definition(CHARACTER_INSTANCE)
    {
        for item in &frame.contributions {
            raw.entry(item.parameter.clone()).or_insert(item.before);
            effective.insert(item.parameter.clone(), item.after);
            let Some(call) = item.source.path.first() else {
                continue;
            };
            let Some(edge) = body.calls.iter().find(|c| c.id == *call) else {
                continue;
            };
            let op = match item.blend {
                Blend::Add => "+",
                Blend::Multiply => "×",
                Blend::Overwrite => "=",
            };
            let mut detail = item.source.scalar().map_or_else(
                || t!("timeline.source_inactive").into_owned(),
                |v| format!("{op} {}", number(v)),
            );
            if let Some(w) = item.weight.filter(|w| *w != 1.) {
                detail.push_str(&format!(
                    "   {} {}",
                    t!("timeline.control_weight"),
                    number(w)
                ));
            }
            let template = model.function_catalog().get(&edge.function_id);
            let mapped = model
                .motion_order()
                .iter()
                .filter_map(|id| model.motion_source(id))
                .find(|m| m.function_id == edge.function_id);
            let label = template
                .map(|t| t.name.clone())
                .or_else(|| mapped.as_ref().map(|m| m.name.clone()))
                .unwrap_or_else(|| t!("timeline.flow_driver").into_owned());
            let mut node = Node::new(call, label, detail)
                .inspect(ObjectRef::new(K::Parameter, &item.parameter));
            if template.is_some() {
                node.open = Some(Open::Call(call.clone()))
            } else if mapped.is_some() {
                node.open = Some(Open::Mapped(call.clone()))
            }
            let mut read = inputs(body, call);
            if let Some(weight) = item.weight_source.as_ref().and_then(|s| s.path.first()) {
                read.extend(inputs(body, weight));
            }
            edges.push((read, item.parameter.clone(), node, item.before, item.after));
        }
    }
    let input = |id: &str| {
        let value = raw
            .get(id)
            .or_else(|| view.context.fixed.get(id))
            .copied()
            .or_else(|| model.parameter(id).map(|p| p.default_value))
            .unwrap_or_default();
        let result = effective.get(id).copied().unwrap_or(value);
        parameter(
            model,
            id,
            if result != value {
                format!("{} → {}", number(value), number(result))
            } else {
                number(value)
            },
        )
    };
    // Walk predecessors and successors separately so a sibling consumer of
    // an upstream input cannot leak into the current target's neighborhood.
    let mut before = HashSet::from([axis.clone()]);
    let mut after = before.clone();
    for (read, out, ..) in edges.iter().rev() {
        if before.contains(out) {
            before.extend(read.iter().cloned());
        }
    }
    for (read, out, ..) in &edges {
        if read.iter().any(|id| after.contains(id)) {
            after.insert(out.clone());
        }
    }
    let mut paths: Vec<Path> = Vec::new();
    for (read, out, node, lo, hi) in edges {
        if !before.contains(&out) && !read.iter().any(|k| after.contains(k)) {
            continue;
        }
        let end = parameter(model, &out, format!("{} → {}", number(lo), number(hi)));
        if read.is_empty() {
            paths.push(vec![node, end]);
            continue;
        }
        for from in read {
            if let Some(line) = paths
                .iter_mut()
                .find(|p| p.last().is_some_and(|n| n.key == from))
            {
                line.extend([node.clone(), end.clone()]);
            } else {
                paths.push(vec![input(&from), node.clone(), end.clone()]);
            }
        }
    }
    for binding in model.binding_order() {
        let Some(grid) = model.mesh_shape(binding) else {
            continue;
        };
        let Some(mesh) = model.binding(binding).and_then(|b| model.mesh(&b.mesh_id)) else {
            continue;
        };
        for from in grid
            .call
            .arguments
            .values()
            .filter_map(Argument::input)
            .filter(|id| after.contains(*id))
        {
            let node = Node::new(
                &mesh.id,
                &mesh.name,
                t!("timeline.trace_shape").into_owned(),
            )
            .inspect(ObjectRef::new(K::Mesh, &mesh.id));
            if let Some(path) = paths
                .iter_mut()
                .find(|p| p.last().is_some_and(|n| n.key == from))
            {
                path.push(node);
            } else {
                paths.push(vec![input(from), node]);
            }
        }
    }
    if paths.is_empty() {
        paths.push(vec![input(axis)])
    }
    paths
}

fn motion(e: &Editor, model: &DocumentState, p: &TimelineProjection, time: f32) -> Vec<Path> {
    let Some(document) = e.active_id() else {
        return vec![];
    };
    let at = time.min(p.duration as f32);
    let Some(target) = e.inspection_context_token() else {
        return vec![];
    };
    let address = calls::Address {
        parameter_source: None,
        document,
        target,
        revision: model.content_id(),
        view: p.context.clone().into(),
        at,
    };
    let title = e.current_function_name().unwrap_or_default();
    let start = Node::new(
        &p.clip_id,
        title,
        format!(
            "{} {}",
            axis::frame_label(at, p.fps),
            t!("timeline.frames_label")
        ),
    )
    .inspect(ObjectRef::new(K::Motion, &p.clip_id));
    let mut paths = vec![];
    let mut nodes = std::collections::BTreeMap::new();
    for (call, name, caption) in calls::samples(model, &address) {
        nodes.insert(
            call.clone(),
            Node::new(&call, name, caption).jump(Open::Motion(call)),
        );
    }
    if let Ok(samples) = model.sample_motion_calls(&p.clip_id, at) {
        for (app, sample) in samples {
            let Some(call) = sample.path.first() else {
                continue;
            };
            let Some(edge) = model.function_calls(&p.clip_id).find(|c| c.id == *call) else {
                continue;
            };
            let mut node = nodes.get(call).cloned().unwrap_or_else(|| {
                Node::new(
                    call,
                    calls::motion_name(model, &edge.function_id),
                    t!("timeline.flow_driver").into_owned(),
                )
                .jump(Open::Call(call.clone()))
            });
            let mut path = vec![start.clone()];
            if let Some(ch) = p.call_output_channel(&app.target) {
                let mut end = Node::new(
                    &app.id,
                    &ch.name,
                    sample.scalar().map(number).unwrap_or_default(),
                );
                if let Some(o) = ch.id.object() {
                    node.object = Some(o.clone());
                    end.object = Some(o);
                }
                path.extend([node, end]);
            } else {
                path.push(node);
            }
            paths.push(path);
        }
    }
    for node in nodes.into_values() {
        if !paths
            .iter()
            .any(|line| line.get(1).is_some_and(|n| n.key == node.key))
        {
            paths.push(vec![start.clone(), node]);
        }
    }
    // The unfiltered rows contain one channel row per keyed target. The
    // channel catalog also includes every property available for authoring.
    for row in p.rows.iter() {
        let TimelineRowId::Channel(id) = &row.id else {
            continue;
        };
        let Some(ch) = p.channel(id) else {
            continue;
        };
        let mut end = Node::new(format!("{id:?}"), &ch.name, "");
        if let Some(object) = id.object() {
            end = end.inspect(object);
        }
        paths.push(vec![start.clone(), end]);
    }
    paths
}

fn project(e: &Editor, channels: &FunctionChannels, time: f32) -> Vec<Path> {
    let Some(doc) = e.document() else {
        return vec![];
    };
    let model = doc.skeletal_document();
    match channels {
        FunctionChannels::Motion(p) => motion(e, &model, p, time),
        FunctionChannels::Character(v) => character(&model, v),
        FunctionChannels::Expression(id) => {
            let Some(asset) = model.expression(id) else {
                return vec![];
            };
            asset
                .entries
                .iter()
                .filter_map(|row| {
                    use zipzi_core::document::{ExpressionBlend as Blend, ExpressionTarget};
                    let target = match &row.target {
                        ExpressionTarget::Resolved { parameter_id } => {
                            parameter(&model, parameter_id, String::new())
                        }
                        ExpressionTarget::Unresolved { runtime_id } => Node::new(
                            &row.id,
                            runtime_id,
                            t!("timeline.source_missing").into_owned(),
                        ),
                        _ => Node::new(
                            &row.id,
                            t!("authoring.unconfigured").into_owned(),
                            String::new(),
                        ),
                    };
                    let op = match row.blend.unwrap_or(Blend::Add) {
                        Blend::Add => "+",
                        Blend::Multiply => "×",
                        Blend::Overwrite => "=",
                    };
                    let value = if let Some(link) = model
                        .expression_calls(id)
                        .find(|l| l.outputs.contains_key(&row.id))
                    {
                        format!("{} · {}", link.function, link.outputs[&row.id])
                    } else if model.expression_curve(id, &row.id).is_some() {
                        "ƒ(t)".into()
                    } else {
                        number(row.value)
                    };
                    Some(vec![
                        Node::new(id, &asset.name, t!("editor.expressions").into_owned())
                            .inspect(ObjectRef::new(K::Expression, id)),
                        Node::new(
                            &row.id,
                            t!("timeline.flow_driver").into_owned(),
                            format!("{op} {value}"),
                        )
                        .inspect(ObjectRef::new(K::ExpressionEntry, &row.id)),
                        target,
                    ])
                })
                .collect()
        }
        FunctionChannels::Definition(v) => {
            let Some(program) = model.function_program() else {
                return vec![];
            };
            let Some(FunctionDef::Composite(body)) = program.definition(&v.definition) else {
                return vec![];
            };
            let mut paths = vec![];
            for call in &body.calls {
                let mut path = vec![];
                let sources = inputs(body, &call.id);
                let mut labels = Vec::new();
                for input in &body.inputs {
                    if sources.contains(&input.id) {
                        labels.push(format!("{}  {}", input.name, number(v.values[&input.id])))
                    }
                }
                for value in call.arguments.values() {
                    if let Argument::Constant { value, .. } = value {
                        labels.push(number(*value))
                    }
                }
                if !labels.is_empty() {
                    path.push(Node::new(
                        "input",
                        t!("timeline.flow_source").into_owned(),
                        labels.join(" · "),
                    ))
                }
                let node = if matches!(
                    program.definition(&call.function_id),
                    Some(FunctionDef::Composite(_))
                ) {
                    Node::new(
                        &call.id,
                        calls::motion_name(&model, &call.function_id),
                        t!("timeline.flow_driver").into_owned(),
                    )
                    .jump(Open::Call(call.id.clone()))
                } else {
                    Node::new(
                        &call.id,
                        t!("timeline.flow_mapping").into_owned(),
                        String::new(),
                    )
                };
                path.push(node);
                for output in body.outputs.iter().filter(|o| o.call_id == call.id) {
                    let mut line = path.clone();
                    line.push(Node::new(&output.id, &output.id, &output.output_id));
                    paths.push(line)
                }
                if !body.outputs.iter().any(|o| o.call_id == call.id) {
                    paths.push(path)
                }
            }
            paths
        }
    }
}

impl FunctionEditor {
    pub(super) fn flow_button(&self, narrow: bool, cx: &Context<Self>) -> Button {
        compact::header_button(compact::toggle(
            Button::new("timeline-flow"),
            self.view.connections,
        ))
        .icon(IconName::GitBranch)
        .tooltip(t!("timeline.flow_title"))
        .accessibility_label(t!("timeline.flow_title").into_owned())
        .when(!narrow, |b| b.label(t!("timeline.flow_title")))
        .on_click(cx.listener(|this, _, window, cx| {
            if this.allowed(window, cx) && !this.has_pointer_capture() {
                this.finish_number(cx);
                this.call_form = None;
                this.output_form = None;
                this.change_view(|v| v.connections = !v.connections, cx);
            }
        }))
    }

    pub(super) fn connections(
        &self,
        channels: &FunctionChannels,
        time: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut root = div()
            .id("function-flow")
            .test_support()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .overflow_y_scroll();
        let Some(host) = self.owner.upgrade() else {
            return root.into_any_element();
        };
        let state = host.read(cx);
        let e = &state.editor;
        let (Some(doc), Some(token), Some(document)) =
            (e.active_id(), e.inspection_context_token(), e.document())
        else {
            return root.into_any_element();
        };
        let revision = document.model_generation();
        let inspected = e.active_inspection().and_then(|s| s.object());
        if let Some(o) = &inspected {
            root = root.children(crate::panels::properties::functions::trace_panel(
                state,
                self.owner.clone(),
                o,
                true,
            ));
        }
        if let FunctionChannels::Definition(v) = channels {
            let (view, at) = calls::PortView::definition(v);
            let model = document.skeletal_document();
            let address = calls::Address {
                parameter_source: None,
                document: doc,
                target: token,
                revision: model.content_id(),
                view,
                at,
            };
            root = root.children(self.flow_wiring(&model, address, cx));
        }
        let paths = project(e, channels, time);
        if paths.is_empty() {
            return root
                .child(t!("timeline.no_dependencies").into_owned())
                .into_any_element();
        }
        let expanded = self.view.expand_connections;
        if paths.len() > 1 {
            root = root.child(
                div().child(
                    compact::header_button(Button::new("flow-expand"))
                        .label(format!(
                            "{} · {}",
                            if expanded {
                                t!("timeline.flow_less")
                            } else {
                                t!("timeline.flow_all")
                            },
                            paths.len()
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.change_view(|v| v.expand_connections = !v.expand_connections, cx)
                        })),
                ),
            );
        }
        for (i, path) in paths.into_iter().enumerate() {
            if i > 0 && !expanded {
                break;
            }
            let mut line = div()
                .id(("flow-line", i))
                .flex()
                .items_center()
                .gap_1()
                .w_full()
                .flex_shrink_0()
                .overflow_x_scroll()
                .py_1();
            for (j, node) in path.into_iter().enumerate() {
                if j > 0 {
                    line = line.child(div().text_color(cx.theme().muted_foreground).child("→"))
                }
                let host = self.owner.clone();
                let active = node.object.is_some() && node.object == inspected;
                let id = SharedString::from(format!("flow-node-{}", node.key));
                let mut card = div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .flex_shrink_0()
                    .border_1()
                    .border_color(if active {
                        cx.theme().primary
                    } else {
                        cx.theme().border
                    })
                    .bg(cx.theme().primary.opacity(if active { 0.12 } else { 0.04 }));
                let text = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .id(id)
                    .test_support()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(node.label))
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child(node.detail),
                    )
                    .when_some(node.object, |d, object| {
                        d.cursor_pointer().on_click(move |_, w, cx| {
                            let _ = host.update(cx, |o, cx| {
                                if o.editor.inspection_context_token() != Some(token)
                                    || !o
                                        .editor
                                        .document()
                                        .is_some_and(|d| d.model_generation() == revision)
                                {
                                    return;
                                }
                                let result = o.inspect_panel_object(
                                    doc,
                                    &object,
                                    PanelKind::FunctionEditor,
                                    w,
                                    cx,
                                );
                                o.complete_edit(result, cx);
                            });
                        })
                    });
                card = card.child(text);
                if let Some(open) = node.open.filter(|open|!matches!((open,channels),(Open::Axis(id),FunctionChannels::Character(v)) if *id==v.context.axis.id)) {
                    let host = self.owner.clone();
                    let id = SharedString::from(format!("flow-open-{}", node.key));
                    let result = e.edit_target() == EditTarget::Result;
                    card = card.child(
                        Button::new(id)
                            .xsmall()
                            .ghost()
                            .label("↗")
                            .tooltip(t!("timeline.open_source"))
                            .disabled(result && !matches!(open, Open::Axis(_)))
                            .on_click(move |_, w, cx| {
                                let _ = host.update(cx, |o, cx| {
                                    if o.editor.inspection_context_token() != Some(token)
                                        || !o.prepare_property_inputs(doc, w, cx)
                                        || !o
                                            .editor
                                            .document()
                                            .is_some_and(|d| d.model_generation() == revision)
                                    {
                                        return;
                                    }
                                    let r = match &open {
                                        Open::Axis(id) => o.editor.follow_character_axis(doc, id),
                                        Open::Motion(id) => o.editor.enter_function(doc, id),
                                        Open::Call(id) => o.editor.open_definition_call(doc, id),
                                        Open::Mapped(id) => o.editor.enter_mapped_motion(doc, id),
                                    };
                                    o.complete_edit(r, cx);
                                });
                            }),
                    );
                }
                line = line.child(card);
            }
            root = root.child(line);
        }
        root.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Editor, K, TimelineProjection, motion};

    #[test]
    fn motion_connections_include_keyed_channels_alongside_calls() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("joy.zipzi");
        std::fs::write(
            &path,
            include_bytes!("../../../../../fixtures/function/controls/joy-v53.zipzi"),
        )
        .unwrap();
        let mut editor = Editor::new().unwrap();
        let task = editor
            .prepare_load(zipzi_editor_core::LoadRequest::Open(path))
            .unwrap()
            .unwrap();
        editor.finish_load(task.run()).unwrap();
        let empty = editor
            .create_timeline_motion(editor.active_id().unwrap())
            .unwrap();
        let doc = editor.document().unwrap();
        let model = doc.skeletal_document();
        let paths = |clip| {
            let projection = TimelineProjection::new(doc, clip).unwrap();
            motion(&editor, &model, &projection, 0.)
        };
        assert!(paths(&empty).is_empty());
        let blink = paths("54000000-0000-4000-8000-000000000003");
        assert_eq!(blink.len(), 2);
        assert!(blink.iter().all(|path| path.len() == 2));
        let idle = paths("440fc326-bb8d-4cb9-a885-becc3f56bca9");
        assert_eq!(idle.len(), 2);
        assert!(idle.iter().all(|path| path[1].key == "blink"));
        let happy = paths("30000000-0000-4000-8000-000000000099");
        assert_eq!(happy.len(), 3);
        assert_eq!(
            happy.iter().filter(|path| path[1].key == "blink").count(),
            2
        );
        assert!(happy.iter().any(|path| {
            path.len() == 2
                && path[1]
                    .object
                    .as_ref()
                    .is_some_and(|o| o.kind == K::Parameter)
        }));
    }
}
