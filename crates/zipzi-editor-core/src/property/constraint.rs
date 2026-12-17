//! Inspector fields for the active solver. Missing setup values retain the solver's defaults.
use super::*;
use PropertyValue as V;
use zipzi_core::skeleton::{ConstraintChannel, ConstraintKind, RigConstraint, SliderSource};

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

pub const SLIDER_PROPERTY: PropertySpec =
    field("slider_property", "source/property", PropertyType::Text);
pub const SLIDER_FROM: PropertySpec = field("slider_from", "source/from", PropertyType::Float);
pub const SLIDER_TO: PropertySpec = field("slider_to", "source/to", PropertyType::Float);
pub const SLIDER_SCALE: PropertySpec = field("slider_scale", "source/scale", PropertyType::Float);
pub const SLIDER_TIME: PropertySpec = field("slider_time", "slider_time", PropertyType::Float)
    .motion_channel(PropertyMotionChannel::Constraint(ConstraintChannel::Time));
pub const SLIDER_LOOP: PropertySpec = field("slider_loop", "slider_loop", PropertyType::Bool);
pub const MIX: PropertySpec = field("mix", "mix", PropertyType::Float)
    .range(0., 1., 0.01)
    .motion_channel(PropertyMotionChannel::Constraint(ConstraintChannel::Mix));
pub const SOFTNESS: PropertySpec = field("softness", "softness", PropertyType::Float)
    .range(0., 1000000000., 0.1)
    .motion_channel(PropertyMotionChannel::Constraint(
        ConstraintChannel::Softness,
    ));
pub const BEND_POSITIVE: PropertySpec = field("bend_positive", "bend_positive", PropertyType::Bool)
    .motion_channel(PropertyMotionChannel::Constraint(
        ConstraintChannel::BendPositive,
    ));
pub const STRETCH: PropertySpec = field("stretch", "stretch", PropertyType::Bool).motion_channel(
    PropertyMotionChannel::Constraint(ConstraintChannel::Stretch),
);
pub const COMPRESS: PropertySpec = field("compress", "compress", PropertyType::Bool)
    .motion_channel(PropertyMotionChannel::Constraint(
        ConstraintChannel::Compress,
    ));
pub const MIX_ROTATE: PropertySpec = field("mix_rotate", "mix_rotate", PropertyType::Float)
    .range(0., 1., 0.01)
    .motion_channel(PropertyMotionChannel::Constraint(
        ConstraintChannel::MixRotate,
    ));
pub const MIX_X: PropertySpec = field("mix_x", "mix_x", PropertyType::Float)
    .range(0., 1., 0.01)
    .motion_channel(PropertyMotionChannel::Constraint(ConstraintChannel::MixX));
pub const MIX_Y: PropertySpec = field("mix_y", "mix_y", PropertyType::Float)
    .range(0., 1., 0.01)
    .motion_channel(PropertyMotionChannel::Constraint(ConstraintChannel::MixY));
pub const MIX_SCALE_X: PropertySpec = field("mix_scale_x", "mix_scale_x", PropertyType::Float)
    .range(0., 1., 0.01)
    .motion_channel(PropertyMotionChannel::Constraint(
        ConstraintChannel::MixScaleX,
    ));
pub const MIX_SCALE_Y: PropertySpec = field("mix_scale_y", "mix_scale_y", PropertyType::Float)
    .range(0., 1., 0.01)
    .motion_channel(PropertyMotionChannel::Constraint(
        ConstraintChannel::MixScaleY,
    ));
pub const MIX_SHEAR_Y: PropertySpec = field("mix_shear_y", "mix_shear_y", PropertyType::Float)
    .range(0., 1., 0.01)
    .motion_channel(PropertyMotionChannel::Constraint(
        ConstraintChannel::MixShearY,
    ));
pub const POSITION: PropertySpec = field("position", "position", PropertyType::Float)
    .motion_channel(PropertyMotionChannel::Constraint(
        ConstraintChannel::Position,
    ));
