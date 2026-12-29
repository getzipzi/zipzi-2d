//! The inspector lifecycle is shared by object and transient selection editors.
//! The adapter preserves each domain's existing preview/undo implementation.
use super::*;
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_editor_core::property::PropertyPreview;
use zipzi_editor_core::{
    PropertyEditToken, PropertyPatch, PropertyScope, TimelineCandidateIdentity,
};

#[derive(Clone, Debug)]
pub(crate) enum PreviewToken {
    Object(PropertyEditToken),
    Timeline {
        target: InspectorTarget,
        context: zipzi_editor_core::EditingContextToken,
        token: TimelineCandidateIdentity,
        field: PropertyKey,
    },
}
impl PreviewToken {
    pub(crate) fn retains_target(&self, editor: &Editor) -> bool {
        matches!(self, Self::Timeline { .. }) && self.owned(editor)
    }
    pub(crate) fn owned(&self, editor: &Editor) -> bool {
        match self {
            Self::Object(token) => editor.property_edit_owned(token),
            Self::Timeline {
                target,
                context,
                token,
                ..
            } => {
                editor.editing_context_token_valid(*context)
                    && editor.active_id() == Some(target.document)
                    && editor
                        .timeline_edit()
                        .is_some_and(|edit| edit.identity.edit == token.edit)
            }
        }
    }
    pub(crate) fn finish(&self, editor: &mut Editor) -> anyhow::Result<()> {
        anyhow::ensure!(self.owned(editor), "Property edit ended");
        match self {
            Self::Object(token) => editor.finish_property_edit(token),
            Self::Timeline { target, token, .. } => {
                editor.finish_timeline_edit(target.document, *token)
            }
        }
    }
    pub(crate) fn cancel(&self, editor: &mut Editor) {
        match self {
            Self::Object(token) => editor.cancel_property_edit(token),
            Self::Timeline { target, token, .. } => {
                editor.cancel_timeline_edit_for(target.document, *token);
            }
        }
    }
}
impl InspectorTarget {
    pub(crate) fn motion_object(&self) -> bool {
        matches!(self.subject, InspectorSubject::MotionObject { .. })
    }

