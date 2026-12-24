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
    preflight_workspace_with_baking(doc, false)
}
pub fn preflight_workspace_with_baking(doc: &DocumentState, bake: bool) -> Result<usize, Status> {
    let issues = inspect::collect(doc, bake, &|| Ok(()))?;
    if !bake && !issues.is_empty() {
        return Err(SpineIssue::status(&issues));
    }
    Ok(encoding_workspace(doc, bake))
}

/// Reserve the same encoding scratch for diagnostic and publication jobs.
pub fn encoding_workspace(doc: &DocumentState, bake: bool) -> usize {
    estimate_workspace(doc).saturating_add(if bake { bake_workspace(doc) } else { 0 })
}

/// Scratch for diagnostics and per-face connectivity, before any timelines are expanded.
pub fn inspection_workspace(doc: &DocumentState) -> usize {
    let mut bytes = Size(1 << 20);
    for id in doc.mesh_order() {
        let mesh = doc.mesh(id).unwrap();
        bytes += text_bytes(&mesh.name)
            + KEY_BYTES * Size(4)
            + Size(mesh.triangles.len()) * Size(512)
            + Size(mesh.vertex_ids.len()) * Size(128);
    }
    for id in doc.motion_order() {
        let c = doc.motion(id).unwrap();
        bytes += text_bytes(&c.name) + KEY_BYTES * Size(1 + c.tracks.len() + c.events.len());
    }
    bytes += KEY_BYTES
        * Size(
            doc.binding_order().len()
                + doc.scene_binding_order().len()
                + doc.blend_binding_order().len()
                + doc.offscreen_order().len()
                + doc.glue_order().len(),
        );
    for id in doc.expression_order() {
        let expr = doc.expression(id).unwrap();
        bytes += text_bytes(&expr.name) + KEY_BYTES * Size(expr.entries.len());
    }
    if let Some(physics) = doc.physics() {
        let outputs: usize = physics
            .data
            .enabled_settings()
            .map(|rig| rig.outputs.len())
            .sum();
        bytes += KEY_BYTES * Size(outputs);
    }
    if let Some(pose) = doc.pose() {
        let targets: usize = pose
            .groups
            .iter()
            .flat_map(|g| &g.entries)
            .map(|e| 1 + e.links.as_ref().map_or(0, |links| links.len()))
            .sum();
        bytes += KEY_BYTES * Size(targets);
    }
    if let Some(rig) = doc.rig() {
        for bone in &rig.bones {
            bytes += text_bytes(&bone.name) + KEY_BYTES;
        }
        for slot in &rig.slots {
            bytes += text_bytes(&slot.name) + KEY_BYTES * Size(2 + slot.placeholders.len());
        }
        for skin in &rig.skins {
            bytes += text_bytes(&skin.name) + KEY_BYTES * Size(1 + skin.entries.len());
        }
        for constraint in &rig.constraints {
            bytes += text_bytes(&constraint.name) + KEY_BYTES;
        }
    }
    bytes.0
}

pub fn estimate_workspace(doc: &DocumentState) -> usize {
    timeline_cost(doc).0
}

pub(super) fn extra_baked_keys(doc: &DocumentState) -> usize {
    timeline_cost(doc).1
}

fn timeline_cost(doc: &DocumentState) -> (usize, usize) {
    let mut extra = Size(0);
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
    // A planar triangulation on V vertices has at most V - 2 edge-connected islands. Reserve
    // the expanded slots and their color/attachment keys without building JSON on the owner thread.
    let mesh_slots = |m: &zipzi_core::Mesh| {
        Size(if m.meshing.is_some() {
            1
        } else {
            m.vertex_ids
                .len()
                .saturating_sub(2)
                .min(m.triangles.len())
                .max(1)
        })
    };
    let mut slot_copies = HashMap::new();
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
        bytes += (coordinates * NUMBER_BYTES
            + (text_bytes(&mesh.name) + KEY_BYTES) * mesh_slots(mesh))
            * (destinations(id) + Size(1));
        if doc.slot_member(id).is_none() {
            order_key_bytes += (KEY_BYTES + text_bytes(&mesh.name)) * mesh_slots(mesh);
        }
    }
    if let Some(rig) = doc.rig() {
        for slot in &rig.slots {
            let count = slot
                .members
                .iter()
                .filter_map(|m| doc.mesh(m.target_id()))
                .map(mesh_slots)
                .max()
                .unwrap_or(Size(1));
            slot_copies.insert(slot.id.as_str(), count);
            let names = count * (KEY_BYTES + text_bytes(&slot.name));
            order_key_bytes += names;
            bytes += names;
            for entry in &slot.placeholders {
                placeholder_bytes.insert(entry.id.as_str(), text_bytes(&entry.name));
            }
        }
        // A named skin with fewer islands than its sibling needs invisible
        // attachments for the unused slots when the active skin changes.
        let mut variants = HashMap::new();
        for entry in rig.skins.iter().flat_map(|skin| &skin.entries) {
            let (copies, pieces) = variants
                .entry((&entry.slot_id, &entry.placeholder_id))
                .or_insert((Size(0usize), Size(1)));
            *copies += Size(1);
            if let Some(mesh) = doc.mesh(&entry.target_id) {
                *pieces = (*pieces).max(mesh_slots(mesh));
            }
        }
        for ((_, placeholder), (copies, pieces)) in variants {
            bytes += (copies - Size(1))
                * (pieces - Size(1))
                * (KEY_BYTES
                    + placeholder_bytes
                        .get(placeholder.as_str())
                        .copied()
                        .unwrap_or(Size(0)));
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
        // Per track there is at most one interior key per global frame
        // tick and three refinement points per resulting subinterval.
        let extra_keys = |n: usize| {
            if n == 0 {
                Size(0)
            } else {
                Size(bake::frames(clip)) * Size(4) + Size(n) * Size(3)
            }
        };
        for track in &ch.scalars {
            // Grouped constraint/color keys can contain controls for six components.
            let per_key = Size(4096)
                * slot_copies
                    .get(track.target.as_str())
                    .copied()
                    .unwrap_or(Size(1));
            bytes += (Size(1) + curve_samples(&track.curve.segments)) * per_key;
            extra += extra_keys(
                track
                    .curve
                    .segments
                    .iter()
                    .filter(|s| s.continuous())
                    .count(),
            ) * per_key;
        }
        for track in &ch.attachments {
            let copies = slot_copies
                .get(track.slot.as_str())
                .copied()
                .unwrap_or(Size(1));
            for key in &track.keys {
                bytes += copies
                    * (KEY_BYTES
                        + key
                            .placeholder_id
                            .as_deref()
                            .and_then(|id| placeholder_bytes.get(id))
                            .copied()
                            .unwrap_or(Size(0)));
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
            let per_key = (KEY_BYTES
                + points.get(id.as_str()).copied().unwrap_or_default() * Size(2) * NUMBER_BYTES)
                * (destinations(id)
                    + deform_destinations
                        .get(id.as_str())
                        .copied()
                        .unwrap_or_default());
            bytes += (keys + Size(1)) * per_key;
            extra += extra_keys(
                track
                    .keys
                    .iter()
                    .filter_map(|k| k.interpolation.as_ref())
                    .flat_map(|c| c.segments.iter())
                    .filter(|s| s.continuous())
                    .count(),
            ) * per_key;
        }
    }
    (bytes.0, extra.0)
}

fn curve_samples(segments: &[zipzi_contract::document::MotionSegment]) -> Size<usize> {
    segments
        .iter()
        .map(|s| Size(1) + Size(animation::legacy_samples(s).len()))
        .sum()
}
