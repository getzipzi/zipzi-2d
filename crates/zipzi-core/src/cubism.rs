//! Native features without a Cubism model or motion representation.
use crate::document::{MotionClipView, MotionTrackView};
use crate::skeleton::{Channel, Inherit};
mod shapes;
use crate::state::DocumentState;
pub use shapes::ShapeLayout;
use zipzi_contract::document::NumericBinding;

pub struct Blocker<'a> {
    pub code: &'static str,
    pub object: &'a str,
    pub detail: String,
}

pub fn model_blockers(doc: &DocumentState) -> Vec<Blocker<'_>> {
    let mut issues = Vec::new();
    let mut add = |object, code, detail| {
        issues.push(Blocker {
            object,
            code,
            detail,
        })
    };
    for id in doc.mesh_order() {
        if doc.mesh_sequence(id).is_some() {
            add(
                id.as_str(),
                "MESH_SEQUENCE_NOT_REPRESENTABLE",
                format!("Image sequence on mesh {id}"),
            );
        }
    }
    let mut external = std::collections::HashSet::new();
    let representable = |bone: &crate::skeleton::Bone| {
        bone.inherit == Inherit::Direction && bone.part_visibility && !bone.runtime_id.is_empty()
    };
    for id in doc.mesh_order().iter().chain(doc.transform_order()) {
        let parent = doc
            .mesh(id)
            .and_then(|m| m.parent_id.as_ref())
            .or_else(|| doc.transform(id).and_then(|t| t.parent_id.as_ref()));
        if let Some(crate::SpaceParentId::Bone(b)) = parent {
            if doc.bone(b).is_some_and(|bone| !representable(bone)) {
                add(
                    id.as_str(),
                    "SKELETAL_MODEL_NOT_REPRESENTABLE",
                    format!("{id}.parent_id -> {b}: parent bone cannot be encoded as a Cubism rotation deformer"),
                );
            }
        }
        if doc.geometry_skinning(id).is_some() {
            add(
                id.as_str(),
                "BONE_SKINNING_NOT_REPRESENTABLE",
                format!("{id}.skinning: weighted geometry uses native bone influences"),
            );
        }
        if let Some(t) = doc.transform(id) {
            external.insert(t.runtime_id.as_str());
            if let Err(e) = ShapeLayout::prepare(doc, id) {
                add(id.as_str(), "WARP_TABLE_NOT_REPRESENTABLE", e.message);
            }
        }
    }
    if let Some(rig) = doc.rig() {
        for bone in &rig.bones {
            let id = bone.id.as_str();
            if !representable(bone) {
                add(
                    id,
                    "SKELETAL_MODEL_NOT_REPRESENTABLE",
                    format!(
                        "Native bone '{}' / {id}: Cubism requires direction inheritance, Part visibility and an external deformer ID",
                        bone.name
                    ),
                );
            } else if !external.insert(bone.runtime_id.as_str()) {
                add(
                    id,
                    "DUPLICATE_RUNTIME_ID",
                    format!("{id}.runtime_id: {}", bone.runtime_id),
                );
            }
            if let Some(anchor) = &bone.surface_anchor {
                add(
                    id,
                    "BONE_SPACE_NOT_REPRESENTABLE",
                    format!("{id}.surface_anchor -> {}", anchor.source.as_str()),
                );
            }
            if bone.motion_space.is_some() {
                add(
                    id,
                    "BONE_SPACE_NOT_REPRESENTABLE",
                    format!("{id}.motion_space: independent skinning space"),
                );
            }
            // Report the first witness for each unsupported property, even
            // when the other properties fail at different sample addresses.
            let mut reported = [false; 3];
            let mut inspect = |p: crate::skeleton::BoneLocal, location: &dyn Fn() -> String| {
                for (flag, (invalid, code, reason)) in reported.iter_mut().zip([
                    (
                        p.scale_x != p.scale_y,
                        "NON_UNIFORM_BONE_SCALE",
                        "scale_x differs from scale_y",
                    ),
                    (
                        p.shear_x != 0.,
                        "BONE_SHEAR_NOT_REPRESENTABLE",
                        "shear_x is nonzero",
                    ),
                    (
                        p.shear_y != 0.,
                        "BONE_SHEAR_NOT_REPRESENTABLE",
                        "shear_y is nonzero",
                    ),
                ]) {
                    if invalid && !*flag {
                        *flag = true;
                        add(id, code, format!("{id}.{}: {reason}", location()));
                    }
                }
            };
            inspect(bone.setup, &|| "setup".into());
            match ShapeLayout::prepare(doc, id) {
                Ok(layout) => {
                    for i in 0..layout.count {
                        match layout.bone(i, bone.setup) {
                            Ok(p) => inspect(p, &|| layout.location(i)),
                            Err(e) => {
                                add(id, "BONE_TABLE_NOT_REPRESENTABLE", e.message);
                                break;
                            }
                        }
                    }
                }
                Err(e) => add(id, "BONE_TABLE_NOT_REPRESENTABLE", e.message),
            }
        }
        for slot in &rig.slots {
            add(
                &slot.id,
                "SKELETAL_SLOT_NOT_REPRESENTABLE",
                format!("Native slot '{}'", slot.name),
            );
            for member in &slot.members {
                let id = member.target_id();
                add(
                    id,
                    "SKELETAL_ATTACHMENT_NOT_REPRESENTABLE",
                    format!("Native attachment {id} in slot {}", slot.id),
                );
            }
        }
        for skin in &rig.skins {
            add(
                &skin.id,
                "SKELETAL_SKIN_NOT_REPRESENTABLE",
                format!("Native skin '{}'", skin.name),
            );
        }
        for c in &rig.constraints {
            add(
                &c.id,
                "SKELETAL_CONSTRAINT_NOT_REPRESENTABLE",
                format!("Native constraint '{}' on {}", c.name, c.bones.join(", ")),
            );
        }
    }
    issues
}

