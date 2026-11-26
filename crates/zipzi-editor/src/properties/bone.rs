//! Bone inspector fields, with precise transforms and display settings grouped separately.
use super::*;
use zipzi_editor_core::property::bone::*;

pub(crate) const TRANSFORM_SECTION: &str = "skeletal.bone_transform";
pub(crate) const DISPLAY_SECTION: &str = "skeletal.bone_display";

pub(super) const PROVIDER: PropertyProvider = PropertyProvider {
    fields: |_| fields(),
    type_name: scene::scene_type_name,
    ..PropertyProvider::DEFAULT
};

fn fields() -> FormDefinition {
    definition(&Default::default())
}

pub(super) fn definition(scope: &zipzi_editor_core::PropertyScope) -> FormDefinition {
    use FieldEditor::*;
    let mut form = FormDefinition::new(&[
        (NAME, "properties.name", Text),
        (LENGTH, "properties.rotation_bone_length", Number),
        (INHERIT, "skeletal.inherit", BoneInheritance),
        (ICON, "skeletal.bone_icon", BoneIcon),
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
