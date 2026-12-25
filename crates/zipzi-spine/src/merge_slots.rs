//! Fold static slot contributions into the mesh before admitting native rig records.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use zipzi_core::{
    document::MotionClipView,
    skeleton::{Skeleton, SlotMember},
    state::DocumentBuilder,
    Status,
};

pub(super) fn merge(
    draft: &mut DocumentBuilder,
    rig: &mut Skeleton,
    motions: &mut [MotionClipView],
) -> Result<(), Status> {
    if rig.members().any(|member| {
        member.control().is_some_and(|shape| {
            matches!(
                shape.kind,
                zipzi_core::skeleton::ControlKind::Clipping { .. }
            )
        })
    }) {
        // Clipping follows slots, including empty slots and animated attachment selection.
        return Ok(());
    }
    let Some(default_skin) = rig
        .skins
        .iter()
        .find(|skin| Some(&skin.id) == rig.default_skin_id.as_ref())
    else {
        return Ok(());
    };
    let setup_entries: HashSet<_> = default_skin
        .entries
        .iter()
        .map(|e| {
            (
                e.slot_id.as_str(),
                e.placeholder_id.as_str(),
                e.target_id.as_str(),
            )
        })
        .collect();
    let skin_bones: HashSet<_> = rig.skin_required.iter().map(String::as_str).collect();
    let mut required: HashSet<&str> = rig
        .constraints
        .iter()
        .map(|c| c.target.as_str())
        .chain(rig.members().filter_map(SlotMember::timeline_source))
        .collect();
    for channels in motions
        .iter()
        .filter_map(|m| m.skeletal.as_ref().map(|s| &s.channels))
    {
        required.extend(channels.attachments.iter().map(|t| t.slot.as_str()));
        required.extend(channels.scalars.iter().map(|t| t.target.as_str()));
        required.extend(
            channels
                .source_deforms
                .keys()
                .chain(channels.sequences.keys())
                .map(String::as_str),
        );
    }

    let mut merged = HashMap::new();
    let mut hierarchy = draft.hierarchy_order().clone();
    for slot in &rig.slots {
        let [SlotMember::Mesh {
            mesh_id,
            timeline_source: None,
            ..
        }] = slot.members.as_slice()
        else {
            continue;
        };
        let Some(setup) = &slot.setup_placeholder_id else {
            continue;
        };
        if required.contains(slot.id.as_str())
            || required.contains(mesh_id.as_str())
            // Sequence ownership moved from SlotMember to Mesh. Preserve
            // the slot even for a setup-only sequence without a track.
            || draft.mesh(mesh_id).is_some_and(|mesh| mesh.sequence.is_some())
            || skin_bones.contains(slot.bone_id.as_str())
            || slot.dark_color.is_some_and(|dark| dark != [0.; 3])
            || !setup_entries.contains(&(slot.id.as_str(), setup.as_str(), mesh_id.as_str()))
        {
            continue;
        }
        let mut mesh = draft.mesh(mesh_id).expect("imported slot mesh").clone();
        if mesh.skinning.is_some() {
            // Weighted vertices are already in their influence bones' spaces.
            // Retain every bind and keep their organizational parent separately.
            hierarchy
                .mesh_bone_owners
                .insert(mesh_id.clone(), slot.bone_id.clone());
        }
        mesh.draw_order = Some(slot.draw_order as f32);
        mesh.appearance.opacity *= slot.color[3];
        for (component, factor) in mesh.appearance.multiply.iter_mut().zip(slot.color) {
            *component *= factor;
        }
        draft.replace_mesh(mesh)?;
        merged.insert(slot.id.clone(), mesh_id.clone());
    }
    if merged.is_empty() {
        return Ok(());
    }
    draft.set_hierarchy_order(hierarchy)?;
    rig.slots.retain(|slot| !merged.contains_key(&slot.id));
    for skin in &mut rig.skins {
        skin.entries.retain(|e| !merged.contains_key(&e.slot_id));
    }
    for motion in motions {
        if let Some(skeletal) = &mut motion.skeletal {
            for key in &mut Arc::make_mut(&mut skeletal.channels).draw_order.keys {
                key.values.retain(|slot, order| {
                    if let Some(mesh) = merged.get(slot) {
                        key.mesh_values.insert(mesh.clone(), *order);
                        false
                    } else {
                        true
                    }
                });
            }
        }
    }
    Ok(())
}