    pub(crate) fn focused_motion_field(&self, editor: &Editor) -> Option<PropertyKey> {
        let channel = editor.animation()?.selection.inspected_field.as_ref()?;
        if channel.object().as_ref() != Some(&self.object) {
            return None;
        }
        match channel {
            zipzi_editor_core::TimelineChannelId::Property(StateProperty::MeshGeometry {
                ..
            }) => Some(timeline::MESH_X.key),
            _ => channel.property_key(),
        }
    }
    pub(crate) fn motion_key_channel(
        &self,
        editor: &Editor,
        key: PropertyKey,
    ) -> Option<zipzi_editor_core::TimelineChannelId> {
        if let Some(timeline::TimelineTarget::MeshDeform {
            mesh, key: None, ..
        }) = self.timeline()
        {
            return [timeline::MESH_X.key, timeline::MESH_Y.key]
                .contains(&key)
                .then(|| {
                    zipzi_editor_core::TimelineChannelId::Property(StateProperty::MeshGeometry {
                        mesh: mesh.clone(),
                    })
                });
        }
        self.motion_object()
            .then(|| editor.motion_field_channel(&self.object, key))
            .flatten()
    }
    fn motion_command(
        &self,
        editor: &Editor,
        changes: &PropertyValues,
    ) -> anyhow::Result<zipzi_editor_core::TimelineCommand> {
        let InspectorSubject::MotionObject {
            motion,
            source: MotionObjectSource::EditTime(time),
            ..
        } = &self.subject
        else {
            anyhow::bail!("The motion or edit time changed");
        };
        anyhow::ensure!(
            editor.motion_head_editable()
                && editor.animation().is_some_and(|animation| {
                    animation.edit_time.to_bits() == *time && animation.motion == *motion
                }),
            "The motion or edit time changed"
        );
        let (&key, value) = changes
            .first_key_value()
            .ok_or_else(|| anyhow::anyhow!("No property change"))?;
        if self.object.kind == ObjectKind::Slot
            && key == zipzi_editor_core::property::SLOT_PLACEHOLDER.key
        {
            let PropertyValue::Text(id) = value else {
                anyhow::bail!("Invalid slot placeholder value");
            };
            return Ok(zipzi_editor_core::TimelineCommand::WriteSlotAttachment {
                slot: self.object.id.clone(),
                placeholder_id: (!id.is_empty()).then(|| id.clone()),
            });
        }
        let id = editor
            .motion_field_channel(&self.object, key)
            .ok_or_else(|| anyhow::anyhow!("Model definition is read only in Animation"))?;
        let value = match value {
            PropertyValue::Bool(v) => f32::from(*v),
            _ => value
                .number()
                .ok_or_else(|| anyhow::anyhow!("Invalid motion value"))? as f32,
        };
        editor.selection_field_command(&id, Some(value))
    }
    pub(crate) fn sample_time(&self, editor: &Editor) -> Option<(u32, u64)> {
        let animation = editor.animation()?;
        if matches!(
            self.subject,
            InspectorSubject::MotionObject {
                source: MotionObjectSource::PresentedFrame,
                ..
            }
        ) {
            let (request, frame) = editor.presented_motion_sample()?;
            return Some((frame.time.to_bits(), request));
        }
        (self.motion_object()
            || matches!(
                self.timeline(),
                Some(
                    timeline::TimelineTarget::Channel { .. }
                        | timeline::TimelineTarget::MeshDeform { key: None, .. }
                )
            ))
        .then_some((animation.edit_time.to_bits(), 0))
    }
    pub(crate) fn has_object_details(&self) -> bool {
        self.timeline().is_none() && !self.is_parameter_mapping()
    }
    pub(crate) fn title(&self, editor: &Editor) -> Option<(String, SharedString, bool)> {
        let document = editor.document()?;
        let locked = document
            .ensure_editable(std::slice::from_ref(&self.object))
            .is_err();
        if let Some(selection) = self.timeline() {
            return Some((
                selection.title(editor).to_string(),
                t!("timeline.title").into(),
                locked,
            ));
        }
        Some((
            if self.is_parameter_mapping() {
                t!("physics.interaction_settings").into_owned()
            } else if let InspectorSubject::MotionObject { selection, .. } = &self.subject
                && selection.len() > 1
            {
                t!("timeline.selected_objects", count = selection.len()).into_owned()
            } else {
                document.object_index().name(&self.object).to_owned()
            },
            (provider(self.object.kind).type_name)(document, &self.object),
            locked,
        ))
    }

