use super::*;
use zipzi_core::{state::DocumentState, Mesh};

pub(super) fn clean(
    doc: &DocumentState,
    mesh: &Mesh,
    selection: Option<&[VertexId]>,
    max_influences: Option<usize>,
    threshold: f32,
    restrict_to_bones: Option<&[String]>,
    budget: &mut usize,
    control: &ConversionControl,
) -> Result<MeshSkinning, Status> {
    if max_influences == Some(0) || !(0.0..=1.0).contains(&threshold) {
        return Err(Status::error(
            "INVALID_WEIGHT_INPUT",
            "Use a positive influence limit and threshold in [0,1]",
        ));
    }
    let original = mesh
        .skinning
        .as_deref()
        .ok_or_else(|| Status::error("MISSING_SKINNING", &mesh.id))?;
    let allowed =
        restrict_to_bones.map(|bones| bones.iter().map(String::as_str).collect::<HashSet<_>>());
    if let Some(bones) = &allowed {
        if bones.is_empty()
            || bones.iter().any(|id| {
                !doc.bone_record(id)
                    .is_some_and(|b| b.part_id.as_str() == mesh.part_id)
            })
        {
            return Err(Status::error(
                "INVALID_BIND_BONE",
                "Choose bones in the mesh's Part",
            ));
        }
    }
    let selected = selection.map(|ids| ids.iter().copied().collect::<HashSet<_>>());
    if let Some(ids) = &selected {
        if ids.is_empty() {
            return Ok(original.clone());
        }
        let vertices: HashSet<_> = mesh.vertex_ids.iter().copied().collect();
        if let Some(id) = ids.iter().find(|id| !vertices.contains(id)) {
            return Err(Status::error("MISSING_VERTEX", id.to_string()));
        }
    }
    for vertex in &original.vertices {
        control.check()?;
        for influence in &vertex.influences {
            charge_binding(
                budget,
                size_of::<MeshSkinInfluence>() + size_of::<usize>() + influence.bind.bone_id.len(),
            )?;
        }
    }
    // Packed timelines index ordered influences. Native deform keys can also
    // address their stable IDs. A zero weight leaves both representations valid.
    let preserve_layout = doc
        .slot_member(&mesh.id)
        .is_some_and(|(_, m)| doc.member_has_animated_positions(m))
        || doc.skeletal_motions().any(|m| {
            m.channels
                .deforms
                .get(&mesh.id)
                .is_some_and(|t| t.keys.iter().any(|k| k.influence_offsets.is_some()))
        });
    let mut skin = original.clone();
    for v in skin.vertices.iter_mut() {
        control.check()?;
        if selected
            .as_ref()
            .is_some_and(|ids| !ids.contains(&v.vertex_id))
        {
            continue;
        }
        let mut ranked: Vec<_> = v
            .influences
            .iter()
            .enumerate()
            .filter(|(_, i)| {
                i.bind.weight > 0.
                    && allowed
                        .as_ref()
                        .is_none_or(|bones| bones.contains(i.bind.bone_id.as_str()))
            })
            .map(|(i, _)| i)
            .collect();
        ranked.sort_unstable_by(|&a, &b| {
            v.influences[b]
                .bind
                .weight
                .total_cmp(&v.influences[a].bind.weight)
                .then_with(|| v.influences[a].id.cmp(&v.influences[b].id))
        });
        if ranked.is_empty() {
            return Err(Status::error(
                "NO_ELIGIBLE_BONE_WEIGHT",
                format!(
                    "Vertex {} has no positive weight on an eligible bone",
                    v.vertex_id
                ),
            ));
        }
        let above = ranked.partition_point(|&i| v.influences[i].bind.weight >= threshold);
        ranked.truncate(above.max(1).min(max_influences.unwrap_or(usize::MAX)));
        let sum: f64 = ranked
            .iter()
            .map(|&i| f64::from(v.influences[i].bind.weight))
            .sum();
        ranked.sort_unstable();
        let mut keep = ranked.into_iter().peekable();
        for (i, influence) in v.influences.iter_mut().enumerate() {
            if keep.next_if_eq(&i).is_some() {
                if (sum - 1.).abs() > f64::from(f32::EPSILON) {
                    influence.bind.weight = (f64::from(influence.bind.weight) / sum) as f32;
                }
            } else {
                influence.bind.weight = 0.;
            }
        }
        if !preserve_layout {
            v.influences.retain(|i| i.bind.weight > 0.);
        }
    }
    Ok(skin)
}
