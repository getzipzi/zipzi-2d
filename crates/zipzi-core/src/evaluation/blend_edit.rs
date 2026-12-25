use super::*;
use crate::{state::DocumentState, BlendShapeBinding, Status};

/// Resolve the writable BlendShape key at evaluated parameter values. An
/// explicitly selected neutral sample selects the underlying ordinary shape.
/// A binding hint suppresses implicit selection of an unrelated contribution.
pub fn resolve_blend_edit_target<'a>(
    doc: &'a DocumentState,
    target: &str,
    values: &PreviewValues,
    binding: Option<&str>,
    parameter: Option<&str>,
) -> Result<Option<(&'a BlendShapeBinding, usize, f32)>, Status> {
    if doc.mesh(target).is_none()
        && doc.transform(target).is_none()
        && doc.glue(target).is_none()
        && doc.part(target).is_none()
        && doc.offscreen(target).is_none()
    {
        return Err(Status::error("MISSING_OBJECT", target));
    }
    let mut contributors = Vec::new();
    for b in doc
        .blend_bindings_for_target(target)
        .filter(|b| doc.blend_binding_active(b))
    {
        let table = doc.blend_key_table(&b.key_table_id).unwrap();
        let p = doc.parameter(&table.parameter_id).unwrap();
        let value = values.get(&p.id).copied().unwrap_or(p.default_value);
        // Blend tables interpolate without an epsilon snap. Check the raw
        // coordinate before applying constraints, which can attenuate a hit.
        let exact =
            selection::stored_sample(&table.keys, value).filter(|&slot| table.keys[slot] == value);
        let effective = evaluate_blend_binding(doc, values, b);
        let explicit = parameter == Some(&p.id) || parameter.is_none() && binding == Some(&b.id);
        if explicit {
            let slot = exact.ok_or_else(|| {
                Status::error("BLEND_SAMPLE_REQUIRED", format!(
                    "Set \"{}\" ({value}) to a stored BlendShape keyform before editing this object", p.name
                ))
            })?;
            if slot == table.base_key_idx {
                return Ok(None);
            }
            return checked_target(b, slot, &effective, &p.name);
        }
        if !effective.is_empty() {
            contributors.push((b, exact, effective, &p.name, value));
        }
    }
    if contributors.is_empty() {
        return Ok(None);
    }
    if binding.is_none() {
        if let [(b, Some(slot), weights, name, _)] = contributors.as_slice() {
            return checked_target(b, *slot, weights, name);
        }
    }
    let names = contributors
        .iter()
        .map(|(_, _, _, name, value)| format!("\"{name}\" ({value})"))
        .collect::<Vec<_>>()
        .join(", ");
    Err(Status::error(
        "BLEND_TARGET_REQUIRED",
        format!("Select a BlendShape keyform for {names} before editing this object"),
    ))
}

fn checked_target<'a>(
    binding: &'a BlendShapeBinding,
    slot: usize,
    weights: &[(usize, f32)],
    name: &str,
) -> Result<Option<(&'a BlendShapeBinding, usize, f32)>, Status> {
    let weight = weights
        .iter()
        .find(|(i, _)| *i == slot)
        .map_or(0., |(_, w)| *w);
    if weight < 0.05 {
        return Err(Status::error("WEAK_BLEND_INFLUENCE", format!("BlendShape \"{name}\" has insufficient effective influence ({weight}); adjust its constraints before editing")));
    }
    Ok(Some((binding, slot, weight)))
}
