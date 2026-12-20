//! The topology belongs to the document. Sampling a frame cannot add, drop
//! or reorder a branch, including outputs without a scalar timeline field.
use super::*;
use zipzi_core::{
    function::{Application, Domain, FunctionSample, SampleValue, StepTarget, Timeline},
    state::ContentId,
};

pub(in crate::panels::timeline) struct MotionGraph {
    revision: ContentId,
    clip: String,
    locale: String,
    pub(super) branches: Vec<Branch>,
}

pub(super) struct Clock {
    port: String,
    fps: f32,
    source: Argument,
}

impl MotionGraph {
    pub(super) fn matches(&self, model: &DocumentState, p: &TimelineProjection) -> bool {
        self.revision == model.content_id()
            && self.clip == p.clip_id
            && self.locale == &*rust_i18n::locale()
    }

    pub(super) fn new(model: &DocumentState, p: &TimelineProjection) -> Self {
        let mut graph = Self {
            revision: model.content_id(),
            clip: p.clip_id.clone(),
            locale: rust_i18n::locale().to_string(),
            branches: vec![],
        };
        if let Some(program) = model.function_program()
            && let Some(FunctionDef::Composite(body)) = program.definition(&p.context.definition)
        {
            // An export names the immediate producer. Traversing to the leaf
            // would conflate distinct uses of the same reusable definition.
            let exports: HashMap<_, _> = body
                .outputs
                .iter()
                .map(|o| (o.id.as_str(), o.call_id.as_str()))
                .collect();
            let mut by_call: HashMap<&str, Vec<Node>> = HashMap::new();
            for app in model.function_applications(&p.clip_id) {
                if let Some(&call) = exports.get(app.output_id.as_str()) {
                    by_call.entry(call).or_default().push(target(model, p, app));
                }
            }
            for call in &body.calls {
                let outputs = by_call.remove(call.id.as_str()).unwrap_or_default();
                let clock = match program.definition(&call.function_id) {
                    Some(FunctionDef::Composite(child)) => child.inputs.iter().find_map(|port| {
                        let Domain::Seconds { fps, .. } = port.domain else {
                            return None;
                        };
                        Some(Clock {
                            port: port.id.clone(),
                            fps,
                            source: call.arguments.get(&port.id)?.clone(),
                        })
                    }),
                    _ => None,
                };
                // An unconnected child is still navigable. Internal time
                // mappings and authored leaf curves aren't extra children.
                if outputs.is_empty() && clock.is_none() {
                    continue;
                }
                let mut node =
                    Node::new(&call.id, calls::motion_name(model, &call.function_id), "");
                if clock.is_some() {
                    node.open = Some(Open::Motion(call.id.clone()));
                } else if model.function_catalog().contains_key(&call.function_id) {
                    node.open = Some(Open::Call(call.id.clone()));
                }
                graph.branches.push(Branch {
                    kind: Kind::Call(clock),
                    inputs: vec![],
                    node,
                    outputs,
                });
            }
        }
        // Only authored channel rows belong here, never the full catalog
        // of properties available for adding a new track.
        let outputs: Vec<_> = p
            .rows
            .iter()
            .filter_map(|row| {
                let TimelineRowId::Channel(id) = &row.id else {
                    return None;
                };
                let ch = p.channel(id)?;
                let mut node = Node::new(format!("{id:?}"), &ch.name, "");
                node.object = id.object();
                Some(node)
            })
            .collect();
        if !outputs.is_empty() {
            graph.branches.push(Branch {
                node: Node::new("local", t!("timeline.flow_local").into_owned(), ""),
                kind: Kind::Local,
                inputs: vec![],
                outputs,
            });
        }
        graph
    }
}

impl Clock {
    pub(super) fn timing(
        &self,
        model: &DocumentState,
        p: &TimelineProjection,
        call: &String,
        inputs: &zipzi_core::function::Arguments,
        compact: bool,
    ) -> Option<String> {
        let args = model
            .function_program()?
            .arguments_at(&p.context.definition, inputs, std::slice::from_ref(call))
            .ok()?;
        let label = match self.source {
            Argument::Input(_) => t!("timeline.call_follow"),
            Argument::Constant { .. } => t!("timeline.fixed"),
            Argument::Output { .. } => t!("timeline.flow_timing"),
        };
        let frame = axis::frame_label(*args.get(&self.port)?, self.fps);
        let value = format!("{} {}", frame, t!("timeline.frames_label"));
        Some(if compact {
            value
        } else {
            format!("{label} · {value}")
        })
    }
}

fn target(model: &DocumentState, p: &TimelineProjection, app: &Application) -> Node {
    if let Some(ch) = p.call_output_channel(&app.target) {
        let mut node = Node::new(&app.id, &ch.name, "");
        node.object = ch.id.object();
        return node;
    }
    // Selection outputs have no scalar channel on the parent. Keep the
    // target address so they can still be inspected and sampled.
    if let Some(step) = app.target.selection() {
        let (name, kind) = match step {
            StepTarget::Sequence { mesh } | StepTarget::MeshOrder { mesh } => {
                (model.mesh(mesh).map(|m| &m.name), K::Mesh)
            }
            StepTarget::Attachment { slot } | StepTarget::SlotOrder { slot } => {
                (model.slot(slot).map(|s| &s.name), K::Slot)
            }
        };
        let field = match step {
            StepTarget::Sequence { .. } => t!("timeline.flow_sequence"),
            StepTarget::Attachment { .. } => t!("timeline.flow_attachment"),
            _ => t!("timeline.flow_order"),
        };
        let name = name.map_or(step.object(), String::as_str);
        return Node::new(&app.id, format!("{name} · {field}"), "")
            .inspect(ObjectRef::new(kind, step.object()));
    }
    Node::new(&app.id, &app.id, "")
}

pub(super) fn readout(
    model: &DocumentState,
    app: &Application,
    sample: &FunctionSample,
) -> Option<String> {
    match sample.value {
        SampleValue::Scalar { value, .. } => Some(number(value)),
        SampleValue::Inactive => Some(t!("timeline.source_inactive").into_owned()),
        SampleValue::Timeline { seconds } => {
            let FunctionDef::Timeline(body) =
                model.function_program()?.definition(&sample.definition)?
            else {
                return None;
            };
            match (app.target.selection()?, body) {
                (StepTarget::Sequence { mesh }, Timeline::Sequence(keys)) => {
                    let len = model.mesh_sequence(mesh)?.frames.len();
                    zipzi_core::curve::sequence_frame(len, keys, seconds).map(|i| format!("#{i}"))
                }
                (StepTarget::Attachment { slot }, Timeline::Attachment(keys)) => {
                    let i = keys.partition_point(|k| k.time <= seconds).checked_sub(1)?;
                    let Some(id) = &keys[i].placeholder_id else {
                        return Some("∅".into());
                    };
                    Some(
                        model
                            .slot(slot)?
                            .placeholders
                            .iter()
                            .find(|p| p.id == *id)
                            .map_or_else(|| id.clone(), |p| p.name.clone()),
                    )
                }
                _ => None,
            }
        }
        SampleValue::Shape => None,
    }
}
