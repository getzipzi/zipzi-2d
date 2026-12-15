use super::regions::invalid;
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use zipzi_core::{skeleton::*, Status};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SourceConstraint {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    bones: Vec<String>,
    target: Option<String>,
    source: Option<String>,
    #[serde(default)]
    skin: bool,
    #[serde(default)]
    local_source: bool,
    #[serde(default)]
    local_target: bool,
    #[serde(default)]
    additive: bool,
    #[serde(default)]
    clamp: bool,
    #[serde(default)]
    zipzi_legacy_spine42: bool,
    #[serde(default, deserialize_with = "ordered_entries")]
    properties: Vec<(String, Property)>,
    #[serde(flatten)]
    params: Map<String, Value>,
}
#[derive(Deserialize)]
struct Property {
    #[serde(default)]
    offset: f32,
    #[serde(default, deserialize_with = "ordered_entries")]
    to: Vec<(String, Destination)>,
}
#[derive(Deserialize)]
struct Destination {
    #[serde(default)]
    offset: f32,
    max: Option<f32>,
    scale: Option<f32>,
}
pub(super) fn number(m: &Map<String, Value>, key: &str, default: f32) -> Result<f32, Status> {
    match m.get(key) {
        None => Ok(default),
        Some(Value::Bool(x)) => Ok(if *x { 1. } else { 0. }),
        Some(n) => n
            .as_f64()
            .map(|v| v as f32)
            .filter(|v| v.is_finite())
            .ok_or_else(|| invalid(key, "invalid numeric value")),
    }
}
pub(super) fn find_named<'a>(
    rig: &'a Skeleton,
    group: &str,
    name: &str,
) -> Option<&'a RigConstraint> {
    rig.constraints.iter().find(|constraint| {
        constraint.name == name
            && matches!(
                (group, &constraint.kind),
                ("slider", ConstraintKind::Slider { .. })
                    | ("ik", ConstraintKind::Ik { .. })
                    | ("transform", ConstraintKind::Transform { .. })
                    | ("path", ConstraintKind::Path { .. })
                    | ("physics", ConstraintKind::Physics(_))
            )
    })
}
fn property(s: &str) -> Result<TransformProperty, Status> {
    serde_json::from_value(Value::String(s.into()))
        .map_err(|_| invalid(s, "unknown transform property"))
}
impl SourceConstraint {
    pub(super) fn decode(
        self,
        rig: &Skeleton,
        reference_scale: f32,
        animations: &BTreeMap<String, String>,
    ) -> Result<RigConstraint, Status> {
        use ConstraintChannel as C;
        let bone = |s: &str| {
            rig.bones
                .iter()
                .find(|b| b.name == s)
                .map(|b| b.id.clone())
                .ok_or_else(|| invalid(&self.name, s))
        };
        let mut bones = self
            .bones
            .iter()
            .map(|s| bone(s))
            .collect::<Result<Vec<_>, _>>()?;
        let mut globals = vec![];
        let mut setup = BTreeMap::new();
        let mut param = |c, key, default| {
            let v = number(&self.params, key, default)?;
            setup.insert(c, v);
            Ok::<f32, Status>(v)
        };
        let (target, kind) = match self.kind.as_str() {
            "slider" => {
                let text = |key: &str| {
                    self.params
                        .get(key)
                        .and_then(Value::as_str)
                        .ok_or_else(|| invalid(&self.name, key))
                };
                let flag = |key: &str| match self.params.get(key) {
                    None => Ok(false),
                    Some(v) => v.as_bool().ok_or_else(|| invalid(&self.name, key)),
                };
                let number64 = |key: &str, default: f64| match self.params.get(key) {
                    None => Ok(default),
                    Some(v) => v
                        .as_f64()
                        .filter(|v| v.is_finite())
                        .ok_or_else(|| invalid(&self.name, key)),
                };
                let animation = text("animation")?;
                let target = animations.get(animation).ok_or_else(|| {
                    invalid(&self.name, &format!("missing slider animation {animation}"))
                })?;
                let source = if self.params.contains_key("bone") {
                    SliderSource::Bone {
                        bone: bone(text("bone")?)?,
                        property: property(text("property")?)?,
                        local: flag("local")?,
                        from: number64("from", 0.)?,
                        to: number64("to", 0.)?,
                        scale: number64("scale", 1.)?,
                        max: self
                            .params
                            .contains_key("max")
                            .then(|| number64("max", 0.))
                            .transpose()?,
                    }
                } else {
                    SliderSource::Manual
                };
                param(C::Mix, "mix", 1.)?;
                param(C::Time, "time", 0.)?;
                (
                    target.clone(),
                    ConstraintKind::Slider {
                        source,
                        looping: flag("loop")?,
                        additive: self.additive,
                    },
                )
            }
            "ik" => {
                param(C::Mix, "mix", 1.)?;
                param(C::Softness, "softness", 0.)?;
                param(C::BendPositive, "bendPositive", 1.)?;
                param(C::Compress, "compress", 0.)?;
                param(C::Stretch, "stretch", 0.)?;
                let mode = self
                    .params
                    .get("scaleY")
                    .map(|v| serde_json::from_value(v.clone()))
                    .transpose()
                    .map_err(|e| invalid(&self.name, &e.to_string()))?
                    .unwrap_or_default();
                (
                    bone(self.target.as_deref().unwrap_or(""))?,
                    ConstraintKind::Ik { scale_y: mode },
                )
            }
            "physics" => {
                let id = bone(
                    self.params
                        .get("bone")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                )?;
                bones = vec![id.clone()];
                for (ch, k, d) in [
                    (C::Mix, "mix", 1.),
                    (C::Inertia, "inertia", 0.5),
                    (C::Mass, "mass", 1.),
                    (C::Damping, "damping", 0.85),
                    (C::Strength, "strength", 100.),
                    (C::Wind, "wind", 0.),
                    (C::Gravity, "gravity", 0.),
                ] {
                    param(ch, k, d)?;
                    if self
                        .params
                        .get(&format!("{k}Global"))
                        .and_then(Value::as_bool)
                        == Some(true)
                    {
                        globals.push(ch);
                    }
                }
                let get = |key, default| number(&self.params, key, default);
                let scale_y = self
                    .params
                    .get("scaleY")
                    .map(|v| serde_json::from_value(v.clone()))
                    .transpose()
                    .map_err(|e| invalid(&self.name, &e.to_string()))?
                    .unwrap_or_default();
                (
                    id,
                    ConstraintKind::Physics(PhysicsConfig {
                        translation: [get("x", 0.)?, get("y", 0.)?],
                        rotate: get("rotate", 0.)?,
                        shear: get("shearX", 0.)?,
                        scale: get("scaleX", 0.)?,
                        scale_y,
                        limit: get("limit", 5000.)?,
                        fps: get("fps", 60.)?,
                        reference_scale,
                    }),
                )
            }
            "path" => {
                param(C::Position, "position", 0.)?;
                param(C::Spacing, "spacing", 0.)?;
                param(C::MixRotate, "mixRotate", 1.)?;
                let x = param(C::MixX, "mixX", 1.)?;
                param(C::MixY, "mixY", x)?;
                let slot = self
                    .params
                    .get("slot")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let slot = rig
                    .slots
                    .iter()
                    .find(|s| s.name == slot)
                    .ok_or_else(|| invalid(&self.name, "unknown path target slot"))?;
                let position_percent = match self
                    .params
                    .get("positionMode")
                    .and_then(Value::as_str)
                    .unwrap_or("percent")
                {
                    "percent" => true,
                    "fixed" => false,
                    k => return Err(invalid(&self.name, k)),
                };
                let parse = |key: &str, default: &str| {
                    self.params
                        .get(key)
                        .cloned()
                        .unwrap_or_else(|| Value::String(default.into()))
                };
                (
                    slot.id.clone(),
                    ConstraintKind::Path {
                        position_percent,
                        spacing: serde_json::from_value(parse("spacingMode", "length"))
                            .map_err(|e| invalid(&self.name, &e.to_string()))?,
                        rotation: serde_json::from_value(parse("rotateMode", "tangent"))
                            .map_err(|e| invalid(&self.name, &e.to_string()))?,
                        offset: number(&self.params, "rotation", 0.)?,
                    },
                )
            }
            "transform" => {
                param(C::MixRotate, "mixRotate", 1.)?;
                let x = param(C::MixX, "mixX", 1.)?;
                param(C::MixY, "mixY", x)?;
                let sx = param(C::MixScaleX, "mixScaleX", 1.)?;
                param(C::MixScaleY, "mixScaleY", sx)?;
                param(C::MixShearY, "mixShearY", 1.)?;
                let mut offsets = [0.; 6];
                for (i, k) in ["rotation", "x", "y", "scaleX", "scaleY", "shearY"]
                    .iter()
                    .enumerate()
                {
                    offsets[i] = number(&self.params, k, 0.)?;
                }
                let mut mappings = vec![];
                for (from, prop) in self.properties {
                    for (to, dest) in prop.to {
                        mappings.push(TransformMapping {
                            from: property(&from)?,
                            to: property(&to)?,
                            origin: prop.offset,
                            offset: dest.offset,
                            max: dest.max.unwrap_or(1.),
                            scale: dest.scale.unwrap_or(1.),
                        });
                    }
                }
                (
                    bone(self.source.as_deref().unwrap_or(""))?,
                    ConstraintKind::Transform {
                        local_source: self.local_source,
                        local_target: self.local_target,
                        additive: self.additive,
                        clamp: self.clamp,
                        offsets,
                        mappings,
                    },
                )
            }
            k => {
                return Err(Status::error(
                    "UNSUPPORTED_SPINE_FEATURE",
                    format!("constraint {}: {k}", self.name),
                ));
            }
        };
        Ok(RigConstraint {
            id: uuid::Uuid::new_v4().to_string(),
            name: self.name,
            target,
            bones,
            kind,
            setup,
            globals,
            skin_required: self.skin,
            legacy_spine_42: self.zipzi_legacy_spine42,
        })
    }
}

// From/to entries can write the same destination. Keep the exported order.
fn ordered_entries<'de, D, T>(d: D) -> Result<Vec<(String, T)>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Entries<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Entries<T> {
        type Value = Vec<(String, T)>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an ordered property map")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut out = vec![];
            while let Some(entry) = map.next_entry()? {
                out.push(entry);
            }
            Ok(out)
        }
    }
    d.deserialize_map(Entries(std::marker::PhantomData))
}
