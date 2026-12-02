use super::*;

fn number(key: &Value, name: &str, default: f64) -> Result<f64, Status> {
    key.get(name).map_or(Ok(default), |v| {
        v.as_f64().ok_or_else(|| invalid(name, "expected number"))
    })
}
fn component(key: &Value, field: &str, default: f64) -> Result<f64, Status> {
    if let Some((property, channel)) = field.split_once('.') {
        let offset = match channel {
            "r" => 0,
            "g" => 2,
            "b" => 4,
            "a" => 6,
            _ => unreachable!("unknown color component"),
        };
        let byte = key[property]
            .as_str()
            .and_then(|hex| hex.get(offset..offset + 2))
            .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            .ok_or_else(|| invalid(property, "invalid hex color"))?;
        return Ok(f64::from(byte) / 255.);
    }
    match field {
        "progress" => Ok(default),
        "mixY" => number(key, "mixY", number(key, "mixX", default)?),
        "mixScaleY" => number(key, "mixScaleY", number(key, "mixScaleX", default)?),
        _ => number(key, field, default),
    }
}
// Older files use one normalized easing curve for all components. Each native
// 4.x handle is an absolute (time, value) pair for one specific component.
fn handles(keys: &mut [Value], fields: &[(&str, f64)]) -> Result<(), Status> {
    for i in 0..keys.len() {
        let Some(curve) = keys[i].get("curve") else {
            continue;
        };
        if curve.is_string() {
            continue;
        }
        let controls = if let Some(list) = curve.as_array() {
            if list.len() != 4 {
                return Err(invalid("curve", "expected four normalized controls"));
            }
            let mut out = [0.; 4];
            for (j, n) in list.iter().enumerate() {
                out[j] = n
                    .as_f64()
                    .ok_or_else(|| invalid("curve", "invalid control"))?;
            }
            out
        } else {
            [
                number(&keys[i], "curve", 0.)?,
                number(&keys[i], "c2", 0.)?,
                number(&keys[i], "c3", 1.)?,
                number(&keys[i], "c4", 1.)?,
            ]
        };
        let k = keys[i]
            .as_object_mut()
            .ok_or_else(|| invalid("curve", "invalid key"))?;
        for n in ["c2", "c3", "c4", "curve"] {
            k.remove(n);
        }
        let Some(end) = keys.get(i + 1) else { continue };
        let start = &keys[i];
        let t = number(start, "time", 0.)?;
        let dt = number(end, "time", 0.)? - t;
        let mut absolute = Vec::new();
        for &(field, default) in fields {
            let a = component(start, field, default)?;
            let b = component(end, field, if field == "progress" { 1. } else { default })?;
            for [time, value] in controls.as_chunks::<2>().0 {
                absolute.extend([t + time * dt, a + value * (b - a)]);
            }
        }
        keys[i]["curve"] = json!(absolute);
    }
    Ok(())
}

pub(super) fn animation(a: &mut Obj, v: u8) -> Result<(), Status> {
    rename(a, "draworder", "drawOrder")?;
    rename(a, "paths", "path")?;
    if let Some(mut skins) = a.remove("deform") {
        for slots in object(&mut skins, "deform")?.values_mut() {
            for attachments in object(slots, "deform slots")?.values_mut() {
                for timeline in object(attachments, "deform attachments")?.values_mut() {
                    if v < 40 {
                        handles(array(timeline, "deform keys")?, &[("progress", 0.)])?;
                    }
                    *timeline = json!({"deform":timeline.take()});
                }
            }
        }
        if a.insert("attachments".into(), skins).is_some() {
            return Err(invalid("deform", "mixed attachment timelines"));
        }
    }
    if v >= 40 {
        return Ok(());
    }
    groups(a, "bones", |bone, timelines| {
        for (kind, keys) in object(timelines, bone)? {
            let keys = array(keys, kind)?;
            let fields = match kind.as_str() {
                "rotate" => {
                    let mut previous = 0.;
                    let mut direction = 0.;
                    for (i, k) in keys.iter_mut().enumerate() {
                        let value = number(k, "angle", 0.)?;
                        let mut delta = (value - previous) % 360.;
                        if delta > 180. {
                            delta -= 360.;
                        } else if delta < -180. {
                            delta += 360.;
                        }
                        if v == 38 {
                            // Spine 3.8 treats an exact positive half-turn as negative.
                            if delta == 180. {
                                delta = -180.;
                            }
                        } else if (delta.abs() - 180.).abs() < 0.0001 {
                            delta = if direction < 0. { -180. } else { 180. };
                        }
                        previous = if i == 0 { value } else { previous + delta };
                        if i != 0 && delta.abs() > 0.0001 {
                            direction = delta;
                        }
                        object(k, "rotate")?.remove("angle");
                        k["value"] = json!(previous);
                    }
                    &[("value", 0.)][..]
                }
                "scale" => {
                    if v < 38 {
                        for k in &mut *keys {
                            let o = object(k, kind)?;
                            for axis in ["x", "y"] {
                                o.entry(axis).or_insert(json!(0.));
                            }
                        }
                    }
                    &[("x", 1.), ("y", 1.)]
                }
                "translate" | "shear" => &[("x", 0.), ("y", 0.)],
                _ => continue,
            };
            handles(keys, fields)?;
        }
        Ok(())
    })?;
    groups(a, "slots", |slot, v| {
        let o = object(v, slot)?;
        rename(o, "color", "rgba")?;
        rename(o, "twoColor", "rgba2")?;
        if let Some(keys) = o.get_mut("rgba") {
            handles(
                array(keys, "rgba")?,
                &[
                    ("color.r", 1.),
                    ("color.g", 1.),
                    ("color.b", 1.),
                    ("color.a", 1.),
                ],
            )?;
        }
        if let Some(keys) = o.get_mut("rgba2") {
            handles(
                array(keys, "rgba2")?,
                &[
                    ("light.r", 1.),
                    ("light.g", 1.),
                    ("light.b", 1.),
                    ("light.a", 1.),
                    ("dark.r", 0.),
                    ("dark.g", 0.),
                    ("dark.b", 0.),
                ],
            )?;
        }
        Ok(())
    })?;
    groups(a, "ik", |name, keys| {
        handles(array(keys, name)?, &[("mix", 1.), ("softness", 0.)])
    })?;
    groups(a, "transform", |name, keys| {
        let keys = array(keys, name)?;
        for k in &mut *keys {
            mix(object(k, name)?)?;
        }
        handles(
            keys,
            &[
                ("mixRotate", 1.),
                ("mixX", 1.),
                ("mixY", 1.),
                ("mixScaleX", 1.),
                ("mixScaleY", 1.),
                ("mixShearY", 1.),
            ],
        )
    })?;
    groups(a, "path", |name, tracks| {
        for (kind, keys) in object(tracks, name)? {
            let keys = array(keys, kind)?;
            if kind == "mix" {
                for k in &mut *keys {
                    mix(object(k, kind)?)?;
                }
                handles(keys, &[("mixRotate", 1.), ("mixX", 1.), ("mixY", 1.)])?;
            } else if kind == "position" || kind == "spacing" {
                for k in &mut *keys {
                    rename(object(k, kind)?, kind, "value")?;
                }
                handles(keys, &[("value", 0.)])?;
            }
        }
        Ok(())
    })
}
