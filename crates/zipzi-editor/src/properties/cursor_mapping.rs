use super::*;
use zipzi_core::function::{AutoEyeBlinkDef, BreathDef};

use zipzi_editor_core::property::document::{
    BREATH_PARAMETERS, EYE_BLINK_PARAMETERS, LIP_SYNC_PARAMETERS,
};
use zipzi_editor_core::{CursorPreviewAxis, CursorPreviewBindings, PropertyPatch};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Preset {
    Breath,
    Blink,
}

impl Preset {
    pub(crate) fn fields(self) -> [(PropertySpec, &'static str); 4] {
        let (kind, fields) = match self {
            Self::Breath => (
                PropertyType::Float,
                [
                    ("breath_period", "timeline.auto_period"),
                    ("breath_center", "timeline.auto_center"),
                    ("breath_amplitude", "timeline.auto_amplitude"),
                    ("breath_phase", "timeline.auto_phase"),
                ],
            ),
            Self::Blink => (
                PropertyType::Double,
                [
                    ("blink_wait", "timeline.auto_wait"),
                    ("blink_closing", "timeline.auto_closing"),
                    ("blink_closed", "timeline.auto_closed"),
                    ("blink_opening", "timeline.auto_opening"),
                ],
            ),
        };
        fields.map(|(name, label)| {
            (
                PropertySpec::new(ObjectKind::Document, name, name, kind).range(
                    match name {
                        "breath_center" | "breath_phase" => -(f32::MAX as f64),
                        "breath_period" | "blink_closing" | "blink_opening" => {
                            f32::MIN_POSITIVE as f64
                        }
                        _ => 0.,
                    },
                    f32::MAX as f64,
                    0.01,
                ),
                label,
            )
        })
    }
}

pub(crate) const MOTION_EFFECT_FIELDS: [PropertyKey; 3] = [
    EYE_BLINK_PARAMETERS.key,
    LIP_SYNC_PARAMETERS.key,
    BREATH_PARAMETERS.key,
];

const AXIS: PropertySpec = PropertySpec::new(
    ObjectKind::Document,
    "cursor_axis",
    "axis",
    PropertyType::Text,
);
const INFLUENCE: PropertySpec = PropertySpec::new(
    ObjectKind::Document,
    "cursor_influence",
    "influence_percent",
    PropertyType::Double,
)
.range(0., 100., 1.);
const REVERSED: PropertySpec = PropertySpec::new(
    ObjectKind::Document,
    "cursor_reversed",
    "reversed",
    PropertyType::Bool,
);

pub(crate) fn field_keys(parameter: &str) -> [PropertyKey; 3] {
    [AXIS, INFLUENCE, REVERSED].map(|spec| spec.key.for_entity(parameter))
}

pub(super) fn definition(doc: &Document) -> FormDefinition {
    let bindings = doc.cursor_preview_bindings();
    let influence = FieldSpec::new(INFLUENCE, "physics.cursor_influence", FieldEditor::Number);
    let specs = [
        FieldSpec::new(AXIS, "physics.cursor_axis", FieldEditor::Select).choices(false, |_| {
            [
                ("x", t!("physics.cursor_left_x")),
                ("y", t!("physics.cursor_left_y")),
                ("right_x", t!("physics.cursor_right_x")),
                ("right_y", t!("physics.cursor_right_y")),
            ]
            .into_iter()
            .map(|(value, label)| Choice {
                label: label.into(),
                value: value.into(),
            })
            .collect()
        }),
        influence,
        FieldSpec::new(REVERSED, "physics.reflect", FieldEditor::Toggle),
    ];
    let mut form = FormDefinition {
        fields: vec![
            FieldSpec::new(
                EYE_BLINK_PARAMETERS,
                "properties.eye_blink_parameters",
                FieldEditor::References,
            )
            .choices(true, parameter_choices),
            FieldSpec::new(
                LIP_SYNC_PARAMETERS,
                "properties.lip_sync_parameters",
                FieldEditor::References,
            )
            .choices(true, parameter_choices),
            FieldSpec::new(
                BREATH_PARAMETERS,
                "properties.breath_parameters",
                FieldEditor::References,
            )
            .choices(true, parameter_choices),
        ],
        ..Default::default()
    };
    for preset in [Preset::Breath, Preset::Blink] {
        form.fields.extend(
            preset
                .fields()
                .map(|(spec, label)| FieldSpec::new(spec, label, FieldEditor::Number)),
        );
    }
    for parameter in doc.parameters() {
        if bindings
            .get(&parameter.id)
            .is_some_and(|binding| binding.axis != CursorPreviewAxis::Disabled)
        {
            form.fields
                .extend(
                    specs
                        .into_iter()
                        .zip(field_keys(&parameter.id))
                        .map(|(mut spec, key)| {
                            spec.binding.key = key;
                            spec
                        }),
                );
        }
    }
    form
}

pub(crate) fn parameter_choices(document: &Document) -> Vec<Choice> {
    let view = document.view();
    let model = view.model();
    model
        .parameter_order()
        .iter()
        .filter_map(|id| model.parameter(id))
        .map(|parameter| {
            let name = if parameter.name.is_empty() {
                &parameter.id
            } else {
                &parameter.name
            };
            Choice {
                label: format!("{name} · {}", parameter.runtime_id).into(),
                value: parameter.id.clone(),
            }
        })
        .collect()
}

pub(super) fn values(doc: &Document) -> PropertyValues {
    let model = doc.skeletal_document();
    let state = model.editor_state();
    let b = state.breath_preset.unwrap_or(BreathDef::STANDARD);
    let e = state.blink_timing.unwrap_or(AutoEyeBlinkDef::STANDARD);
    let breath = Preset::Breath
        .fields()
        .into_iter()
        .zip([b.period, b.center, b.amplitude, b.phase])
        .map(|((spec, _), v)| (spec.key, PropertyValue::Float(v)));
    let blink = Preset::Blink
        .fields()
        .into_iter()
        .zip([e.max_wait, e.closing, e.closed, e.opening])
        .map(|((spec, _), v)| (spec.key, PropertyValue::Double(v)));
    doc.cursor_preview_bindings()
        .into_iter()
        .filter_map(|(id, binding)| {
            let axis = match binding.axis {
                CursorPreviewAxis::X => "x",
                CursorPreviewAxis::Y => "y",
                CursorPreviewAxis::RightX => "right_x",
                CursorPreviewAxis::RightY => "right_y",
                CursorPreviewAxis::Disabled => return None,
            };
            let [axis_key, influence, reversed] = field_keys(&id);
            Some([
                (axis_key, PropertyValue::Text(axis.into())),
                (influence, PropertyValue::Double(binding.influence_percent)),
                (reversed, PropertyValue::Bool(binding.reversed)),
            ])
        })
        .flatten()
        .chain(breath)
        .chain(blink)
        .collect()
}

pub(super) fn commit(
    editor: &mut Editor,
    document: DocumentId,
    patch: PropertyPatch,
) -> anyhow::Result<()> {
    let committed = values(
        editor
            .document()
            .ok_or_else(|| anyhow::anyhow!("Document closed"))?,
    );
    anyhow::ensure!(
        patch
            .expected
            .iter()
            .all(|(key, value)| committed.get(key) == Some(value)),
        "Mouse mapping changed during editing"
    );
    if patch.changes.keys().any(|key| key.entity_id().is_none()) {
        return edit_preset(editor, document, None, patch.changes);
    }
    edit_bindings(editor, document, |mut bindings| {
        for (key, value) in patch.changes {
            let binding = key
                .entity_id()
                .and_then(|id| bindings.get_mut(&id))
                .ok_or_else(|| anyhow::anyhow!("Mouse mapping changed during editing"))?;
            match (key.name(), value) {
                ("cursor_axis", PropertyValue::Text(axis)) => {
                    binding.axis = match axis.as_str() {
                        "x" => CursorPreviewAxis::X,
                        "y" => CursorPreviewAxis::Y,
                        "right_x" => CursorPreviewAxis::RightX,
                        "right_y" => CursorPreviewAxis::RightY,
                        _ => anyhow::bail!("Invalid mouse mapping axis"),
                    };
                }
                ("cursor_influence", PropertyValue::Double(value))
                    if (0. ..=100.).contains(&value) =>
                {
                    binding.influence_percent = value;
                }
                ("cursor_reversed", PropertyValue::Bool(value)) => binding.reversed = value,
                _ => anyhow::bail!("Invalid mouse mapping property"),
            }
        }
        Ok(Some(bindings))
    })
}

pub(crate) fn edit_preset(
    editor: &mut Editor,
    document: DocumentId,
    reset: Option<Preset>,
    changes: PropertyValues,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        editor.active_id() == Some(document)
            && editor.edit_target() == zipzi_editor_core::EditTarget::Setup,
        "Editing context changed"
    );
    let doc = editor.document().unwrap();
    let model = doc.skeletal_document();
    let state = model.editor_state();
    let mut breath = state.breath_preset;
    let mut blink = state.blink_timing;
    match reset {
        Some(Preset::Blink) => blink = None,
        Some(Preset::Breath) => breath = None,
        None => {}
    }
    for (key, value) in changes {
        match (key.name(), value) {
            ("breath_period", PropertyValue::Float(n)) => {
                breath.get_or_insert(BreathDef::STANDARD).period = n
            }
            ("breath_center", PropertyValue::Float(n)) => {
                breath.get_or_insert(BreathDef::STANDARD).center = n
            }
            ("breath_amplitude", PropertyValue::Float(n)) => {
                breath.get_or_insert(BreathDef::STANDARD).amplitude = n
            }
            ("breath_phase", PropertyValue::Float(n)) => {
                breath.get_or_insert(BreathDef::STANDARD).phase = n
            }
            ("blink_wait", PropertyValue::Double(n)) => {
                blink.get_or_insert(AutoEyeBlinkDef::STANDARD).max_wait = n
            }
            ("blink_closing", PropertyValue::Double(n)) => {
                blink.get_or_insert(AutoEyeBlinkDef::STANDARD).closing = n
            }
            ("blink_closed", PropertyValue::Double(n)) => {
                blink.get_or_insert(AutoEyeBlinkDef::STANDARD).closed = n
            }
            ("blink_opening", PropertyValue::Double(n)) => {
                blink.get_or_insert(AutoEyeBlinkDef::STANDARD).opening = n
            }
            _ => anyhow::bail!("Invalid preview setting"),
        }
    }
    let plan = doc.plan_interactive_preset(breath, blink)?;
    editor.execute_function(document, &plan)?;
    Ok(())
}

pub(crate) fn edit_bindings(
    editor: &mut Editor,
    document: DocumentId,
    change: impl FnOnce(CursorPreviewBindings) -> anyhow::Result<Option<CursorPreviewBindings>>,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        editor.active_id() == Some(document)
            && editor.edit_target() == zipzi_editor_core::EditTarget::Setup,
        "Editing context changed"
    );
    let doc = editor
        .document()
        .ok_or_else(|| anyhow::anyhow!("Document closed"))?;
    let revision = doc.model_generation();
    let before = doc.cursor_preview_bindings();
    let after = change(before.clone())?;
    if after.as_ref() != Some(&before)
        && (after.is_some() || doc.has_custom_cursor_preview_bindings())
    {
        editor.replace_cursor_preview_bindings(document, revision, after)?;
    }
    Ok(())
}
