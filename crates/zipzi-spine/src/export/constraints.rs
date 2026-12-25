use super::*;
use crate::properties::{FromProperty, Ordered, Properties};
use zipzi_core::skeleton::SliderSource;
pub(super) fn kind(kind: &ConstraintKind) -> &'static str {
    match kind {
        ConstraintKind::Function { .. } => "function",
        ConstraintKind::Ik { .. } => "ik",
        ConstraintKind::Transform { .. } => "transform",
        ConstraintKind::Path { .. } => "path",
        ConstraintKind::Physics(_) => "physics",
        ConstraintKind::Slider { .. } => "slider",
    }
}
pub(super) fn field<T: serde::Serialize>(key: T) -> String {
    json!(key).as_str().expect("string enum").into()
}
pub(super) fn encode(
    doc: &DocumentState,
    data: &mut Value,
) -> Result<HashMap<String, Properties>, EncodeError> {
    let mut properties = HashMap::new();
    let mut constraints = Vec::new();
    let mut reference = None;
    for id in doc.skeletal_constraint_order() {
        let c = doc.skeletal_constraint(id).unwrap();
        let mut v = json!({"name":c.name,"type":kind(&c.kind),"skin":c.skin_required,"bones":c.bones.iter().map(|id|&doc.bone(id).unwrap().name).collect::<Vec<_>>()});
        for (key, value) in &c.setup {
            v[field(key)] = if matches!(
                key,
                ConstraintChannel::BendPositive
                    | ConstraintChannel::Stretch
                    | ConstraintChannel::Compress
            ) {
                json!(*value != 0.)
            } else {
                json!(value)
            };
        }
        match &c.kind {
            ConstraintKind::Function { .. } => {
                return Err(problem(
                    id,
                    "Ordered Function steps cannot be exported to Spine",
                ))
            }
            ConstraintKind::Slider {
                source,
                looping,
                additive,
            } => {
                v.as_object_mut().unwrap().remove("bones");
                v["animation"] = json!(
                    doc.motion(&c.target)
                        .ok_or_else(|| problem(id, "Missing Slider motion"))?
                        .name
                );
                v["loop"] = json!(looping);
                v["additive"] = json!(additive);
                v["mix"] = json!(c.setup.get(&ConstraintChannel::Mix).copied().unwrap_or(0.));
                if let SliderSource::Bone {
                    bone,
                    property,
                    local,
                    from,
                    to,
                    scale,
                    max,
                } = source
                {
                    v["bone"] = json!(
                        doc.bone(bone)
                            .ok_or_else(|| problem(id, "Missing Slider bone"))?
                            .name
                    );
                    v["property"] = json!(property);
                    v["local"] = json!(local);
                    v["from"] = json!(from);
                    v["to"] = json!(to);
                    v["scale"] = json!(scale);
                    if let Some(max) = max {
                        v["max"] = json!(max);
                    }
                }
            }
            ConstraintKind::Ik { scale_y } => {
                v["target"] = json!(doc.bone(&c.target).unwrap().name);
                v["scaleY"] = json!(scale_y);
            }
            ConstraintKind::Path {
                position_percent,
                spacing,
                rotation,
                offset,
            } => {
                v["slot"] = json!(doc.slot(&c.target).unwrap().name);
                v["positionMode"] = json!(if *position_percent {
                    "percent"
                } else {
                    "fixed"
                });
                v["spacingMode"] = json!(spacing);
                v["rotateMode"] = json!(rotation);
                v["rotation"] = json!(offset);
            }
            ConstraintKind::Physics(p) => {
                if reference
                    .replace(p.reference_scale)
                    .is_some_and(|r| r != p.reference_scale)
                {
                    return Err(problem(
                        id,
                        "Physics constraints must share the skeleton reference scale",
                    ));
                }
                v["bone"] = json!(doc.bone(&c.target).unwrap().name);
                for (key, value) in [
                    ("x", p.translation[0]),
                    ("y", p.translation[1]),
                    ("rotate", p.rotate),
                    ("scaleX", p.scale),
                    ("shearX", p.shear),
                    ("limit", p.limit),
                    ("fps", p.fps),
                ] {
                    v[key] = json!(value);
                }
                v["scaleY"] = json!(p.scale_y);
                for key in &c.globals {
                    v[format!("{}Global", field(key))] = json!(true);
                }
            }
            ConstraintKind::Transform {
                local_source,
                local_target,
                additive,
                clamp,
                offsets,
                mappings,
            } => {
                v["source"] = json!(doc.bone(&c.target).unwrap().name);
                for (k, x) in [
                    ("localSource", local_source),
                    ("localTarget", local_target),
                    ("additive", additive),
                    ("clamp", clamp),
                ] {
                    v[k] = json!(x);
                }
                for (k, x) in ["rotation", "x", "y", "scaleX", "scaleY", "shearY"]
                    .into_iter()
                    .zip(offsets)
                {
                    v[k] = json!(x);
                }
                let mut ordered = Ordered(Vec::<(String, FromProperty)>::new());
                for m in mappings {
                    let from = field(m.from);
                    let to = field(m.to);
                    if ordered.0.last().is_none_or(|p| p.0 != from) {
                        if ordered.0.iter().any(|p| p.0 == from) {
                            return Err(problem(id,"Interleaved source properties cannot preserve transform mapping order"));
                        }
                        ordered.0.push((
                            from,
                            FromProperty {
                                offset: m.origin,
                                to: Ordered(Vec::new()),
                            },
                        ));
                    }
                    let property = &mut ordered.0.last_mut().unwrap().1;
                    if property.offset != m.origin || property.to.0.iter().any(|p| p.0 == to) {
                        return Err(problem(
                            id,
                            "Transform mapping has conflicting property offsets or targets",
                        ));
                    }
                    property
                        .to
                        .0
                        .push((to, json!({"offset":m.offset,"scale":m.scale,"max":m.max})));
                }
                properties.insert(c.name.clone(), ordered);
            }
        }
        constraints.push(v);
    }
    if let Some(r) = reference {
        data["skeleton"]["referenceScale"] = json!(r);
    }
    data["constraints"] = json!(constraints);
    Ok(properties)
}

