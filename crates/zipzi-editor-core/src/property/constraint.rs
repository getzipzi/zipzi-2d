//! Inspector fields for the active solver. Missing setup values retain the solver's defaults.
use super::*;
use zipzi_core::skeleton::{ConstraintChannel, ConstraintKind, RigConstraint};

const fn field(name: &'static str, path: &'static str, value_type: PropertyType) -> PropertySpec {
    let spec = PropertySpec::new(ObjectKind::RigConstraint, name, path, value_type);
    if matches!(value_type, PropertyType::Float) {
        spec.preview(
            PropertyWrite::FromBaseline,
            PropertyEffect::Properties,
            PreviewRefresh::Panels(&[]),
        )
    } else {
        spec
    }
}

pub const MIX: PropertySpec = field("mix", "mix", PropertyType::Float).range(0., 1., 0.01);
pub const SOFTNESS: PropertySpec =
    field("softness", "softness", PropertyType::Float).range(0., 1000000000., 0.1);
pub const BEND_POSITIVE: PropertySpec = field("bend_positive", "bend_positive", PropertyType::Bool);
pub const STRETCH: PropertySpec = field("stretch", "stretch", PropertyType::Bool);
pub const COMPRESS: PropertySpec = field("compress", "compress", PropertyType::Bool);
pub const MIX_ROTATE: PropertySpec =
    field("mix_rotate", "mix_rotate", PropertyType::Float).range(0., 1., 0.01);
pub const MIX_X: PropertySpec = field("mix_x", "mix_x", PropertyType::Float).range(0., 1., 0.01);
pub const MIX_Y: PropertySpec = field("mix_y", "mix_y", PropertyType::Float).range(0., 1., 0.01);
pub const MIX_SCALE_X: PropertySpec =
    field("mix_scale_x", "mix_scale_x", PropertyType::Float).range(0., 1., 0.01);
pub const MIX_SCALE_Y: PropertySpec =
    field("mix_scale_y", "mix_scale_y", PropertyType::Float).range(0., 1., 0.01);
pub const MIX_SHEAR_Y: PropertySpec =
    field("mix_shear_y", "mix_shear_y", PropertyType::Float).range(0., 1., 0.01);
pub const POSITION: PropertySpec = field("position", "position", PropertyType::Float);
pub const SPACING: PropertySpec = field("spacing", "spacing", PropertyType::Float);
pub const INERTIA: PropertySpec =
    field("inertia", "inertia", PropertyType::Float).range(0., 1., 0.01);
pub const STRENGTH: PropertySpec =
    field("strength", "strength", PropertyType::Float).range(0., 1000000000., 0.1);
pub const DAMPING: PropertySpec =
    field("damping", "damping", PropertyType::Float).range(0., 1., 0.01);
pub const MASS: PropertySpec =
    field("mass", "mass", PropertyType::Float).range(0.000001, 1000000., 0.1);
pub const WIND: PropertySpec = field("wind", "wind", PropertyType::Float);
pub const GRAVITY: PropertySpec = field("gravity", "gravity", PropertyType::Float);
pub const SCALE_Y_MODE: PropertySpec = field("scale_y_mode", "scale_y", PropertyType::Text);
pub const LOCAL_SOURCE: PropertySpec = field("local_source", "local_source", PropertyType::Bool);
pub const LOCAL_TARGET: PropertySpec = field("local_target", "local_target", PropertyType::Bool);
pub const ADDITIVE: PropertySpec = field("additive", "additive", PropertyType::Bool);
pub const CLAMP: PropertySpec = field("clamp", "clamp", PropertyType::Bool);
pub const OFFSET: PropertySpec = field("offset", "offsets/#", PropertyType::Float).indexed();
pub const FROM: PropertySpec = field("from", "mappings/#/from", PropertyType::Text).indexed();
pub const TO: PropertySpec = field("to", "mappings/#/to", PropertyType::Text).indexed();
pub const ORIGIN: PropertySpec =
    field("origin", "mappings/#/origin", PropertyType::Float).indexed();