    pub(crate) fn definition(&self, editor: &Editor) -> FormDefinition {
        let mut form = self.object_definition(editor);
        if self.timeline().is_none() && !form.fields.is_empty() {
            add_display_color(&mut form, self.object.kind);
        }
        if self.object.kind == ObjectKind::Mesh
            && matches!(
                self.timeline(),
                Some(timeline::TimelineTarget::MeshDeform { key: None, .. })
            )
        {
            let mut model_fields = mesh::fields(None).fields;
            for field in &mut model_fields {
                field.binding.readonly = true;
                field.binding.keyframed = false;
            }
            form.fields.extend(model_fields);
        }
        // Object fields produce Object patches even when the inspector also
        // shows a stored or interpolated shape. Gate the two destinations
        // independently, keeping provider-specific restrictions in place.
        if self.has_separate_object_fields() {
            let setup = editor.property_write_allowed(&self.object, &PropertyScope::Object);
            let pose = editor.property_write_allowed(&self.object, &self.scope);
            for field in &mut form.fields {
                field.binding.readonly |= if field.binding.keyframed {
                    !pose
                } else {
                    !setup
                };
            }
        }
        if self.motion_object() {
            if self.object.kind == ObjectKind::Part {
                form.fields.insert(
                    0,
                    FieldSpec::new(
                        zipzi_editor_core::property::part::MOTION_OPACITY,
                        "timeline.part_opacity",
                        FieldEditor::Number,
                    )
                    .percent(),
                );
            }
            if self.object.kind == ObjectKind::Parameter {
                form.fields.insert(
                    0,
                    FieldSpec::new(
                        zipzi_editor_core::property::parameter::MOTION_VALUE,
                        "timeline.value",
                        FieldEditor::Number,
                    ),
                );
            }
            form.navigation = None;
            for field in &mut form.fields {
                field.binding.keyframed = false;
                if self.object.kind == ObjectKind::Slot
                    && field.binding.key == zipzi_editor_core::property::SLOT_PLACEHOLDER.key
                {
                    let locked = editor
                        .document()
                        .is_none_or(|d| d.object_state(&self.object).locked());
                    field.binding.readonly = !editor.motion_head_editable() || locked;
                } else if let Some(id) =
                    editor.motion_field_channel(&self.object, field.binding.key)
                {
                    field.binding = field.binding.timeline_preview();
                    field.binding.readonly = !editor.motion_head_editable()
                        || editor.selection_field_command(&id, None).is_err();
                } else {
                    field.binding.readonly = true;
                }
            }
        }
        form
    }

    fn object_definition(&self, editor: &Editor) -> FormDefinition {
        match &self.subject {
            InspectorSubject::CursorMapping => editor
                .document()
                .map(cursor_mapping::definition)
                .unwrap_or_default(),
            InspectorSubject::Timeline(target) => target.definition(editor),
            _ => provider(self.object.kind).definition(self, editor),
        }
    }

    pub(crate) fn values(&self, editor: &Editor) -> anyhow::Result<PropertyValues> {
        let definition = self.definition(editor);
        self.values_with_definition(editor, &definition)
    }

    pub(crate) fn values_with_definition(
        &self,
        editor: &Editor,
        definition: &FormDefinition,
    ) -> anyhow::Result<PropertyValues> {
        anyhow::ensure!(
            editor.active_id() == Some(self.document),
            "Document changed"
        );
        match self.timeline() {
            Some(target) => {
                let mut values = target.values(editor)?;
                if self.object.kind == ObjectKind::Mesh {
                    values.extend(editor.document().unwrap().property_values(&self.object)?);
                }
                Ok(values)
            }
            None if self.is_parameter_mapping() => {
                let doc = editor
                    .document()
                    .ok_or_else(|| anyhow::anyhow!("Document closed"))?;
                let mut values = doc.property_values(&self.object)?;
                values.retain(|key, _| cursor_mapping::MOTION_EFFECT_FIELDS.contains(key));
                values.extend(cursor_mapping::values(doc));
                Ok(values)
            }
            None => {
                let mut values = provider(self.object.kind).values(self, editor)?;
                if self.motion_object() {
                    if self.object.kind == ObjectKind::Slot
                        && let Some(placeholder) = editor.motion_slot_placeholder(&self.object.id)
                    {
                        values.insert(
                            zipzi_editor_core::property::SLOT_PLACEHOLDER.key,
                            PropertyValue::Text(placeholder.unwrap_or_default()),
                        );
                    }
                    for field in definition.fields().map(|field| field.binding) {
                        if let Some(id) = editor.motion_field_channel(&self.object, field.key)
                            && let Some(value) = editor.motion_field_value(&id)
                        {
                            values.insert(
                                field.key,
                                if field.value_type == PropertyType::Bool {
                                    PropertyValue::Bool(value != 0.)
                                } else {
                                    PropertyValue::Float(value)
                                },
                            );
                        }
                    }
                }
                Ok(values)
            }
        }
    }
    pub(crate) fn commit(&self, editor: &mut Editor, patch: PropertyPatch) -> anyhow::Result<()> {
        if self.motion_object() {
            let command = self.motion_command(editor, &patch.changes)?;
            return editor.execute_timeline(self.document, command);
        }
        if self.is_parameter_mapping() && !patch.is_motion_effect_mapping() {
            cursor_mapping::commit(editor, self.document, patch)
        } else if let Some(target) = self.timeline() {
            anyhow::ensure!(
                super::target(editor).as_ref() == Some(self),
                "Selection changed"
            );
            if let timeline::TimelineTarget::MeshDeform { mesh, .. } = target
                && let Some(PropertyValue::Text(vertex)) =
                    patch.changes.get(&timeline::MESH_VERTEX.key)
            {
                return editor.select_mesh_deform_vertex(self.document, mesh, vertex.parse()?);
            }
            if let timeline::TimelineTarget::MeshDeform { mesh, vertex, .. } = target
                && let Some(PropertyValue::Text(influence)) =
                    patch.changes.get(&timeline::MESH_INFLUENCE.key)
            {
                return editor.select_mesh_deform_influence(
                    self.document,
                    mesh,
                    *vertex,
                    influence.parse()?,
                );
            }
            let command = target.command(editor, &patch.changes)?;
            editor.execute_timeline(self.document, command)
        } else {
            let context = editor
                .editing_context_token()
                .ok_or_else(|| anyhow::anyhow!("Editing context changed"))?;
            let (object, patch) = field_target(&self.object, &self.scope, &patch);
            editor.commit_properties(context, object, patch)
        }
    }
    fn has_separate_object_fields(&self) -> bool {
        self.context == EditingContext::Modeling
            && matches!(self.subject, InspectorSubject::Object { .. })
            && matches!(
                self.object.kind,
                ObjectKind::Mesh
                    | ObjectKind::Bone
                    | ObjectKind::Deformer
                    | ObjectKind::Part
                    | ObjectKind::Glue
            )
            && self.scope != PropertyScope::Object
    }

