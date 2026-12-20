//! Connections are projected from real call ports and active applications.
//! Local edits use a checked draft. Explicit source jumps use the editor's return stack.
mod branches;
mod motion;
use super::*;
pub(super) use motion::MotionGraph;
use std::collections::{BTreeSet, HashSet};
use zipzi_core::{
    function::{Argument, CHARACTER_INSTANCE, Composite, FunctionDef},
    state::DocumentState,
};
use zipzi_editor_core::{
    EditTarget, FunctionChannels, ObjectKind as K, ObjectRef, PanelKind, ParameterTimeline,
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
// The two sides are adjacency lists, not pairs. One call can accept many
// inputs and write many targets without duplicating either side.
struct Branch {
    kind: Kind,
    inputs: Vec<Node>,
    node: Node,
    outputs: Vec<Node>,
}

enum Kind {
    Call(Option<motion::Clock>),
    Local,
    Shapes,
    Entry,
}

impl Branch {
    fn call(node: Node) -> Self {
        Self {
            kind: Kind::Call(None),
            inputs: vec![],
            node,
            outputs: vec![],
        }
    }

    fn key(&self) -> String {
        let kind = match self.kind {
            Kind::Call(_) => "call",
            Kind::Local => "local",
            Kind::Shapes => "shapes",
            Kind::Entry => "entry",
        };
        format!("{kind}:{}", self.node.key)
    }
}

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

fn character(model: &DocumentState, view: &ParameterTimeline) -> Vec<Branch> {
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
            let mut node = Node::new(call, label, "");
            if template.is_some() {
                node.open = Some(Open::Call(call.clone()))
            } else if mapped.is_some() {
                node.open = Some(Open::Mapped(call.clone()))
            }
            let mut read = inputs(body, call);
            if let Some(weight) = item.weight_source.as_ref().and_then(|s| s.path.first()) {
                read.extend(inputs(body, weight));
            }
            edges.push((
                read,
                item.parameter.clone(),
                node,
                item.before,
                item.after,
                detail,
            ));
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
    let mut branches: Vec<Branch> = vec![];
    let mut calls = HashMap::new();
    for (read, out, node, lo, hi, detail) in edges {
        if !before.contains(&out) && !read.iter().any(|k| after.contains(k)) {
            continue;
        }
        let index = *calls.entry(node.key.clone()).or_insert_with(|| {
            branches.push(Branch::call(node));
            branches.len() - 1
        });
        let branch = &mut branches[index];
        for from in read {
            if !branch.inputs.iter().any(|n| n.key == from) {
                branch.inputs.push(input(&from));
            }
        }
        branch.outputs.push(parameter(
            model,
            &out,
            format!("{detail}   ·   {} → {}", number(lo), number(hi)),
        ));
    }
    let mut shapes = HashMap::new();
    for binding in model.binding_order() {
        let Some(grid) = model.mesh_shape(binding) else {
            continue;
        };
        let Some(mesh) = model.binding(binding).and_then(|b| model.mesh(&b.mesh_id)) else {
            continue;
        };
        let sources: BTreeSet<_> = grid
            .call
            .arguments
            .values()
            .filter_map(Argument::input)
            .filter(|id| after.contains(*id))
            .collect();
        if sources.is_empty() {
            continue;
        }
        let index = *shapes.entry(sources.clone()).or_insert_with(|| {
            branches.push(Branch {
                kind: Kind::Shapes,
                inputs: sources.iter().map(|id| input(id)).collect(),
                node: Node::new(binding, t!("timeline.trace_shape").into_owned(), ""),
                outputs: vec![],
            });
            branches.len() - 1
        });
        branches[index]
            .outputs
            .push(Node::new(&mesh.id, &mesh.name, "").inspect(ObjectRef::new(K::Mesh, &mesh.id)));
    }
    if branches.is_empty() {
        branches.push(Branch::call(input(axis)));
    }
    // A parameter may be the result of one call and an input to the
    // next. Keep one primary address and scope each subsequent port.
    let mut seen = HashSet::new();
    for branch in &mut branches {
        let key = branch.key();
        for node in branch
            .inputs
            .iter_mut()
            .chain(&mut branch.outputs)
            .chain(std::iter::once(&mut branch.node))
        {
            if !seen.insert(node.key.clone()) {
                node.key = format!("{key}:{}", node.key);
            }
            if matches!(&node.open, Some(Open::Axis(id)) if id == axis) {
                node.open = None;
            }
        }
    }
    branches
}

fn expression(model: &DocumentState, id: &str) -> Vec<Branch> {
    use zipzi_core::document::{ExpressionBlend as Blend, ExpressionTarget};
    let Some(asset) = model.expression(id) else {
        return vec![];
    };
    let mut branches = vec![];
    let mut calls = HashMap::new();
    for row in &asset.entries {
        let mut target = match &row.target {
            ExpressionTarget::Resolved { parameter_id } => {
                parameter(model, parameter_id, String::new())
            }
            ExpressionTarget::Unresolved { runtime_id } => Node::new(
                &row.id,
                runtime_id,
                t!("timeline.source_missing").into_owned(),
            ),
            _ => Node::new(&row.id, t!("authoring.unconfigured").into_owned(), ""),
        };
        let op = match row.blend.unwrap_or(Blend::Add) {
            Blend::Add => "+",
            Blend::Multiply => "×",
            Blend::Overwrite => "=",
        };
        let entry = ObjectRef::new(K::ExpressionEntry, &row.id);
        if let Some(link) = model
            .expression_calls(id)
            .find(|l| l.outputs.contains_key(&row.id))
        {
            let index = *calls.entry(&link.id).or_insert_with(|| {
                let name = calls::motion_name(model, &link.function);
                branches.push(Branch::call(Node::new(&link.id, name, "")));
                branches.len() - 1
            });
            let port = &link.outputs[&row.id];
            let label = model
                .function_catalog()
                .get(&link.function)
                .and_then(|f| f.output_names.get(port))
                .unwrap_or(port);
            target.detail = format!("{op} {label}  {}", target.detail);
            branches[index].outputs.push(target.inspect(entry));
        } else {
            let value = if model.expression_curve(id, &row.id).is_some() {
                "ƒ(t)".into()
            } else {
                number(row.value)
            };
            branches.push(Branch {
                kind: Kind::Entry,
                inputs: vec![],
                node: Node::new(
                    &row.id,
                    t!("timeline.flow_driver").into_owned(),
                    format!("{op} {value}"),
                )
                .inspect(entry),
                outputs: vec![target],
            });
        }
    }
    branches
}

fn definition(model: &DocumentState, v: &zipzi_editor_core::DefinitionView) -> Vec<Branch> {
    let Some(program) = model.function_program() else {
        return vec![];
    };
    let Some(FunctionDef::Composite(body)) = program.definition(&v.definition) else {
        return vec![];
    };
    let template = model.function_catalog().get(&v.definition);
    let mut branches = vec![];
    for (i, call) in body.calls.iter().enumerate() {
        let (name, open) = match program.definition(&call.function_id) {
            Some(FunctionDef::Composite(_)) => (
                calls::motion_name(model, &call.function_id),
                Some(Open::Call(call.id.clone())),
            ),
            Some(FunctionDef::ScalarOp(op)) => (scalar::label(*op), None),
            _ => (t!("timeline.flow_mapping").into_owned(), None),
        };
        let mut node = Node::new(&call.id, format!("#{} {name}", i + 1), "");
        node.open = open;
        let mut branch = Branch::call(node);
        for (port, arg) in &call.arguments {
            let source = match arg {
                Argument::Constant { value, .. } => number(*value),
                Argument::Input(id) => {
                    let name = body
                        .inputs
                        .iter()
                        .find(|a| a.id == *id)
                        .map_or(id, |a| &a.name);
                    format!("{name}  {}", number(v.values[id]))
                }
                Argument::Output { call_id, output_id } => {
                    let Some(index) = body.calls.iter().position(|c| c.id == *call_id) else {
                        continue;
                    };
                    let name = model
                        .function_catalog()
                        .get(&body.calls[index].function_id)
                        .and_then(|f| f.output_names.get(output_id))
                        .unwrap_or(output_id);
                    format!("#{} · {name}", index + 1)
                }
            };
            branch
                .inputs
                .push(Node::new(format!("{}-{port}", call.id), source, port));
        }
        for output in body.outputs.iter().filter(|o| o.call_id == call.id) {
            let name = template
                .and_then(|f| f.output_names.get(&output.id))
                .unwrap_or(&output.id);
            branch
                .outputs
                .push(Node::new(&output.id, name, &output.output_id));
        }
        branches.push(branch);
    }
    branches
}

struct Actions {
    host: WeakEntity<EditorView>,
    doc: DocumentId,
    token: zipzi_editor_core::InspectionContextToken,
    revision: u64,
    result: bool,
}

impl Actions {
    fn inspect(&self, object: ObjectRef) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
        let Self {
            doc,
            token,
            revision,
            ..
        } = *self;
        let host = self.host.clone();
        move |_, w, cx| {
            let _ = host.update(cx, |o, cx| {
                if o.editor.inspection_context_token() != Some(token)
                    || !o
                        .editor
                        .document()
                        .is_some_and(|d| d.model_generation() == revision)
                {
                    return;
                }
                let result = o.inspect_panel_object(doc, &object, PanelKind::FunctionEditor, w, cx);
                o.complete_edit(result, cx);
            });
        }
    }

    fn open(&self, key: &str, open: Open) -> Button {
        let Self {
            doc,
            token,
            revision,
            result,
            ..
        } = *self;
        let host = self.host.clone();
        Button::new(SharedString::from(format!("flow-open-{key}")))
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
            })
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
        &mut self,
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
        let model = document.skeletal_document();
        if let FunctionChannels::Definition(v) = channels {
            let (view, at) = calls::PortView::definition(v);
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
        let actions = Actions {
            host: self.owner.clone(),
            doc,
            token,
            revision,
            result: e.edit_target() == EditTarget::Result,
        };
        let projected;
        let (branches, source, motion) = match channels {
            FunctionChannels::Motion(p) => {
                if self
                    .motion_graph
                    .as_ref()
                    .is_none_or(|g| !g.matches(&model, p))
                {
                    self.motion_graph = Some(MotionGraph::new(&model, p));
                }
                let at = time.min(p.duration as f32);
                let frame = Node::new(
                    &p.clip_id,
                    format!(
                        "{} {}",
                        axis::frame_label(at, p.fps),
                        t!("timeline.frames_label")
                    ),
                    "",
                )
                .inspect(ObjectRef::new(K::Motion, &p.clip_id));
                (
                    &self.motion_graph.as_ref().unwrap().branches,
                    Some(frame),
                    Some((p.as_ref(), at)),
                )
            }
            FunctionChannels::Character(v) => {
                projected = character(&model, v);
                (&projected, None, None)
            }
            FunctionChannels::Expression(id) => {
                projected = expression(&model, id);
                let source = Node::new(id, t!("editor.expressions").into_owned(), "")
                    .inspect(ObjectRef::new(K::Expression, id));
                (&projected, Some(source), None)
            }
            FunctionChannels::Definition(v) => {
                projected = definition(&model, v);
                (&projected, None, None)
            }
        };
        let graph = branches::Graph {
            branches,
            source,
            motion,
            inspected: inspected.as_ref(),
            actions,
        };
        root.child(self.connection_graph(graph, &model, cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{K, MotionGraph, TimelineProjection};
    use zipzi_editor_core::Editor;

    #[test]
    fn motion_connections_sample_sequence_and_attachment_at_local_time() -> anyhow::Result<()> {
        use zipzi_core::function::{FunctionArgument, FunctionEdit, FunctionValue};
        use zipzi_editor_core::{AnimationPreviewMode, Document};

        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/spine_compat/dating/sequence.json");
        let (doc, _) = Document::import_spine(&path)?;
        let mut editor = Editor::from_document(doc);
        let id = editor.active_id().unwrap();
        let parent = editor.create_timeline_motion(id)?;
        editor.set_animation_preview_mode(id, AnimationPreviewMode::Editing)?;
        let doc = editor.document().unwrap();
        let model = doc.skeletal_document();
        let owner = model.motion_source(&parent).unwrap();
        let mut edits = vec![];
        for (call, source) in [("tiles", "seq"), ("visibility", "hide"), ("unbound", "seq")] {
            let clip = &model.skeletal_motion_by_name(source).unwrap().id;
            let child = model.motion_source(clip).unwrap();
            edits.push(FunctionEdit::AddCall {
                owner: owner.function_id.clone(),
                id: call.into(),
                function: child.function_id.clone(),
                arguments: vec![FunctionArgument {
                    port: child.time.id.clone(),
                    value: FunctionValue::Input {
                        input: owner.time.id.clone(),
                    },
                }],
            });
            if call != "unbound" {
                edits.push(FunctionEdit::ApplyPreset {
                    owner: owner.function_id.clone(),
                    call: call.into(),
                    source_instance: Some(clip.clone()),
                    presets: None,
                });
            }
        }
        let plan = doc.plan_functions(edits)?;
        editor.execute_function(id, &plan)?;
        let doc = editor.document().unwrap();
        let model = doc.skeletal_document();
        let p = TimelineProjection::new(doc, &parent)?;
        let graph = MotionGraph::new(&model, &p);
        assert_eq!(graph.branches.len(), 3);
        let branches = &graph.branches;
        assert_eq!(branches[0].node.label, branches[2].node.label);
        assert_ne!(branches[0].key(), branches[2].key());
        assert!(branches[2].outputs.is_empty());
        assert_eq!(
            branches[0].outputs[0].object.as_ref().unwrap().kind,
            K::Mesh
        );
        assert_eq!(
            branches[1].outputs[0].object.as_ref().unwrap().kind,
            K::Slot
        );
        for (time, expected) in [(0., ["#0", "tile"]), (0.5, ["#1", "∅"])] {
            let samples = model.sample_motion_calls(&parent, time).unwrap();
            assert_eq!(samples.len(), 2);
            for (branch, expected) in branches.iter().zip(expected) {
                let (app, sample) = samples
                    .iter()
                    .find(|(a, _)| a.id == branch.outputs[0].key)
                    .unwrap();
                assert_eq!(
                    super::motion::readout(&model, app, sample).as_deref(),
                    Some(expected)
                );
            }
        }
        Ok(())
    }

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
        let graph = |clip| {
            let projection = TimelineProjection::new(doc, clip).unwrap();
            MotionGraph::new(&model, &projection).branches
        };
        assert!(graph(&empty).is_empty());
        let blink = graph("54000000-0000-4000-8000-000000000003");
        assert_eq!(blink.len(), 1);
        assert!(matches!(blink[0].kind, super::Kind::Local));
        assert_eq!(blink[0].outputs.len(), 2);
        let idle = graph("440fc326-bb8d-4cb9-a885-becc3f56bca9");
        assert_eq!(idle.len(), 1);
        assert_eq!(idle[0].node.key, "blink");
        assert_eq!(idle[0].outputs.len(), 2);
        let happy = graph("30000000-0000-4000-8000-000000000099");
        assert_eq!(happy.len(), 2);
        assert_eq!(happy[0].node.key, "blink");
        assert_eq!(happy[0].outputs.len(), 2);
        assert_ne!(happy[0].outputs[0].key, happy[0].outputs[1].key);
        assert!(matches!(happy[1].kind, super::Kind::Local));
        assert_eq!(happy[1].outputs.len(), 1);
        assert!(
            happy[1].outputs[0]
                .object
                .as_ref()
                .is_some_and(|o| o.kind == K::Parameter)
        );
    }
}