pub const MAPPED_OFFSET: PropertySpec =
    field("mapped_offset", "mappings/#/offset", PropertyType::Float).indexed();
pub const FACTOR: PropertySpec = field("factor", "mappings/#/scale", PropertyType::Float).indexed();
pub const MAXIMUM: PropertySpec = field("maximum", "mappings/#/max", PropertyType::Float).indexed();
pub const PERCENT_POSITION: PropertySpec =
    field("percent_position", "position_percent", PropertyType::Bool);
pub const SPACING_MODE: PropertySpec = field("spacing_mode", "spacing", PropertyType::Text);
pub const ROTATION_MODE: PropertySpec = field("rotation_mode", "rotation", PropertyType::Text);
pub const ROTATION_OFFSET: PropertySpec = field("rotation_offset", "offset", PropertyType::Float);
pub const RESPONSE_X: PropertySpec = field("response_x", "translation/0", PropertyType::Float);
pub const RESPONSE_Y: PropertySpec = field("response_y", "translation/1", PropertyType::Float);
pub const ROTATE: PropertySpec = field("rotate", "rotate", PropertyType::Float);
pub const SHEAR: PropertySpec = field("shear", "shear", PropertyType::Float);
pub const SCALE: PropertySpec = field("scale", "scale", PropertyType::Float);
pub const FPS: PropertySpec = field("fps", "fps", PropertyType::Float).range(0.001, 1000., 1.);
pub const LIMIT: PropertySpec =
    field("limit", "limit", PropertyType::Float).range(0., 1000000000., 1.);
pub const REFERENCE_SCALE: PropertySpec =
    field("reference_scale", "reference_scale", PropertyType::Float).range(0.001, 1000000000., 1.);

pub const FIELDS: &[PropertySpec] = &[
    SKELETAL_CONSTRAINT_NAME,
    MIX,
    SOFTNESS,
    BEND_POSITIVE,
    STRETCH,
    COMPRESS,
    MIX_ROTATE,
    MIX_X,
    MIX_Y,
    MIX_SCALE_X,
    MIX_SCALE_Y,
    MIX_SHEAR_Y,
    POSITION,
    SPACING,
    INERTIA,
    STRENGTH,
    DAMPING,
    MASS,
    WIND,
    GRAVITY,
    SCALE_Y_MODE,
    LOCAL_SOURCE,
    LOCAL_TARGET,
    ADDITIVE,
    CLAMP,
    OFFSET,
    FROM,
    TO,
    ORIGIN,
    MAPPED_OFFSET,
    FACTOR,
    MAXIMUM,
    PERCENT_POSITION,
    SPACING_MODE,
    ROTATION_MODE,
    ROTATION_OFFSET,
    RESPONSE_X,
    RESPONSE_Y,
    ROTATE,
    SHEAR,
    SCALE,
    FPS,
    LIMIT,
    REFERENCE_SCALE,
];

pub fn channel_spec(c: ConstraintChannel) -> PropertySpec {
    use ConstraintChannel as C;
    match c {
        C::Mix => MIX,
        C::Softness => SOFTNESS,
        C::BendPositive => BEND_POSITIVE,
        C::Stretch => STRETCH,
        C::Compress => COMPRESS,
        C::MixRotate => MIX_ROTATE,
        C::MixX => MIX_X,
        C::MixY => MIX_Y,
        C::MixScaleX => MIX_SCALE_X,
        C::MixScaleY => MIX_SCALE_Y,
        C::MixShearY => MIX_SHEAR_Y,
        C::Position => POSITION,
        C::Spacing => SPACING,
        C::Inertia => INERTIA,
        C::Strength => STRENGTH,
        C::Damping => DAMPING,
        C::Mass => MASS,
        C::Wind => WIND,
        C::Gravity => GRAVITY,
    }
}