    pub(crate) fn editable(&self, editor: &Editor) -> bool {
        if self.motion_object() || self.timeline().is_some() {
            if !editor.motion_head_editable() {
                return false;
            }
        } else if !(editor.property_write_allowed(&self.object, &self.scope)
            || (self.has_separate_object_fields()
                && editor.property_write_allowed(&self.object, &PropertyScope::Object)))
        {
            return false;
        }
        if self.motion_object() {
            return editor.motion_head_editable();
        }
        if self.is_parameter_mapping() {
            return editor.active_id() == Some(self.document)
                && editor.editing_context() == Some(self.context);
        }
        if let Some(timeline::TimelineTarget::MeshDeform { mesh, key, .. }) = self.timeline() {
            return (key.is_some() || editor.motion_head_editable())
                && editor.animation().is_some_and(|a| !a.playing)
                && editor.timeline_projection().is_some_and(|projection| {
                    projection
                        .channel(&zipzi_editor_core::TimelineChannelId::Property(
                            StateProperty::MeshGeometry { mesh: mesh.clone() },
                        ))
                        .is_some_and(|channel| channel.editable)
                });
        }
        if self.object.kind == ObjectKind::Deformer
            && editor
                .document()
                .is_some_and(|doc| deformer::requires_single_selection(doc, &self.object))
        {
            return false;
        }
        let setup_resource = editor.edit_target() == zipzi_editor_core::EditTarget::Setup
            && matches!(
                self.object.kind,
                ObjectKind::PhysicsGroup
                    | ObjectKind::Physics
                    | ObjectKind::Pose
                    | ObjectKind::PoseGroup
                    | ObjectKind::PoseEntry
                    | ObjectKind::PoseLink
            );
        (setup_resource || (provider(self.object.kind).editable_in)(self.context))
            && editor.document().is_some_and(|doc| {
                doc.authoring_capabilities(&self.object).is_ok_and(|c| {
                    c.state(zipzi_editor_core::AuthoringAction::Patch)
                        == zipzi_contract::authoring::CapabilityState::Available
                })
            })
            && (self.timeline().is_none()
                || editor.animation().is_some_and(|a| !a.playing)
                    && editor.timeline_projection().is_some_and(|p| p.editable))
    }
}
pub(crate) fn begin_edit(
    editor: &mut Editor,
    target: &InspectorTarget,
    spec: PropertySpec,
    patch: &PropertyPatch,
) -> anyhow::Result<PreviewToken> {
    let context = editor
        .editing_context_token()
        .ok_or_else(|| anyhow::anyhow!("Editing context changed"))?;
    anyhow::ensure!(
        patch.changes.contains_key(&spec.key),
        "Property edit target changed"
    );
    match (
        spec.preview,
        target.timeline().is_some() || target.motion_object(),
    ) {
        (Some(PropertyPreview::Timeline), true) => {
            anyhow::ensure!(
                super::target(editor).as_ref() == Some(target),
                "Selection changed"
            );
            let token = editor.begin_timeline_edit(target.document, "Edit motion property")?;
            Ok(PreviewToken::Timeline {
                target: target.clone(),
                context,
                token,
                field: spec.key,
            })
        }
        (Some(PropertyPreview::Object(_, _)), false) => {
            let (object, patch) = field_target(&target.object, &target.scope, patch);
            editor
                .begin_property_edit(context, object, &patch)
                .map(PreviewToken::Object)
        }
        _ => anyhow::bail!("This field does not support preview on this target"),
    }
}
pub(crate) fn update_edit(
    editor: &mut Editor,
    token: &PreviewToken,
    patch: &PropertyPatch,
) -> anyhow::Result<()> {
    anyhow::ensure!(token.owned(editor), "Property edit ended");
    match token {
        PreviewToken::Object(token) => {
            let (owner, patch) = field_target(&token.object, &patch.scope, patch);
            anyhow::ensure!(owner == token.object, "Property edit target changed");
            editor.update_property_edit(token, &patch)
        }
        PreviewToken::Timeline {
            target,
            token,
            field,
            ..
        } => {
            anyhow::ensure!(
                patch.changes.len() == 1 && patch.changes.contains_key(field),
                "Timeline property edit target changed"
            );
            let command = if let Some(selection) = target.timeline() {
                selection.command(editor, &patch.changes)?
            } else {
                target.motion_command(editor, &patch.changes)?
            };
            editor
                .update_timeline_edit(target.document, *token, command)
                .map(|_| ())
        }
    }
}

