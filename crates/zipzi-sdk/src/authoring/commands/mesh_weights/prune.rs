use super::*;
use zipzi_core::state::DocumentState;

pub(super) fn clean(
    doc: &DocumentState,
    id: &str,
    original: &MeshSkinning,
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
    let allowed =
        restrict_to_bones.map(|bones| bones.iter().map(String::as_str).collect::<HashSet<_>>());
    if let Some(bones) = &allowed {
        if bones.is_empty() || bones.iter().any(|id| doc.bone(id).is_none()) {
            return Err(Status::error("INVALID_BIND_BONE", "Choose existing bones"));
        }
    }
    let selected = selection.map(|ids| ids.iter().copied().collect::<HashSet<_>>());
    if let Some(ids) = &selected {
        if ids.is_empty() {
            return Ok(original.clone());
        }
        let vertices: HashSet<_> = original.vertices.iter().map(|v| v.vertex_id).collect();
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
    // Keep dormant Warp bind coordinates for repainting. A bone with no
    // remaining positive weights can be removed from the entire lattice.
    let warp = doc.transform(id).is_some();
    let preserve_layout = doc
        .slot_member(id)
        .is_some_and(|(_, m)| doc.member_has_animated_positions(m))
        || doc.skeletal_motions().any(|m| {
            m.channels
                .deforms
                .get(id)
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
        if !preserve_layout && !warp {
            v.influences.retain(|i| i.bind.weight > 0.);
        }
    }
    if warp {
        let mut active = HashSet::new();
        for v in &skin.vertices {
            control.check()?;
            let untouched = selected
                .as_ref()
                .is_some_and(|ids| !ids.contains(&v.vertex_id));
            for i in &v.influences {
                if (untouched || i.bind.weight > 0.) && !active.contains(&i.bind.bone_id) {
                    active.insert(i.bind.bone_id.clone());
                }
            }
        }
        for v in &mut skin.vertices {
            control.check()?;
            if selected
                .as_ref()
                .is_none_or(|ids| ids.contains(&v.vertex_id))
            {
                v.influences.retain(|i| active.contains(&i.bind.bone_id));
            }
        }
    }
    Ok(skin)
}