pub fn visible(c: &RigConstraint) -> Vec<PropertySpec> {
    let mut out = vec![SKELETAL_CONSTRAINT_NAME];
    out.extend(c.setup_channels().into_iter().map(|(c, _)| channel_spec(c)));
    match &c.kind {
        ConstraintKind::Ik { .. } => out.push(SCALE_Y_MODE),
        ConstraintKind::Path { .. } => out.extend([
            PERCENT_POSITION,
            SPACING_MODE,
            ROTATION_MODE,
            ROTATION_OFFSET,
        ]),
        ConstraintKind::Physics(_) => out.extend([
            RESPONSE_X,
            RESPONSE_Y,
            ROTATE,
            SHEAR,
            SCALE,
            SCALE_Y_MODE,
            FPS,
            LIMIT,
            REFERENCE_SCALE,
        ]),
        ConstraintKind::Transform { mappings, .. } => {
            out.extend([LOCAL_SOURCE, LOCAL_TARGET, ADDITIVE, CLAMP]);
            let mut indexed = |mut spec: PropertySpec, i| {
                spec.key = spec.key.at(i);
                out.push(spec);
            };
            for i in 0..6 {
                indexed(OFFSET, i);
            }
            for i in 0..mappings.len() {
                for spec in [FROM, TO, ORIGIN, MAPPED_OFFSET, FACTOR, MAXIMUM] {
                    indexed(spec, i);
                }
            }
        }
    }
    out
}

fn pointer(record: &RigConstraint, spec: PropertySpec) -> String {
    if spec.key == SKELETAL_CONSTRAINT_NAME.key {
        return "/name".into();
    }
    let variant = match record.kind {
        ConstraintKind::Ik { .. } => "Ik",
        ConstraintKind::Transform { .. } => "Transform",
        ConstraintKind::Physics(_) => "Physics",
        ConstraintKind::Path { .. } => "Path",
    };
    let mut path = format!("/kind/{variant}/{}", spec.path);
    if let Some(i) = spec.key.index() {
        path = path.replace('#', &i.to_string());
    }
    path
}

pub fn values(record: &RigConstraint) -> Result<PropertyValues> {
    let payload = serde_json::to_value(record)?;
    let channels = record.setup_channels();
    let mut values = PropertyValues::new();
    for spec in visible(record) {
        let value = if let Some((_, v)) = channels
            .iter()
            .find(|(c, _)| channel_spec(*c).key == spec.key)
        {
            if spec.value_type == PropertyType::Bool {
                PropertyValue::Bool(*v != 0.)
            } else {
                PropertyValue::Float(*v)
            }
        } else {
            let path = pointer(record, spec);
            let value = payload
                .pointer(&path)
                .ok_or_else(|| anyhow::anyhow!("Missing field {path}"))?;
            let mut reader = spec;
            reader.min = f64::NEG_INFINITY;
            reader.max = f64::INFINITY;
            reader.decode(value)?
        };
        values.insert(spec.key, value);
    }
    Ok(values)
}

pub(crate) fn patch(record: &RigConstraint, patch: &PropertyPatch) -> Result<Value> {
    let mut payload = serde_json::to_value(record)?;
    let channels = record.setup_channels();
    for (&key, value) in &patch.changes {
        if patch.expected.get(&key) == Some(value) {
            continue;
        }
        if let Some((channel, _)) = channels.iter().find(|(c, _)| channel_spec(*c).key == key) {
            let channel = serde_json::to_value(channel)?;
            let number = match value {
                PropertyValue::Bool(v) => {
                    if *v {
                        1.
                    } else {
                        0.
                    }
                }
                PropertyValue::Float(v) => *v,
                _ => bail!("Expected constraint scalar"),
            };
            payload["setup"][channel.as_str().unwrap()] = serde_json::json!(number);
        } else {
            let path = pointer(
                record,
                property_spec(key).ok_or_else(|| anyhow::anyhow!("Unknown constraint field"))?,
            );
            *payload
                .pointer_mut(&path)
                .ok_or_else(|| anyhow::anyhow!("Constraint field changed"))? = value.json();
        }
    }
    Ok(payload)
}