/// A form can include fields owned by another object, such as an attachment's slot.
/// Resolve its owner and strip the form-specific identity before applying the patch.
fn field_target(
    object: &ObjectRef,
    scope: &PropertyScope,
    patch: &zipzi_editor_core::PropertyPatch,
) -> (ObjectRef, zipzi_editor_core::PropertyPatch) {
    let key = patch
        .changes
        .keys()
        .next()
        .or_else(|| patch.expected.keys().next());
    let Some((key, id)) = key
        .filter(|key| {
            matches!(
                key.object_kind(),
                ObjectKind::MotionRegistration | ObjectKind::ExpressionEntry | ObjectKind::Slot
            )
        })
        .and_then(|key| key.entity_id().map(|id| (*key, id)))
    else {
        let mut patch = patch.clone();
        if matches!(scope, PropertyScope::Resource { .. }) {
            patch.scope = scope.clone();
        }
        return (object.clone(), patch);
    };
    let remap = |values: &PropertyValues| {
        values
            .iter()
            .filter(|(k, _)| {
                k.object_kind() == key.object_kind() && k.entity_id().as_deref() == Some(&id)
            })
            .map(|(k, v)| (PropertyKey::new(k.object_kind(), k.name()), v.clone()))
            .collect()
    };
    (
        ObjectRef::new(key.object_kind(), &id),
        zipzi_editor_core::PropertyPatch {
            scope: if key.object_kind() == ObjectKind::Slot {
                PropertyScope::Object
            } else {
                scope.clone()
            },
            expected: remap(&patch.expected),
            changes: remap(&patch.changes),
        },
    )
}