pub const SPACING: PropertySpec = field("spacing", "spacing", PropertyType::Float).motion_channel(
    PropertyMotionChannel::Constraint(ConstraintChannel::Spacing),
);
pub const INERTIA: PropertySpec = field("inertia", "inertia", PropertyType::Float)
    .range(0., 1., 0.01)
    .motion_channel(PropertyMotionChannel::Constraint(
        ConstraintChannel::Inertia,
    ));
pub const STRENGTH: PropertySpec = field("strength", "strength", PropertyType::Float)
    .range(0., 1000000000., 0.1)
    .motion_channel(PropertyMotionChannel::Constraint(
        ConstraintChannel::Strength,
    ));
pub const DAMPING: PropertySpec = field("damping", "damping", PropertyType::Float)
    .range(0., 1., 0.01)
    .motion_channel(PropertyMotionChannel::Constraint(
        ConstraintChannel::Damping,
    ));
pub const MASS: PropertySpec = field("mass", "mass", PropertyType::Float)
    .range(0.000001, 1000000., 0.1)
    .motion_channel(PropertyMotionChannel::Constraint(ConstraintChannel::Mass));
pub const WIND: PropertySpec = field("wind", "wind", PropertyType::Float)
    .motion_channel(PropertyMotionChannel::Constraint(ConstraintChannel::Wind));
pub const GRAVITY: PropertySpec = field("gravity", "gravity", PropertyType::Float).motion_channel(
    PropertyMotionChannel::Constraint(ConstraintChannel::Gravity),
);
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
    SLIDER_TIME,
    SLIDER_LOOP,
    SLIDER_PROPERTY,
    SLIDER_FROM,
    SLIDER_TO,
    SLIDER_SCALE,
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
        C::Time => SLIDER_TIME,
    }
}

