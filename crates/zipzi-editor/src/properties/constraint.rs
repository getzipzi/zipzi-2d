use super::*;
use zipzi_core::skeleton::RigConstraint;
use zipzi_editor_core::property::constraint as schema;

pub(super) const ADAPTER: InspectorAdapter = InspectorAdapter {
    resolve_fields: Some(|target, editor| {
        editor
            .document()
            .and_then(|doc| {
                doc.skeletal_document()
                    .skeletal_constraint(&target.object.id)
                    .map(definition)
            })
            .unwrap_or_default()
    }),
    ..super::scene::PROVIDER
};

pub(super) fn definition(record: &RigConstraint) -> FormDefinition {
    let mut fields: Vec<_> = schema::visible(record)
        .into_iter()
        .map(|spec| {
            let name = spec.key.name();
            let label = match name {
                "name" => "properties.name",
                "slider_time" => "constraint_fields.slider_time",
                "slider_loop" => "constraint_fields.slider_loop",
                "slider_property" => "constraint_fields.from",
                "slider_from" => "constraint_fields.origin",
                "slider_to" => "constraint_fields.mapped_offset",
                "slider_scale" => "constraint_fields.factor",
                "mix" => "constraint_fields.mix",
                "softness" => "constraint_fields.softness",
                "bend_positive" => "constraint_fields.bend_positive",
                "stretch" => "constraint_fields.stretch",
                "compress" => "constraint_fields.compress",
                "mix_rotate" => "constraint_fields.mix_rotate",
                "mix_x" => "constraint_fields.mix_x",
                "mix_y" => "constraint_fields.mix_y",
                "mix_scale_x" => "constraint_fields.mix_scale_x",
                "mix_scale_y" => "constraint_fields.mix_scale_y",
                "mix_shear_y" => "constraint_fields.mix_shear_y",
                "position" => "constraint_fields.position",
                "spacing" => "constraint_fields.spacing",
                "inertia" => "constraint_fields.inertia",
                "strength" => "constraint_fields.strength",
                "damping" => "constraint_fields.damping",
                "mass" => "constraint_fields.mass",
                "wind" => "constraint_fields.wind",
                "gravity" => "constraint_fields.gravity",
                "scale_y_mode" => "constraint_fields.scale_y_mode",
                "local_source" => "constraint_fields.local_source",
                "local_target" => "constraint_fields.local_target",
                "additive" => "constraint_fields.additive",
                "clamp" => "constraint_fields.clamp",
                "offset" => "constraint_fields.offset",
                "from" => "constraint_fields.from",
                "to" => "constraint_fields.to",
                "origin" => "constraint_fields.origin",
                "mapped_offset" => "constraint_fields.mapped_offset",
                "factor" => "constraint_fields.factor",
                "maximum" => "constraint_fields.maximum",
                "percent_position" => "constraint_fields.percent_position",
                "spacing_mode" => "constraint_fields.spacing_mode",
                "rotation_mode" => "constraint_fields.rotation_mode",
                "rotation_offset" => "constraint_fields.rotation_offset",
                "response_x" => "constraint_fields.response_x",
                "response_y" => "constraint_fields.response_y",
                "rotate" => "constraint_fields.rotate",
                "shear" => "constraint_fields.shear",
                "scale" => "constraint_fields.scale",
                "fps" => "constraint_fields.fps",
                "limit" => "constraint_fields.limit",
                "reference_scale" => "constraint_fields.reference_scale",
                _ => unreachable!(),
            };
            let editor = match spec.value_type {
                PropertyType::Bool => FieldEditor::Toggle,
                PropertyType::Float => FieldEditor::Number,
                PropertyType::Text if name == "name" => FieldEditor::Text,
                _ => FieldEditor::Select,
            };
            let mut field = FieldSpec::new(spec, label, editor);
            if [
                "mix",
                "mix_rotate",
                "mix_x",
                "mix_y",
                "mix_scale_x",
                "mix_scale_y",
                "mix_shear_y",
            ]
            .contains(&name)
            {
                field = field.percent();
            }
            if matches!(
                name,
                "local_source"
                    | "local_target"
                    | "additive"
                    | "clamp"
                    | "offset"
                    | "origin"
                    | "mapped_offset"
                    | "factor"
                    | "maximum"
                    | "fps"
                    | "limit"
                    | "reference_scale"
                    | "mass"
                    | "wind"
                    | "gravity"
                    | "scale_y_mode"
            ) {
                field.section = Some("skeletal.advanced");
            }
            field
        })
        .collect();
    fields.sort_by_key(|f| f.section.is_some());
    FormDefinition {
        fields,
        ..Default::default()
    }
}

pub(super) fn choices(key: PropertyKey) -> Option<Vec<Choice>> {
    let choices: &[(&str, &str)] = match key.name() {
        "slider_property" | "from" | "to" => &[
            ("rotate", "R"),
            ("x", "X"),
            ("y", "Y"),
            ("scaleX", "SX"),
            ("scaleY", "SY"),
            ("shearY", "Shear Y"),
        ],
        "scale_y_mode" => &[
            ("none", "None"),
            ("uniform", "Uniform"),
            ("volume", "Volume"),
        ],
        "spacing_mode" => &[
            ("length", "Length"),
            ("fixed", "Fixed"),
            ("percent", "Percent"),
            ("proportional", "Proportional"),
        ],
        "rotation_mode" => &[
            ("tangent", "Tangent"),
            ("chain", "Chain"),
            ("chainScale", "Chain scale"),
        ],
        _ => return None,
    };
    Some(
        choices
            .iter()
            .map(|&(value, label)| Choice {
                value: value.into(),
                label: if matches!(key.name(), "from" | "to") {
                    label.into()
                } else {
                    let key = format!("constraint_options.{value}");
                    t!(key.as_str()).into_owned().into()
                },
            })
            .collect(),
    )
}
