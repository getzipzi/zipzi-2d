//! Bone inspector fields, with precise transforms and display settings grouped separately.
use super::*;
use zipzi_editor_core::property::bone::*;

pub(crate) const TRANSFORM_SECTION: &str = "skeletal.bone_transform";
pub(crate) const DISPLAY_SECTION: &str = "skeletal.bone_display";

pub(super) const PROVIDER: InspectorAdapter = InspectorAdapter {
    resolve_fields: Some(|target, editor| {
        let mut form = definition(&target.scope);
        if let Some(doc) = editor.document() {
            let model = doc.skeletal_document();
            if let Some(bone) = model.bone(&target.object.id) {
                form.fields.retain_mut(|spec| {
                    let key = spec.binding.key;
                    if key == MOTION_SPACE.key {
                        spec.binding.readonly =
                            bone.parent_bone().is_none() || !model.is_solver_bone(&bone.id);
                    } else if key == SURFACE.key {
                        spec.binding.readonly = bone.parent_id.is_some();
                    } else if [ANCHOR_X.key, ANCHOR_Y.key, ORIENT.key].contains(&key) {
                        return bone.surface_anchor.is_some();
                    }
                    true
                });
            }
        }
        form
    }),
    fields: |_| fields(),
    choices: parent_choices,
    type_name: scene::scene_type_name,
    ..InspectorAdapter::DEFAULT
};

fn parent_choices(
    document: &Document,
    object: &ObjectRef,
    key: PropertyKey,
) -> Option<Vec<Choice>> {
    if key == SURFACE.key {
        let doc = document.skeletal_document();
        let mut choices = vec![Choice {
            label: t!("skeletal.no_anchor").into(),
            value: String::new(),
        }];
        for source in doc.surface_anchor_sources(&object.id) {
            let (name, space) = match &source {
                zipzi_core::SpaceParentId::Warp(id) => (&doc.transform(id)?.name, "UV"),
                zipzi_core::SpaceParentId::Bone(id) => (&doc.bone(id)?.name, "XY"),
            };
            choices.push(Choice {
                label: format!("{name} · {space}").into(),
                value: source.as_str().to_owned(),
            });
        }
        return Some(choices);
    }
    (key == PARENT.key).then(|| {
        let index = document.object_index();
        document
            .bone_parent_destinations(object)
            .unwrap_or_default()
            .into_iter()
            .map(|destination| match destination.object {
                Some(parent) => Choice {
                    label: index.name(&parent).to_owned().into(),
                    value: parent.id,
                },
                None => Choice {
                    label: t!("properties.model_space").into(),
                    value: String::new(),
                },
            })
            .collect()
    })
}

fn fields() -> FormDefinition {
    definition(&Default::default())
}

pub(super) fn definition(scope: &zipzi_editor_core::PropertyScope) -> FormDefinition {
    use FieldEditor::*;
    let mut form = FormDefinition::default();
    form.fields.extend([
        FieldSpec::new(NAME, "properties.name", Text),
        FieldSpec {
            searchable: true,
            ..FieldSpec::new(PARENT, "skeletal.parent_bone", Select)
        },
        FieldSpec::new(LENGTH, "skeletal.length", Number),
        FieldSpec::new(BASE_ANGLE, "skeletal.base_angle", Number),
        FieldSpec::new(INHERIT, "skeletal.inherit", BoneInheritance),
        FieldSpec::new(MOTION_SPACE, "skeletal.motion_space", Toggle),
        FieldSpec {
            searchable: true,
            ..FieldSpec::new(SURFACE, "skeletal.surface", Select)
        },
        FieldSpec::new(ANCHOR_X, "skeletal.anchor_x", Number),
        FieldSpec::new(ANCHOR_Y, "skeletal.anchor_y", Number),
        FieldSpec::new(ORIENT, "skeletal.orient", Toggle),
        FieldSpec::new(ICON, "skeletal.bone_icon", BoneIcon),
    ]);
    let transform = FormDefinition::new(&[
        (X, "skeletal.origin_x", Number),
        (Y, "skeletal.origin_y", Number),
        (ROTATION, "skeletal.angle", Number),
        (REFLECT_X, "skeletal.reflect_x", Toggle),
        (REFLECT_Y, "skeletal.reflect_y", Toggle),
        (SCALE_X, "skeletal.scale_x", Number),
        (SCALE_Y, "skeletal.scale_y", Number),
        (SHEAR_X, "skeletal.shear_x", Number),
        (SHEAR_Y, "skeletal.shear_y", Number),
    ]);
    form.fields
        .extend(transform.fields.into_iter().map(|mut field| {
            field.section = Some(match scope {
                zipzi_editor_core::PropertyScope::Shape { .. }
                    if !scope.field_editable(field.binding.key) =>
                {
                    "skeletal.bone_pose_preview"
                }
                zipzi_editor_core::PropertyScope::Shape { .. } => "skeletal.bone_pose_keyform",
                zipzi_editor_core::PropertyScope::Interpolated => "skeletal.bone_pose_preview",
                _ => TRANSFORM_SECTION,
            });
            if !scope.field_editable(field.binding.key) {
                field.binding.readonly = true;
                field.binding.keyframed = false;
            }
            field
        }));
    for mut field in [
        FieldSpec::new(MODEL_OPACITY, "properties.opacity", Number).percent(),
        FieldSpec::new(MULTIPLY, "properties.multiply", Color).reset_color(0xffffff),
        FieldSpec::new(SCREEN, "properties.screen", Color).reset_color(0),
    ] {
        field.section = Some("skeletal.bone_appearance");
        if !scope.field_editable(field.binding.key) {
            field.binding.readonly = true;
        }
        form.fields.push(field);
    }

    let mut original = FieldSpec::new(ORIGINAL_AUTO, "properties.deformer_original_auto", Toggle);
    original.section = Some("properties.deformer_original");
    form.fields.push(original);
    let display = [
        FieldSpec::new(VISIBLE, "skeletal.canvas_visible", Toggle),
        FieldSpec::new(OPACITY, "properties.opacity", Number).percent(),
        FieldSpec::new(ICON_SIZE, "skeletal.icon_size", Number),
        FieldSpec::new(ICON_ROTATION, "skeletal.icon_rotation", Number),
    ];
    form.fields.extend(display.map(|mut field| {
        field.section = Some(DISPLAY_SECTION);
        field
    }));
    form
}