pub fn visible(c: &RigConstraint) -> Vec<PropertySpec> {
    let mut out = vec![SKELETAL_CONSTRAINT_NAME];
    out.extend(c.setup_channels().into_iter().map(|(c, _)| channel_spec(c)));
    match &c.kind {
        ConstraintKind::Function { .. } => {}
        ConstraintKind::Slider { source, .. } => {
            out.extend([SLIDER_LOOP, ADDITIVE]);
            if matches!(source, SliderSource::Bone { .. }) {
                out.extend([
                    SLIDER_PROPERTY,
                    LOCAL_SOURCE,
                    SLIDER_FROM,
                    SLIDER_TO,
                    SLIDER_SCALE,
                ]);
            }
        }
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

// Picker values use the same spelling as the public constraint enums.
fn choice(value: impl serde::Serialize) -> Result<V> {
    match serde_json::to_value(value)? {
        Value::String(name) => Ok(V::Text(name)),
        _ => bail!("Expected a constraint choice"),
    }
}

pub fn values(record: &RigConstraint) -> Result<PropertyValues> {
    let mut values = PropertyValues::new();
    values.insert(SKELETAL_CONSTRAINT_NAME.key, V::Text(record.name.clone()));
    for (channel, value) in record.setup_channels() {
        let value = if channel.is_discrete() {
            V::Bool(value != 0.)
        } else {
            V::Float(value)
        };
        values.insert(channel_spec(channel).key, value);
    }
    match &record.kind {
        ConstraintKind::Function { .. } => {}
        ConstraintKind::Slider {
            source,
            looping,
            additive,
        } => {
            values.extend([
                (SLIDER_LOOP.key, V::Bool(*looping)),
                (ADDITIVE.key, V::Bool(*additive)),
            ]);
            if let SliderSource::Bone {
                property,
                local,
                from,
                to,
                scale,
                ..
            } = source
            {
                values.extend([
                    (SLIDER_PROPERTY.key, choice(property)?),
                    (LOCAL_SOURCE.key, V::Bool(*local)),
                    (SLIDER_FROM.key, V::Float(*from as f32)),
                    (SLIDER_TO.key, V::Float(*to as f32)),
                    (SLIDER_SCALE.key, V::Float(*scale as f32)),
                ]);
            }
        }
        ConstraintKind::Ik { scale_y } => {
            values.insert(SCALE_Y_MODE.key, choice(scale_y)?);
        }
        ConstraintKind::Path {
            position_percent,
            spacing,
            rotation,
            offset,
        } => {
            values.extend([
                (PERCENT_POSITION.key, V::Bool(*position_percent)),
                (SPACING_MODE.key, choice(spacing)?),
                (ROTATION_MODE.key, choice(rotation)?),
                (ROTATION_OFFSET.key, V::Float(*offset)),
            ]);
        }
        ConstraintKind::Physics(config) => {
            values.extend([
                (RESPONSE_X.key, V::Float(config.translation[0])),
                (RESPONSE_Y.key, V::Float(config.translation[1])),
                (ROTATE.key, V::Float(config.rotate)),
                (SHEAR.key, V::Float(config.shear)),
                (SCALE.key, V::Float(config.scale)),
                (SCALE_Y_MODE.key, choice(config.scale_y)?),
                (FPS.key, V::Float(config.fps)),
                (LIMIT.key, V::Float(config.limit)),
                (REFERENCE_SCALE.key, V::Float(config.reference_scale)),
            ]);
        }
        ConstraintKind::Transform {
            local_source,
            local_target,
            additive,
            clamp,
            offsets,
            mappings,
        } => {
            values.extend([
                (LOCAL_SOURCE.key, V::Bool(*local_source)),
                (LOCAL_TARGET.key, V::Bool(*local_target)),
                (ADDITIVE.key, V::Bool(*additive)),
                (CLAMP.key, V::Bool(*clamp)),
            ]);
            for (index, value) in offsets.iter().enumerate() {
                values.insert(OFFSET.key.at(index), V::Float(*value));
            }
            for (index, map) in mappings.iter().enumerate() {
                values.extend([
                    (FROM.key.at(index), choice(map.from)?),
                    (TO.key.at(index), choice(map.to)?),
                    (ORIGIN.key.at(index), V::Float(map.origin)),
                    (MAPPED_OFFSET.key.at(index), V::Float(map.offset)),
                    (FACTOR.key.at(index), V::Float(map.scale)),
                    (MAXIMUM.key.at(index), V::Float(map.max)),
                ]);
            }
        }
    }
    Ok(values)
}

pub(crate) fn patch(record: &RigConstraint, patch: &PropertyPatch) -> Result<RigConstraint> {
    let mut next = record.clone();
    let channels = record.setup_channels();
    for (&key, value) in &patch.changes {
        if patch.expected.get(&key) == Some(value) {
            continue;
        }
        if key == SKELETAL_CONSTRAINT_NAME.key
            && let V::Text(name) = value
        {
            next.name.clone_from(name);
        } else if let Some((channel, _)) =
            channels.iter().find(|(c, _)| channel_spec(*c).key == key)
        {
            let number = match value {
                V::Bool(value) => f32::from(*value),
                V::Float(value) => *value,
                _ => bail!("Expected constraint scalar"),
            };
            next.setup.insert(*channel, number);
        } else {
            patch_solver(&mut next.kind, key, value)?;
        }
    }
    Ok(next)
}

fn parse_choice<T: serde::de::DeserializeOwned>(value: &str) -> Result<T> {
    Ok(T::deserialize(serde::de::value::StrDeserializer::<
        serde::de::value::Error,
    >::new(value))?)
}

fn patch_solver(kind: &mut ConstraintKind, key: PropertyKey, value: &V) -> Result<()> {
    let unavailable = || anyhow::anyhow!("Constraint field changed: {}", key.name());
    match kind {
        ConstraintKind::Function { .. } => return Err(unavailable()),
        ConstraintKind::Slider {
            source,
            looping,
            additive,
        } => match value {
            V::Bool(v) if key == SLIDER_LOOP.key => *looping = *v,
            V::Bool(v) if key == ADDITIVE.key => *additive = *v,
            value => {
                let SliderSource::Bone {
                    property,
                    local,
                    from,
                    to,
                    scale,
                    ..
                } = source
                else {
                    return Err(unavailable());
                };
                match value {
                    V::Text(v) if key == SLIDER_PROPERTY.key => *property = parse_choice(v)?,
                    V::Bool(v) if key == LOCAL_SOURCE.key => *local = *v,
                    V::Float(v) if key == SLIDER_FROM.key => *from = (*v).into(),
                    V::Float(v) if key == SLIDER_TO.key => *to = (*v).into(),
                    V::Float(v) if key == SLIDER_SCALE.key => *scale = (*v).into(),
                    _ => return Err(unavailable()),
                }
            }
        },
        ConstraintKind::Ik { scale_y } => match value {
            V::Text(value) if key == SCALE_Y_MODE.key => *scale_y = parse_choice(value)?,
            _ => return Err(unavailable()),
        },
        ConstraintKind::Path {
            position_percent,
            spacing,
            rotation,
            offset,
        } => match value {
            V::Bool(value) if key == PERCENT_POSITION.key => *position_percent = *value,
            V::Text(value) if key == SPACING_MODE.key => *spacing = parse_choice(value)?,
            V::Text(value) if key == ROTATION_MODE.key => *rotation = parse_choice(value)?,
            V::Float(value) if key == ROTATION_OFFSET.key => *offset = *value,
            _ => return Err(unavailable()),
        },
        ConstraintKind::Physics(config) => match value {
            V::Float(value) if key == RESPONSE_X.key => config.translation[0] = *value,
            V::Float(value) if key == RESPONSE_Y.key => config.translation[1] = *value,
            V::Float(value) if key == ROTATE.key => config.rotate = *value,
            V::Float(value) if key == SHEAR.key => config.shear = *value,
            V::Float(value) if key == SCALE.key => config.scale = *value,
            V::Text(value) if key == SCALE_Y_MODE.key => config.scale_y = parse_choice(value)?,
            V::Float(value) if key == FPS.key => config.fps = *value,
            V::Float(value) if key == LIMIT.key => config.limit = *value,
            V::Float(value) if key == REFERENCE_SCALE.key => config.reference_scale = *value,
            _ => return Err(unavailable()),
        },
        ConstraintKind::Transform {
            local_source,
            local_target,
            additive,
            clamp,
            offsets,
            mappings,
        } => match value {
            V::Bool(value) if key == LOCAL_SOURCE.key => *local_source = *value,
            V::Bool(value) if key == LOCAL_TARGET.key => *local_target = *value,
            V::Bool(value) if key == ADDITIVE.key => *additive = *value,
            V::Bool(value) if key == CLAMP.key => *clamp = *value,
            V::Float(value) if OFFSET.accepts(key) => {
                let slot = key
                    .index()
                    .and_then(|index| offsets.get_mut(index))
                    .ok_or_else(unavailable)?;
                *slot = *value;
            }
            _ => {
                let mapping = key
                    .index()
                    .and_then(|index| mappings.get_mut(index))
                    .ok_or_else(unavailable)?;
                match value {
                    V::Text(value) if FROM.accepts(key) => mapping.from = parse_choice(value)?,
                    V::Text(value) if TO.accepts(key) => mapping.to = parse_choice(value)?,
                    V::Float(value) if ORIGIN.accepts(key) => mapping.origin = *value,
                    V::Float(value) if MAPPED_OFFSET.accepts(key) => mapping.offset = *value,
                    V::Float(value) if FACTOR.accepts(key) => mapping.scale = *value,
                    V::Float(value) if MAXIMUM.accepts(key) => mapping.max = *value,
                    _ => return Err(unavailable()),
                }
            }
        },
    }
    Ok(())
}
