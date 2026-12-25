//! Native features without a Cubism model or motion representation.
use crate::document::{MotionClipView, MotionTrackView};
use crate::skeleton::Channel;
use crate::state::DocumentState;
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
    for id in doc.bone_driven_geometry() {
        add(
            id,
            "BONE_PARENT_NOT_REPRESENTABLE",
            format!("Bone-driven geometry {id}"),
        );
    }
    if let Some(rig) = doc.rig() {
        for bone in &rig.bones {
            add(
                &bone.id,
                "SKELETAL_MODEL_NOT_REPRESENTABLE",
                format!("Native bone '{}'", bone.name),
            );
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