pub fn motion_blockers(clip: &MotionClipView) -> Vec<Blocker<'_>> {
    let mut issues = Vec::new();
    for track in clip.all_tracks() {
        if track.keys().len() == 0 {
            continue;
        }
        let (kind, target) = match track {
            MotionTrackView::Numeric(NumericBinding::Motion(track)) => {
                // motion3 always evaluates the first interval before its first
                // key. No constant key can express a missing layer contribution.
                if track.before_first == zipzi_contract::function::BeforeFirst::Inactive
                    && track.initial.time > 0.
                {
                    issues.push(Blocker {
                        code: "MOTION_ACTIVATION_NOT_REPRESENTABLE",
                        object: &track.id,
                        detail: format!(
                            "Motion '{}' track {} is inactive until {}s. motion3 evaluates from time zero",
                            clip.name,track.id,track.initial.time
                        ),
                    });
                }
                continue;
            }
            MotionTrackView::Numeric(NumericBinding::Rig(t)) => (
                match t.channel {
                    Channel::Bone(_) => "bone",
                    Channel::Constraint(_) => "constraint",
                    Channel::SlotRed
                    | Channel::SlotGreen
                    | Channel::SlotBlue
                    | Channel::SlotAlpha
                    | Channel::SlotDarkRed
                    | Channel::SlotDarkGreen
                    | Channel::SlotDarkBlue => "slot color",
                },
                t.target.clone(),
            ),
            MotionTrackView::Attachment(t) => ("attachment switch", t.slot.clone()),
            MotionTrackView::DrawOrder(t) => {
                let targets: std::collections::BTreeSet<_> = t
                    .keys
                    .iter()
                    .flat_map(|k| k.values.keys().chain(k.mesh_values.keys()))
                    .map(String::as_str)
                    .collect();
                (
                    "draw order",
                    targets.into_iter().collect::<Vec<_>>().join(", "),
                )
            }
            MotionTrackView::PhysicsReset(id, _) => ("physics reset", id.into()),
            MotionTrackView::Sequence(id, _) => ("sequence", id.into()),
            MotionTrackView::Warp(id, _) => ("warp control points", id.into()),
            MotionTrackView::MeshDeform(id, _) | MotionTrackView::SourceDeform(id, _) => {
                ("deform", id.into())
            }
        };
        issues.push(Blocker {
            code: "SKELETAL_MOTION_NOT_REPRESENTABLE",
            object: track.id(),
            detail: format!(
                "Motion '{}' ({}), {kind} track {} on {target}",
                clip.name,
                clip.id,
                track.id()
            ),
        });
    }
    for event in &clip.events {
        if event.skeletal.is_some() {
            issues.push(Blocker {
                code: "EVENT_PAYLOAD_NOT_REPRESENTABLE", object: &event.id,
                detail: format!("Motion '{}' ({}), event '{}' ({}) has a native skeletal payload or delivery mode", clip.name, clip.id, event.value, event.id),
            });
        }
    }
    issues
}