/// Keep editable constraints in the runtime that supports their applied-local semantics.
pub(super) fn encode_legacy_42(rig: &Skeleton, mut root: Value) -> Result<String, EncodeError> {
    let check = |id: &str, feature: &str| {
        problem(
            id,
            &format!("{feature} cannot be written to the required Spine 4.2 format"),
        )
    };
    for member in rig.members() {
        if member.control().is_some_and(|shape| {
            matches!(
                shape.kind,
                ControlKind::Clipping { convex: true, .. }
                    | ControlKind::Clipping { inverse: true, .. }
            )
        }) {
            return Err(check(member.target_id(), "Convex or inverse clipping"));
        }
    }
    let list = root
        .as_object_mut()
        .and_then(|data| data.remove("constraints"))
        .and_then(|list| match list {
            Value::Array(list) => Some(list),
            _ => None,
        })
        .expect("encoded constraints");
    use TransformProperty::*;
    let legacy_order = [Rotate, X, Y, ScaleX, ScaleY, ShearY];
    for (order, (constraint, mut json)) in rig.constraints.iter().zip(list).enumerate() {
        let fields = json.as_object_mut().expect("encoded constraint");
        fields.remove("type");
        fields.insert("order".into(), json!(order));
        match &constraint.kind {
            ConstraintKind::Function { .. } => {
                return Err(check(
                    &constraint.id,
                    "Ordered Function steps cannot be exported to Spine",
                ))
            }
            ConstraintKind::Slider { .. } => {
                return Err(check(&constraint.id, "Slider requires Spine 4.3"))
            }
            ConstraintKind::Ik { scale_y } => {
                if *scale_y == ScaleYMode::Volume {
                    return Err(check(&constraint.id, "Volume-preserving IK"));
                }
                fields.remove("scaleY");
                fields.insert("uniform".into(), json!(*scale_y == ScaleYMode::Uniform));
            }
            ConstraintKind::Transform {
                local_source,
                local_target,
                additive,
                clamp,
                mappings,
                ..
            } => {
                if local_source != local_target
                    || *clamp
                    || mappings.len() != legacy_order.len()
                    || mappings.iter().zip(legacy_order).any(|(map, prop)| {
                        map.from != prop
                            || map.to != prop
                            || map.origin != 0.
                            || map.offset != 0.
                            || map.scale != 1.
                    })
                {
                    return Err(check(&constraint.id, "Transform property mappings"));
                }
                let source = fields.remove("source").expect("encoded transform source");
                fields.insert("target".into(), source);
                fields.insert("local".into(), json!(local_target));
                fields.insert("relative".into(), json!(additive));
                for field in ["localSource", "localTarget", "additive", "clamp"] {
                    fields.remove(field);
                }
            }
            ConstraintKind::Path { .. } => {
                let slot = fields.remove("slot").expect("encoded path slot");
                fields.insert("target".into(), slot);
            }
            ConstraintKind::Physics(physics) => {
                if physics.scale_y != ScaleYMode::None {
                    return Err(check(&constraint.id, "Y-axis physics scaling"));
                }
                fields.remove("scaleY");
            }
        }
        let group = &mut root[kind(&constraint.kind)];
        if group.is_null() {
            *group = json!([]);
        }
        group
            .as_array_mut()
            .expect("encoded constraint group")
            .push(json);
    }
    Ok(root.to_string())
}
