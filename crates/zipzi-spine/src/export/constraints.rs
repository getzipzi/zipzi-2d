use super::*;
use crate::properties::{FromProperty, Ordered, Properties};
pub(super) fn kind(kind: &ConstraintKind) -> &'static str {
    match kind {
        ConstraintKind::Ik { .. } => "ik",
        ConstraintKind::Transform { .. } => "transform",
        ConstraintKind::Path { .. } => "path",
        ConstraintKind::Physics(_) => "physics",
    }
}
pub(super) fn field<T: serde::Serialize>(key: T) -> String {
    json!(key).as_str().expect("string enum").into()
}
pub(super) fn encode(
    doc: &DocumentState,
    data: &mut Value,
) -> Result<HashMap<String, Properties>, Status> {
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
