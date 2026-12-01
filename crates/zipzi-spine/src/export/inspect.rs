use super::*;
pub(super) fn check(doc: &DocumentState) -> Result<(), Status> {
    let mut issues = Vec::new();
    let mut add = |id: &str, reason: String| issues.push(format!("{id}: {reason}"));
    for (ids, reason) in [
        (doc.glue_order(), "Cubism Glue"),
        (doc.offscreen_order(), "Offscreen composition"),
        (doc.binding_order(), "Parameterized mesh keyforms"),
        (doc.blend_binding_order(), "BlendShape binding"),
    ] {
        for id in ids {
            add(id, reason.into());
        }
    }
    for id in doc.scene_binding_order() {
        let b = doc.scene_binding(id).unwrap();
        add(
            id,
            format!("Parameter binding drives {}", b.track.target_id()),
        );
    }
    for id in doc.mesh_order() {
        let m = doc.mesh(id).unwrap();
        if let Some(t) = doc.transform(m.parent()) {
            add(
                id,
                format!(
                    "Mesh '{}' depends on deformer '{}' ({})",
                    m.name, t.name, t.id
                ),
            );
        }
        if !m.masks.is_empty()
            || m.inverted_mask
            || m.raw_blend_mode.is_some()
            || m.appearance.screen != [0.; 3]
        {
            add(id, "Mask, screen color or extended blend mode".into());
        }
        if !m
            .texture_asset_id
            .resolved_id()
            .is_some_and(|id| doc.has_image_content(id))
        {
            add(id, "Missing texture image".into());
        }
        if let Some((s, memb)) = doc.slot_member(id) {
            if memb.sequence().is_some() || memb.timeline_source().is_some() {
                add(id, "Sequence or linked timeline".into());
            }
            if m.skinning.is_none() && m.parent() != s.bone_id {
                add(
                    id,
                    format!(
                        "Rigid geometry parent '{}' differs from slot bone {}",
                        m.parent(),
                        s.bone_id
                    ),
                );
            }
        }
        if let Some(part) = doc.part(&m.part_id) {
            let mut p = Some(part);
            while let Some(part) = p {
                if !part.enabled {
                    add(id, format!("Disabled parent part {}", part.id));
                    break;
                }
                p = doc.part(&part.parent_id);
            }
        }
    }
    let mut names = HashMap::new();
    for id in doc.slot_order() {
        let s = doc.slot(id).unwrap();
        if let Some(other) = names.insert(s.name.clone(), id) {
            add(id, format!("Duplicate slot name with {other}"));
        }
        let mut modes = s
            .members
            .iter()
            .filter_map(|m| doc.mesh(m.target_id()))
            .map(|m| m.blend_mode);
        if let Some(mode) = modes.next() {
            if modes.any(|m| mode != m) {
                add(id, "Slot members require different blend modes".into());
            }
        }
        if s.legacy_attachment_ties && s.members.len() > 1 {
            add(id, "Attachment selection can change draw order ties".into());
        }
    }
    for id in doc
        .mesh_order()
        .iter()
        .filter(|id| doc.slot_member(id).is_none())
    {
        let m = doc.mesh(id).unwrap();
        let name = if m.name.is_empty() {
            format!("mesh-{id}")
        } else {
            m.name.clone()
        };
        if let Some(other) = names.insert(name, id) {
            add(id, format!("Duplicate generated slot name with {other}"));
        }
    }
    if let Some(rig) = doc.rig() {
        if rig
            .setup_skins
            .iter()
            .any(|s| Some(s) != rig.default_skin_id.as_ref())
        {
            add(doc.id(), "Setup skin stack changes default fallback".into());
        }
        for skin in &rig.skins {
            if skin.name == "default" && rig.default_skin_id.as_ref() != Some(&skin.id) {
                add(&skin.id, "Named skin collides with the default skin".into());
            }
        }
    }
    for id in doc.motion_order() {
        let clip = doc.motion(id).unwrap();
        for t in &clip.tracks {
            add(
                &t.id,
                format!(
                    "Motion '{}' ({id}) has a Cubism curve {:?}",
                    clip.name, t.target
                ),
            );
        }
    }
    if let Some(p) = doc.pose() {
        if !p.groups.is_empty() {
            add(&p.id, "Cubism part Pose requires runtime evaluation".into());
        }
    }
    if issues.is_empty() {
        Ok(())
    } else {
        Err(Status::error("SPINE_NOT_REPRESENTABLE", issues.join("\n")))
    }
}
