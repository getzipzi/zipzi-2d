//! Compile a read-only overlay once per Clip request. Direct channels are
//! projected on the clip, nested writes are selected at the root exports.
use std::{collections::HashSet, sync::Arc};
use zipzi_contract::kernel_tasks::{ClipSelection, ClipSelectionItem, ClipSelectionMode};
use zipzi_core::{
    document::{MotionClip, MotionTrackTarget, MotionTrackView},
    function::{Arguments, FunctionDef, Samples, Target, TimelineTarget},
    skeleton::Channel,
    state::DocumentState,
    Status,
};

pub(crate) struct SelectedClip {
    pub clip: MotionClip,
    outputs: Vec<String>,
    pub excluded: HashSet<String>,
}

fn invalid(message: impl Into<String>) -> Status {
    Status::error("INVALID_SAMPLE_INPUT", message.into())
}

impl SelectedClip {
    pub fn new(doc: &DocumentState, id: &str, selection: &ClipSelection) -> Result<Self, Status> {
        let mut clip = doc.motion(id).ok_or_else(|| invalid(id))?.clone();
        let only = matches!(selection.mode, ClipSelectionMode::Only);
        let mut tracks = HashSet::new();
        let mut paths = Vec::new();
        for item in &selection.items {
            match item {
                ClipSelectionItem::Track { track } if tracks.insert(track.as_str()) => (),
                ClipSelectionItem::Call { instance, path }
                    if instance == id && !path.is_empty() =>
                {
                    paths.push(path.as_slice())
                }
                _ => return Err(invalid(format!("Duplicate or foreign clip item {item:?}"))),
            }
        }
        paths.sort();
        if paths.windows(2).any(|p| p[1].starts_with(p[0])) {
            return Err(invalid("Select a call or its descendant only once"));
        }
        let mut excluded = HashSet::new();
        let mut available = Vec::new();
        for t in clip.all_tracks() {
            let selected = tracks.remove(t.id());
            let supported = match t {
                MotionTrackView::Curve(c) => {
                    matches!(c.target, MotionTrackTarget::Parameter { .. })
                }
                MotionTrackView::Scalar(s) => matches!(s.channel, Channel::Bone(_)),
                MotionTrackView::Attachment(_) => true,
                _ => false,
            };
            if !supported && (selected || only) {
                return Err(invalid(format!("Unsupported clip channel {}", t.id())));
            }
            if supported && available.len() < 8 {
                available.push(t.id())
            }
            if selected != only {
                excluded.insert(t.id().to_owned());
            }
        }
        if !tracks.is_empty() {
            return Err(invalid(format!(
                "Unknown tracks {tracks:?}. Choose from {available:?}"
            )));
        }
        clip.tracks.retain(|t| !excluded.contains(&t.id));
        if let Some(rig) = &mut clip.skeletal {
            let data = Arc::make_mut(&mut rig.channels);
            data.scalars.retain(|t| !excluded.contains(&t.id));
            data.attachments.retain(|t| !excluded.contains(&t.id));
        }
        let mut outputs = Vec::new();
        let mut matched = HashSet::new();
        let mut choices = Vec::new();
        for app in doc.function_applications(id) {
            let program = doc.function_program().ok_or_else(|| invalid(id))?;
            let root = &program.instances()[id].function_id;
            let path = program.output_path(root, &app.output_id)?;
            let mut selected = false;
            // Only composite occurrences are selectable. The final step is
            // the producing leaf (e.g. a source curve), never another item.
            for n in 1..path.len() {
                let prefix = &path[..n];
                if choices.len() < 8 {
                    choices.push(prefix.to_vec())
                }
                if let Ok(i) = paths.binary_search(&prefix) {
                    matched.insert(i);
                    selected = true;
                }
            }
            let supported = matches!(
                &app.target,
                Target::Control { .. }
                    | Target::Timeline {
                        channel: TimelineTarget::Scalar {
                            channel: Channel::Bone(_),
                            ..
                        } | TimelineTarget::Attachment { .. }
                    }
            );
            if !supported && (only || selected) {
                return Err(invalid(format!("Unsupported application {}", app.id)));
            }
            if !paths.is_empty() {
                // A selected call cannot also feed an unselected computation.
                // A curve supplying the clock is an independent prerequisite.
                let mut owner = root.as_str();
                for step in &path {
                    let Some(FunctionDef::Composite(c)) = program.definition(owner) else {
                        return Err(invalid(step));
                    };
                    let call = c
                        .calls
                        .iter()
                        .find(|a| &a.id == step)
                        .ok_or_else(|| invalid(step))?;
                    for arg in call.arguments.values() {
                        if let zipzi_core::function::Argument::Output { call_id, .. } = arg {
                            let producer =
                                program.definition_at(owner, std::slice::from_ref(call_id))?;
                            if !matches!(program.definition(producer), Some(FunctionDef::Curve(_)))
                            {
                                return Err(invalid(format!(
                                    "Cannot isolate shared computation {call_id}"
                                )));
                            }
                        }
                    }
                    owner = &call.function_id;
                }
            }
            if selected == only {
                outputs.push(app.output_id.clone());
            } else {
                excluded.insert(app.id.clone());
            }
        }
        if matched.len() != paths.len() {
            return Err(invalid(format!(
                "Unknown or unmapped call. Choose from {choices:?}"
            )));
        }
        Ok(Self {
            clip,
            outputs,
            excluded,
        })
    }

    pub fn samples(&self, doc: &DocumentState, time: f32) -> Result<Samples, Status> {
        if self.outputs.is_empty() {
            return Ok(Samples::default());
        }
        let id = &self.clip.id;
        let source = doc.motion_source(id).ok_or_else(|| invalid(id))?;
        let inputs = Arguments::from([(source.time.id.clone(), time)]);
        doc.function_program()
            .ok_or_else(|| invalid(id))?
            .sample_outputs(
                &source.function_id,
                &inputs,
                &self.outputs.iter().map(String::as_str).collect::<Vec<_>>(),
            )
    }
}
