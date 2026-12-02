//! Bone inspector fields, with precise transforms and display settings grouped separately.
use super::*;
use zipzi_editor_core::property::bone::*;

pub(crate) const TRANSFORM_SECTION: &str = "skeletal.bone_transform";
pub(crate) const DISPLAY_SECTION: &str = "skeletal.bone_display";

pub(super) const PROVIDER: PropertyProvider = PropertyProvider {
    fields: |_| fields(),
    choices: parent_choices,
    type_name: scene::scene_type_name,
    ..PropertyProvider::DEFAULT
};

fn parent_choices(
    document: &Document,
    object: &ObjectRef,
    key: PropertyKey,
) -> Option<Vec<Choice>> {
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
        FieldSpec::new(LENGTH, "properties.rotation_bone_length", Number),
        FieldSpec::new(INHERIT, "skeletal.inherit", BoneInheritance),
        FieldSpec::new(ICON, "skeletal.bone_icon", BoneIcon),
    ]);
    form.fields.push(
        FieldSpec::new(COLOR, "skeletal.bone_color", Color)
            .reset_color(zipzi_core::skeleton::BoneDisplay::DEFAULT_RGBA >> 8),
    );

    let transform = FormDefinition::new(&[
        (X, "properties.rotation_origin_x", Number),
        (Y, "properties.rotation_origin_y", Number),
        (ROTATION, "properties.rotation_angle", Number),
        (SCALE_X, "skeletal.scale_x", Number),
        (SCALE_Y, "skeletal.scale_y", Number),
        (SHEAR_X, "skeletal.shear_x", Number),
        (SHEAR_Y, "skeletal.shear_y", Number),
    ]);
    form.fields
        .extend(transform.fields.into_iter().map(|mut field| {
            field.section = Some(match scope {
                zipzi_editor_core::PropertyScope::BoneKeyform { .. } => {
                    "skeletal.bone_pose_keyform"
                }
                zipzi_editor_core::PropertyScope::InterpolatedBone => "skeletal.bone_pose_preview",
                _ => TRANSFORM_SECTION,
            });
            if !scope.shape_editable() {
                field.binding.readonly = true;
                field.binding.keyframed = false;
            }
            field
        }));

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
