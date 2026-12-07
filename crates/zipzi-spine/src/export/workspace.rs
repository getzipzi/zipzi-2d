use super::*;
use std::num::Saturating as Size;

// Scratch values, JSON nodes and serialized bytes coexist while building a timeline.
const NUMBER_BYTES: Size<usize> = Size(128);
const KEY_BYTES: Size<usize> = Size(1024);
fn text_bytes(text: &str) -> Size<usize> {
    // Include owned copies and JSON escaping.
    Size(text.len()) * Size(12)
}

/// Size the expanded Spine timelines before the worker builds its JSON tree.
/// Count serialized coordinates, scratch arrays and simultaneous JSON copies,
/// including the expansion of sparse deform keys for every skin destination.
pub fn preflight_workspace(doc: &DocumentState) -> Result<usize, Status> {
    let issues = inspect::collect(doc, &|| Ok(()))?;
    if !issues.is_empty() {
        return Err(SpineIssue::status(&issues));
    }
    Ok(estimate_workspace(doc))
}

pub fn estimate_workspace(doc: &DocumentState) -> usize {
    let mut copies = HashMap::<&str, usize>::new();
    for skin in doc.rig().into_iter().flat_map(|rig| &rig.skins) {
        for entry in &skin.entries {
            *copies.entry(&entry.target_id).or_default() += 1;
        }
    }
    let destinations = |id: &str| Size(copies.get(id).copied().unwrap_or(1));
    let mut deform_destinations = HashMap::<&str, Size<usize>>::new();
    for member in doc.rig().into_iter().flat_map(|rig| rig.members()) {
        if let Some(donor) = member.timeline_source() {
            *deform_destinations.entry(donor).or_default() += destinations(member.target_id());
        }
    }
    let mut points = HashMap::new();
    let mut bytes = Size(0);
    let mut order_key_bytes = KEY_BYTES;
    let mut placeholder_bytes = HashMap::new();
    for id in doc.mesh_order() {
        let mesh = doc.mesh(id).unwrap();
        let n = Size(mesh.vertex_ids.len());
        let weighted = Size(mesh.skinning.as_ref().map_or(n.0, |s| s.influence_count()));
        points.insert(id.as_str(), weighted);
        let coordinates = n * Size(5)
            + weighted * Size(4)
            + Size(mesh.triangles.len()) * Size(3)
            + Size(mesh.meshing.as_ref().map_or(0, |m| m.constraints.len())) * Size(2);
        bytes += (coordinates * NUMBER_BYTES + text_bytes(&mesh.name) + Size(512))
            * (destinations(id) + Size(1));
        if doc.slot_member(id).is_none() {
            order_key_bytes += KEY_BYTES + text_bytes(&mesh.name);
        }
    }
    if let Some(rig) = doc.rig() {
        for slot in &rig.slots {
            order_key_bytes += KEY_BYTES + text_bytes(&slot.name);
            for entry in &slot.placeholders {
                placeholder_bytes.insert(entry.id.as_str(), text_bytes(&entry.name));
            }
        }
        for member in rig.members() {
            if let SlotMember::Control { shape, .. } = member {
                let count = Size(shape.deform_point_count());
                points.insert(member.target_id(), count);
                bytes +=
                    (count * Size(5) * NUMBER_BYTES + Size(512)) * destinations(member.target_id());
            }
        }
        bytes += Size(rig.bones.len() + rig.slots.len() + rig.constraints.len()) * Size(4096);
    }
    for id in doc.motion_order() {
        let clip = doc.motion(id).unwrap();
        bytes += KEY_BYTES + text_bytes(&clip.name);
        for event in &clip.events {
            bytes += Size(2048) + text_bytes(&event.value);
            if let Some(payload) = &event.skeletal {
                bytes += text_bytes(&payload.string)
                    + payload.audio.as_deref().map_or(Size(0), text_bytes);
            }
        }
        let Some(motion) = &clip.skeletal else {
            continue;
        };
        let ch = &motion.channels;
        for track in &ch.scalars {
            // Grouped constraint/color keys can contain controls for six components.
            bytes += (Size(1) + curve_samples(&track.curve.segments)) * Size(4096);
        }
        for track in &ch.attachments {
            for key in &track.keys {
                bytes += KEY_BYTES
                    + key
                        .placeholder_id
                        .as_deref()
                        .and_then(|id| placeholder_bytes.get(id))
                        .copied()
                        .unwrap_or(Size(0));
            }
        }
        for track in ch.physics_resets.values() {
            bytes += Size(track.keys.len()) * Size(512);
        }
        bytes += Size(ch.draw_order.keys.len()) * order_key_bytes;
        for (id, track) in ch.deforms.iter().chain(&ch.source_deforms) {
            let mut keys = Size(track.keys.len());
            for key in &track.keys {
                if let Some(curve) = &key.interpolation {
                    keys += curve_samples(&curve.segments);
                }
            }
            // The key grid is the union of both tracks. One extra key covers a held tail.
            bytes += (keys + Size(1))
                * (KEY_BYTES
                    + points.get(id.as_str()).copied().unwrap_or_default()
                        * Size(2)
                        * NUMBER_BYTES)
                * (destinations(id)
                    + deform_destinations
                        .get(id.as_str())
                        .copied()
                        .unwrap_or_default());
        }
    }
    bytes.0
}

fn curve_samples(segments: &[ScalarSegment]) -> Size<usize> {
    segments
        .iter()
        .map(|s| Size(1) + Size(animation::legacy_samples(s).len()))
        .sum()
}
