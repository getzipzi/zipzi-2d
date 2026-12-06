//! Object-specific inspector definitions and providers. The panel and form engine
//! consume this interface without knowing parameter, scene or animation rules.
pub(crate) mod animation;
pub(crate) mod bone;
mod business;
pub(crate) mod constraint;
pub(crate) mod cursor_mapping;
pub(crate) mod deformer;
mod details;
mod document;
mod editing;
pub(crate) mod form;
mod mesh;
mod parameter;
pub(crate) mod physics;
mod scene;
mod scene_object;
pub(crate) mod timeline;
pub(crate) use editing::{PreviewToken, begin_edit, update_edit};
pub(crate) use timeline::details as selection_details;

use crate::t;
use gpui_kit::SharedString;
use zipzi_editor_core::{
    Document, DocumentId, EditingContext, Editor, ObjectKind, ObjectRef, PropertyKey, PropertySpec,
    PropertyType, PropertyValue, PropertyValues,
};

pub(crate) use animation::expression_info;
pub(crate) use details::{DetailKey, DetailRow, Details};
pub(crate) use scene::{constraint_details, constraint_kind_label, part_name};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum InspectorSubject {
    Object {
        registration: Option<zipzi_editor_core::MotionSelection>,
    },
    MotionObject {
        motion: Option<zipzi_editor_core::MotionSelection>,
        source: MotionObjectSource,
        selection: Vec<ObjectRef>,
    },
    Timeline(timeline::TimelineTarget),
    PhysicsGroup,
    CursorMapping,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum MotionObjectSource {
    EditTime(u32),
    PresentedFrame,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct InspectorTarget {
    pub document: DocumentId,
    pub context: EditingContext,
    pub object: ObjectRef,
    pub scope: zipzi_editor_core::PropertyScope,
    pub subject: InspectorSubject,
}

impl InspectorTarget {
    pub(crate) fn is_parameter_mapping(&self) -> bool {
        matches!(self.subject, InspectorSubject::CursorMapping)
    }

    pub(crate) fn timeline(&self) -> Option<&timeline::TimelineTarget> {
        match &self.subject {
            InspectorSubject::Timeline(target) => Some(target),
            _ => None,
        }
    }

    pub(crate) fn motion(&self) -> Option<&zipzi_editor_core::MotionSelection> {
        match &self.subject {
            InspectorSubject::Object { registration } => registration.as_ref(),
            InspectorSubject::MotionObject { motion, .. } => motion.as_ref(),
            _ => None,
        }
    }

    /// Resource revisions validate edits; they do not identify the widgets.
    pub(crate) fn same_resource(&self, other: &Self) -> bool {
        matches!(
            self.scope,
            zipzi_editor_core::PropertyScope::Resource { .. }
        ) && matches!(
            other.scope,
            zipzi_editor_core::PropertyScope::Resource { .. }
        ) && self.document == other.document
            && self.context == other.context
            && self.object == other.object
            && self.subject == other.subject
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Choice {
    pub label: SharedString,
    pub value: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldEditor {
    Text,
    BoneIcon,
    BoneInheritance,
    Select,
    Toggle,
    Number,
    OptionalNumber,
    Color,
    References,
}

#[derive(Clone, Copy)]
pub(crate) struct FieldSpec {
    pub binding: PropertySpec,
    pub label: &'static str,
    pub editor: FieldEditor,
    pub searchable: bool,
    pub choices: Option<fn(&Document) -> Vec<Choice>>,
    pub scale: f64,
    bounds: Option<fn(&PropertyValues, PropertyKey) -> (f64, f64)>,
    pub live_text: bool,
    pub drag_distance: Option<f64>,
    pub section: Option<&'static str>,
    pub reset_color: Option<u32>,
}
impl FieldSpec {
    fn new(binding: PropertySpec, label: &'static str, editor: FieldEditor) -> Self {
        assert!(matches!(
            (editor, binding.value_type),
            (
                FieldEditor::Text
                    | FieldEditor::Select
                    | FieldEditor::BoneInheritance
                    | FieldEditor::BoneIcon,
                PropertyType::Text
            ) | (FieldEditor::Toggle, PropertyType::Bool)
                | (
                    FieldEditor::Number,
                    PropertyType::Integer | PropertyType::Float | PropertyType::Double
                )
                | (FieldEditor::OptionalNumber, PropertyType::OptionalFloat)
                | (
                    FieldEditor::Color,
                    PropertyType::Color | PropertyType::DisplayColor
                )
                | (FieldEditor::References, PropertyType::References)
        ));
        if editor == FieldEditor::Color {
            assert!(
                binding.preview.is_some(),
                "Color controls require a preview strategy"
            );
        }
        Self {
            binding,
            label,
            editor,
            searchable: false,
            choices: None,
            bounds: None,
            live_text: false,
            drag_distance: None,
            section: None,
            reset_color: None,
            scale: 1.,
        }
    }

    fn with_live_text(mut self) -> Self {
        assert!(
            self.binding.preview.is_some(),
            "Live text requires a preview strategy"
        );
        self.live_text = true;
        self
    }

    fn choices(mut self, searchable: bool, choices: fn(&Document) -> Vec<Choice>) -> Self {
        assert!(matches!(
            self.editor,
            FieldEditor::Select | FieldEditor::References
        ));
        self.searchable = searchable;
        self.choices = Some(choices);
        self
    }

    fn percent(mut self) -> Self {
        self.scale = 100.;
        self
    }

    fn reset_color(mut self, color: u32) -> Self {
        assert_eq!(self.editor, FieldEditor::Color);
        self.reset_color = Some(color);
        self
    }

    fn bounds(mut self, bounds: fn(&PropertyValues, PropertyKey) -> (f64, f64)) -> Self {
        self.bounds = Some(bounds);
        self
    }

    pub fn number_bounds(&self, values: &PropertyValues) -> (f64, f64) {
        self.bounds
            .map_or((self.binding.min, self.binding.max), |bounds| {
                bounds(values, self.binding.key)
            })
    }
}

#[derive(Clone, Default)]
pub(crate) struct FormDefinition {
    pub fields: Vec<FieldSpec>,
    pub navigation: Option<NavigationSpec>,
}

/// Selection changes supplied by a provider, separate from authored properties.
#[derive(Clone)]
pub(crate) struct NavigationSpec {
    pub label: &'static str,
    pub choices: Vec<Choice>,
    pub select: fn(&mut Editor, &InspectorTarget, &str) -> anyhow::Result<()>,
}
impl FormDefinition {
    pub(crate) fn same_controls(&self, other: &Self) -> bool {
        self.fields.len() == other.fields.len()
            && self.fields.iter().zip(&other.fields).all(|(a, b)| {
                // Choices and bounds are read again when rendering. Sections
                // and navigation belong to the row projection, not the widgets.
                a.binding == b.binding
                    && a.editor == b.editor
                    && a.label == b.label
                    && a.searchable == b.searchable
                    && a.scale == b.scale
                    && a.live_text == b.live_text
                    && a.drag_distance == b.drag_distance
                    && a.reset_color == b.reset_color
            })
    }

    fn new(fields: &[(PropertySpec, &'static str, FieldEditor)]) -> Self {
        Self {
            fields: fields
                .iter()
                .map(|&(binding, label, editor)| FieldSpec::new(binding, label, editor))
                .collect(),
            navigation: None,
        }
    }
    pub fn fields(&self) -> impl Iterator<Item = &FieldSpec> {
        self.fields.iter()
    }
    pub fn field(&self, id: PropertyKey) -> Option<FieldSpec> {
        self.fields().find(|spec| spec.binding.key == id).copied()
    }
}

pub(crate) struct InspectorAdapter {
    fields: fn(ObjectKind) -> FormDefinition,
    resolve_fields: Option<fn(&InspectorTarget, &Editor) -> FormDefinition>,
    resolve_values: Option<fn(&InspectorTarget, &Editor) -> anyhow::Result<PropertyValues>>,
    pub choices: fn(&Document, &ObjectRef, PropertyKey) -> Option<Vec<Choice>>,
    pub type_name: fn(&Document, &ObjectRef) -> SharedString,
    pub editable_in: fn(EditingContext) -> bool,
    pub show_readonly: fn(&str) -> bool,
    pub rows: InspectorRows,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum InspectorRows {
    Binding,
    Business,
    Constraint,
    Deformer,
    Expression,
    Glue,
    MotionDetails,
    Skin,
    Slot,
    Texture,
    Fields,
}

impl InspectorRows {
    pub(crate) fn uses_model_revision(self) -> bool {
        matches!(
            self,
            Self::Binding | Self::Deformer | Self::Skin | Self::Slot
        )
    }
}

impl InspectorAdapter {
    const DEFAULT: Self = Self {
        fields: |_| FormDefinition::default(),
        resolve_fields: None,
        resolve_values: None,
        choices: |_, _, _| None,
        type_name,
        editable_in: |context| context == EditingContext::Modeling,
        show_readonly: |_| true,
        rows: InspectorRows::Fields,
    };

    const fn with_rows(mut self, rows: InspectorRows) -> Self {
        self.rows = rows;
        self
    }

    fn definition(&self, target: &InspectorTarget, editor: &Editor) -> FormDefinition {
        self.resolve_fields.map_or_else(
            || (self.fields)(target.object.kind),
            |fields| fields(target, editor),
        )
    }

    fn values(&self, target: &InspectorTarget, editor: &Editor) -> anyhow::Result<PropertyValues> {
        if let Some(values) = self.resolve_values {
            values(target, editor)
        } else {
            let document = editor
                .document()
                .ok_or_else(|| anyhow::anyhow!("Document closed"))?;
            editor
                .canvas_pose_properties(&target.object)
                .unwrap_or_else(|| document.property_values(&target.object))
        }
    }
}

fn type_name(_: &Document, object: &ObjectRef) -> SharedString {
    let key = format!("properties.type_{:?}", object.kind);
    t!(&key).into()
}

pub(crate) fn provider(kind: ObjectKind) -> &'static InspectorAdapter {
    use InspectorRows as R;
    match kind {
        ObjectKind::Mesh => &const { mesh::ADAPTER.with_rows(R::Binding) },
        ObjectKind::Part => &const { scene::PART_ADAPTER.with_rows(R::Binding) },
        ObjectKind::RigConstraint => &const { constraint::ADAPTER.with_rows(R::Constraint) },
        ObjectKind::Parameter => &parameter::PARAMETER,
        ObjectKind::ParameterGroup => &parameter::GROUP,
        ObjectKind::Motion | ObjectKind::MotionGroup | ObjectKind::MotionRegistration => {
            &animation::PROVIDER
        }
        ObjectKind::Expression | ObjectKind::ExpressionEntry => {
            &const { animation::PROVIDER.with_rows(R::Expression) }
        }
        ObjectKind::PhysicsGroup => &physics::PROVIDER,
        ObjectKind::Physics
        | ObjectKind::Pose
        | ObjectKind::PoseGroup
        | ObjectKind::PoseEntry
        | ObjectKind::PoseLink => &const { business::PROVIDER.with_rows(R::Business) },
        ObjectKind::Document => &document::PROVIDER,
        ObjectKind::Deformer => &const { deformer::PROVIDER.with_rows(R::Deformer) },
        ObjectKind::Bone => &bone::PROVIDER,
        ObjectKind::MeshBinding
        | ObjectKind::SceneBinding
        | ObjectKind::BindingAxis
        | ObjectKind::BindingSample => &const { scene::PROVIDER.with_rows(R::Binding) },
        ObjectKind::Glue => &const { scene::PROVIDER.with_rows(R::Glue) },
        ObjectKind::Slot => &const { scene::PROVIDER.with_rows(R::Slot) },
        ObjectKind::Skin => &const { scene::PROVIDER.with_rows(R::Skin) },
        ObjectKind::Texture => &const { scene::PROVIDER.with_rows(R::Texture) },
        ObjectKind::MotionTrack | ObjectKind::MotionKey => {
            &const { scene::PROVIDER.with_rows(R::MotionDetails) }
        }
        _ => &scene::PROVIDER,
    }
}

pub(crate) fn definition(kind: ObjectKind) -> FormDefinition {
    (provider(kind).fields)(kind)
}

fn add_display_color(form: &mut FormDefinition, kind: ObjectKind) {
    if let Some(spec) = zipzi_editor_core::property::display_color::spec(kind) {
        let mut field = FieldSpec::new(spec, "properties.display_color", FieldEditor::Color);
        field.section = Some(if kind == ObjectKind::Bone {
            bone::DISPLAY_SECTION
        } else {
            "properties.display"
        });
        form.fields.push(field);
    }
}

pub(crate) fn target(editor: &Editor) -> Option<InspectorTarget> {
    let inspection = editor.active_inspection()?;
    let timeline = timeline::target(editor, &inspection);
    let mut object = inspection.object().or_else(|| {
        if inspection.context != EditingContext::Modeling {
            return None;
        }
        editor
            .document()?
            .object_index()
            .objects
            .first()
            .map(|info| info.reference.clone())
    })?;
    if matches!(
        object.kind,
        ObjectKind::PhysicsInput | ObjectKind::PhysicsOutput | ObjectKind::PhysicsNode
    ) {
        object = editor.document()?.business_owner(&object)?;
    }
    if object.kind == ObjectKind::Offscreen {
        let index = editor.document()?.object_index();
        let part = index
            .outgoing(&object)
            .find(|edge| edge.kind == zipzi_editor_core::RelationKind::PartOwner)?
            .target
            .clone();
        object = part;
    }
    let explicit_motion = if object.kind == ObjectKind::MotionRegistration {
        let (_, entry) = editor.document()?.motion_registration(&object.id)?;
        let motion = zipzi_editor_core::MotionSelection {
            clip_id: entry.clip_id.clone(),
            entry: Some(entry.id.clone()),
        };
        object = ObjectRef::new(ObjectKind::Motion, &entry.clip_id);
        Some(motion)
    } else {
        None
    };
    let motion = explicit_motion.or_else(|| {
        (inspection.context == EditingContext::Animation
            && object.kind == ObjectKind::Motion
            && timeline.is_none())
        .then(|| {
            editor
                .animation()?
                .motion
                .as_ref()
                .filter(|motion| motion.clip_id == object.id)
                .cloned()
                .or_else(|| {
                    editor
                        .document()?
                        .animation_catalog()
                        .motions
                        .iter()
                        .find(|resource| resource.selection.clip_id == object.id)
                        .map(|resource| resource.selection.clone())
                })
        })
        .flatten()
    });
    let motion_object = inspection.context == EditingContext::Animation
        && timeline.is_none()
        && matches!(
            object.kind,
            ObjectKind::Bone
                | ObjectKind::Mesh
                | ObjectKind::Part
                | ObjectKind::Deformer
                | ObjectKind::RigConstraint
                | ObjectKind::Parameter
                | ObjectKind::Slot
        );
    let scope = if motion_object {
        zipzi_editor_core::PropertyScope::Object
    } else if timeline.is_none()
        && matches!(
            object.kind,
            ObjectKind::Motion | ObjectKind::Expression | ObjectKind::PhysicsGroup
        )
    {
        zipzi_editor_core::PropertyScope::Resource {
            revision: editor.document()?.model_generation(),
        }
    } else {
        editor.document()?.property_scope(&object)
    };
    let subject = if let Some(timeline) = timeline {
        InspectorSubject::Timeline(timeline)
    } else if motion_object {
        let animation = editor.animation()?;
        let source = if editor.motion_head_editable() {
            MotionObjectSource::EditTime(animation.edit_time.to_bits())
        } else {
            MotionObjectSource::PresentedFrame
        };
        let selection = if editor.workspace_selection().contains(&object) {
            editor.workspace_selection().to_vec()
        } else {
            Vec::new()
        };
        InspectorSubject::MotionObject {
            motion: animation.motion.clone(),
            source,
            selection,
        }
    } else if object.kind == ObjectKind::PhysicsGroup {
        InspectorSubject::PhysicsGroup
    } else if object.kind == ObjectKind::Document && inspection.context == EditingContext::Animation
    {
        InspectorSubject::CursorMapping
    } else {
        InspectorSubject::Object {
            registration: motion,
        }
    };
    Some(InspectorTarget {
        document: inspection.document,
        context: inspection.context,
        scope,
        object,
        subject,
    })
}

fn details_source(
    editor: &Editor,
    target: Option<&InspectorTarget>,
) -> Option<details::DetailSource> {
    match editor.editing_context()? {
        EditingContext::Animation => animation::details_source(editor, target),
        EditingContext::Modeling
            if target.is_some_and(|target| target.object.kind == ObjectKind::Glue) =>
        {
            Some(details::DetailSource {
                dependencies: vec![
                    target.map(|target| target.object.id.clone()),
                    target.map(|target| format!("{:?}", target.scope)),
                ],
                build: scene::glue_details,
            })
        }
        EditingContext::Modeling => None,
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod timeline_tests;

#[cfg(test)]
mod physics_tests;
