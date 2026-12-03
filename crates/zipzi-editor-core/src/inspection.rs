//! Property sources are resolved from an explicit editing context. Modeling
//! object navigation and Animation resource/channel selection do not overwrite
//! one another; all references retain their document and stable object IDs.
use crate::{
    DocumentId, EditingContext, EditingContextToken, Editor, ObjectKind, ObjectRef, TimelineKeyRef,
    TimelineRowId,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InspectionSource {
    Modeling {
        object: Option<ObjectRef>,
        primary: Option<ObjectRef>,
    },
    Animation {
        object: Option<ObjectRef>,
        motion: Option<String>,
        expression: Option<String>,
        channels: Vec<TimelineRowId>,
        keys: Vec<TimelineKeyRef>,
        events: Vec<String>,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inspection {
    pub document: DocumentId,
    pub context: EditingContext,
    pub token: EditingContextToken,
    pub source: InspectionSource,
}
impl Inspection {
    pub fn object(&self) -> Option<ObjectRef> {
        match &self.source {
            InspectionSource::Modeling { object, .. } => object.clone(),
            InspectionSource::Animation {
                object,
                motion,
                expression,
                ..
            } => object.clone().or_else(|| {
                motion
                    .as_ref()
                    .map(|id| ObjectRef::new(ObjectKind::Motion, id))
                    .or_else(|| {
                        expression
                            .as_ref()
                            .map(|id| ObjectRef::new(ObjectKind::Expression, id))
                    })
            }),
        }
    }
}
/// Inspector identity survives saves and transient editing barriers, but not
/// document/context switches (including a switch away and back between frames).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InspectionContextToken {
    document: DocumentId,
    generation: u64,
}
impl Editor {
    pub fn inspection_context_token(&self) -> Option<InspectionContextToken> {
        Some(InspectionContextToken {
            document: self.active_id()?,
            generation: self.inspection_generation,
        })
    }

    pub fn inspection(&self, context: EditingContext) -> Option<Inspection> {
        let document = self.document()?;
        let token = self.editing_context_token()?;
        let source = match context {
            EditingContext::Modeling => InspectionSource::Modeling {
                object: document.context().inspected.clone(),
                primary: document.context().selection.clone(),
            },
            EditingContext::Animation => {
                let animation = self.animation()?;
                let timeline = self.timeline_view();
                InspectionSource::Animation {
                    object: animation.inspected.clone(),
                    motion: animation
                        .motion
                        .as_ref()
                        .map(|motion| motion.clip_id.clone()),
                    expression: animation.preview_expression().map(str::to_owned),
                    channels: timeline
                        .map(|view| view.channels.iter().cloned().collect())
                        .unwrap_or_default(),
                    keys: timeline
                        .map(|view| view.keys.iter().cloned().collect())
                        .unwrap_or_default(),
                    events: timeline
                        .map(|view| view.events.iter().cloned().collect())
                        .unwrap_or_default(),
                }
            }
        };
        Some(Inspection {
            document: token.document,
            context,
            token,
            source,
        })
    }
    /// Timeline highlights never change the objects used by canvas handles or commands.
    pub fn timeline_highlighted_objects(&self) -> std::collections::BTreeSet<ObjectRef> {
        if self.editing_context() != Some(EditingContext::Animation)
            || self.animation().is_none_or(|a| a.inspected.is_some())
        {
            return Default::default();
        }
        let (Some(view), Some(projection)) = (self.timeline_view(), self.timeline_projection())
        else {
            return Default::default();
        };
        view.keys
            .iter()
            .filter_map(|key| projection.tracks.get(&key.track_id)?.channel.object())
            .collect()
    }

    pub fn workspace_selection(&self) -> &[ObjectRef] {
        if self.editing_context() == Some(EditingContext::Animation) {
            self.animation()
                .map_or(&[], |a| a.selected_objects.as_slice())
        } else {
            self.document()
                .map_or(&[], |d| d.context().selections.as_slice())
        }
    }

    pub fn select_workspace_objects(
        &mut self,
        document: DocumentId,
        objects: Vec<ObjectRef>,
    ) -> anyhow::Result<()> {
        if self.editing_context() == Some(EditingContext::Modeling) {
            return self.execute_for(document, crate::EditorCommand::SelectObjects(objects));
        }
        self.ensure_animation_target(document)?;
        let index = self.document().unwrap().object_index();
        anyhow::ensure!(
            objects.iter().all(|r| index.get(r).is_some()),
            "Object no longer exists"
        );
        self.cancel_animation_weight_stroke();
        let session = self.active_session_mut().unwrap();
        session.animation.playback.inspected_field = None;
        let tools = &mut session.animation.weight_tools;
        if session.animation.playback.canvas_tool == crate::AnimationCanvasTool::Weights {
            if let Some(object) = objects.last() {
                if object.kind == ObjectKind::Bone
                    && let Some(mesh) = tools.animation_weight_mesh.clone()
                {
                    anyhow::ensure!(
                        tools.pick_weight_bone(&session.document, &object.id, true),
                        "Choose a bone in the target mesh's Part"
                    );
                    session.animation.playback.selected_objects =
                        vec![mesh.clone(), object.clone()];
                    session.animation.playback.inspected = Some(mesh);
                    return Ok(());
                }
                if object.kind == ObjectKind::Mesh {
                    tools.animation_weight_mesh = Some(object.clone());
                }
            }
        }
        let playback = &mut session.animation.playback;
        playback.inspected = objects.last().cloned();
        playback.selected_objects = objects;
        Ok(())
    }

    pub fn inspect_timeline_selection(&mut self, document: DocumentId) -> anyhow::Result<()> {
        self.ensure_animation_target(document)?;
        self.active_session_mut()
            .unwrap()
            .animation
            .playback
            .inspected_field = None;
        self.active_session_mut()
            .unwrap()
            .animation
            .playback
            .inspected = None;
        Ok(())
    }
    pub fn inspect_animation_resource(
        &mut self,
        document: DocumentId,
        object: ObjectRef,
    ) -> anyhow::Result<()> {
        self.ensure_animation_target(document)?;
        anyhow::ensure!(
            self.document()
                .unwrap()
                .object_index()
                .get(&object)
                .is_some(),
            "Object no longer exists"
        );
        self.cancel_timeline_edit();
        self.active_session_mut()
            .unwrap()
            .animation
            .playback
            .inspected_field = None;
        self.active_session_mut()
            .unwrap()
            .animation
            .playback
            .inspected = Some(object);
        Ok(())
    }
    pub fn inspect_timeline_row(
        &mut self,
        document: DocumentId,
        row: &TimelineRowId,
    ) -> anyhow::Result<()> {
        self.ensure_animation_target(document)?;
        let projection = self
            .timeline_projection()
            .ok_or_else(|| anyhow::anyhow!("Select a motion"))?;
        let channel = projection
            .rows
            .iter()
            .find(|r| &r.id == row)
            .and_then(|r| r.channel.clone());
        let object = match row {
            TimelineRowId::Object(object) => Some(object.clone()),
            _ => channel.as_ref().and_then(|c| c.object()),
        };
        if let Some(object) = object {
            if object.kind == ObjectKind::Parameter {
                self.inspect_animation_resource(document, object)?;
            } else {
                self.select_workspace_objects(document, vec![object])?;
            }
            self.active_session_mut()
                .unwrap()
                .animation
                .playback
                .inspected_field = channel;
        } else {
            self.inspect_timeline_selection(document)?;
        }
        Ok(())
    }
    pub fn locate_timeline_key(
        &mut self,
        document: DocumentId,
        key: &TimelineKeyRef,
    ) -> anyhow::Result<()> {
        self.ensure_animation_target(document)?;
        let p = self
            .timeline_projection()
            .ok_or_else(|| anyhow::anyhow!("Select a motion"))?;
        let time = p
            .key(key)
            .ok_or_else(|| anyhow::anyhow!("Missing key"))?
            .time;
        let channel = p.tracks[&key.track_id].channel.clone();
        self.seek_timeline(document, time as f32)?;
        let a = &mut self.active_session_mut().unwrap().animation.playback;
        if let Some(object) = channel.object().filter(|o| o.kind != ObjectKind::Parameter) {
            a.selected_objects = vec![object];
        }
        a.inspected = None;
        a.inspected_field = Some(channel);
        Ok(())
    }
    /// Generic inspection never invokes a resource's activation or playback action.
    pub fn inspect_authoring_object(
        &mut self,
        document: DocumentId,
        object: ObjectRef,
    ) -> anyhow::Result<()> {
        self.ensure_authoring_target(document, "Inspection")?;
        match self.editing_context() {
            Some(EditingContext::Modeling) => {
                self.execute_for(document, crate::EditorCommand::Navigate(object))
            }
            Some(EditingContext::Animation) => self.inspect_animation_resource(document, object),
            None => anyhow::bail!("Editing context changed"),
        }
    }
    pub fn active_inspection(&self) -> Option<Inspection> {
        self.inspection(self.editing_context()?)
    }
}
