use super::*;
use zipzi_contract::document::NumericBinding;
use zipzi_contract::{
    kernel::QuerySource,
    kernel_tasks::{
        ExportFormat, ExportPreflightIssue, ExportPreflightReport, ExportPreflightStage,
    },
};

/// Describe the decisions from the actual encoder on this frozen content.
pub fn report(
    doc: &DocumentState,
    source: QuerySource,
    issues: &[SpineIssue],
) -> ExportPreflightReport {
    let diagnostics: Vec<_> = issues
        .iter()
        .map(|issue| {
            let id = &issue.object_id;
            let object = doc
                .mesh(id)
                .map(|o| ("mesh", &o.name))
                .or_else(|| doc.slot(id).map(|o| ("slot", &o.name)))
                .or_else(|| doc.bone(id).map(|o| ("bone", &o.name)))
                .or_else(|| doc.motion(id).map(|o| ("motion", &o.name)))
                .or_else(|| doc.asset(id).map(|o| ("asset", &o.name)))
                .or_else(|| doc.skin(id).map(|o| ("skin", &o.name)))
                .or_else(|| doc.offscreen(id).map(|o| ("offscreen", &o.name)))
                .or_else(|| doc.transform(id).map(|o| ("transform", &o.name)))
                .or_else(|| doc.part(id).map(|o| ("part", &o.name)))
                .or_else(|| doc.glue(id).map(|o| ("glue", &o.name)))
                .or_else(|| {
                    doc.skeletal_constraint(id)
                        .map(|o| ("skeletal_constraint", &o.name))
                });
            let mut related_ids = Vec::new();
            let mut object_name = object.map(|(_, n)| n.clone());
            let kind = if let Some(binding) = doc.binding(id) {
                related_ids.push(binding.mesh_id.clone());
                Some("mesh_binding")
            } else if let Some(binding) = doc.scene_binding(id) {
                related_ids.push(binding.track.target_id().into());
                Some("scene_binding")
            } else if let Some(binding) = doc.blend_binding(id) {
                related_ids.extend([binding.target_id.clone(), binding.key_table_id.clone()]);
                Some("blend_shape_binding")
            } else if let Some(clip) = issue.clip_id.as_deref().and_then(|id| doc.motion(id)) {
                if let Some(track) = clip.all_tracks().find(|track| track.id() == id) {
                    if let zipzi_core::document::MotionTrackView::Numeric(NumericBinding::Rig(t)) =
                        track
                    {
                        object_name = Some(format!("{} · {:?}", clip.name, t.channel));
                        related_ids.push(t.target.clone());
                        if let Some(&i) = issue.details.get("segment_index") {
                            related_ids
                                .extend(track.keys().skip(i).take(2).map(|k| k.id.to_owned()));
                        }
                    }
                    Some("motion_track")
                } else if let Some(track) = clip.tracks.iter().find(|track| track.id == *id) {
                    object_name = Some(format!("{} · {:?}", clip.name, track.target));
                    Some("motion_track")
                } else if let Some(event) = clip.events.iter().find(|event| event.id == *id) {
                    object_name = Some(event.value.clone());
                    Some("motion_event")
                } else if issue.code == "SPINE_MOTION_CURVE" {
                    Some("motion_track")
                } else if issue.code == "SPINE_LEGACY_EVENT" {
                    Some("motion_event")
                } else {
                    object.map(|(k, _)| k)
                }
            } else if issue.code == "SPINE_MOTION_CURVE" {
                Some("motion_track")
            } else if issue.code == "SPINE_LEGACY_EVENT" {
                Some("motion_event")
            } else if let Some((kind, _)) = object {
                Some(kind)
            } else if let Some((slot, member)) = doc.slot_member(id) {
                object_name = Some(member.name().to_owned());
                related_ids.push(slot.id.clone());
                Some("control")
            } else if let Some((expr, _)) = doc.expression_entry(id) {
                object_name = Some(expr.name.clone());
                related_ids.push(expr.id.clone());
                Some("expression_entry")
            } else if let Some((rig, _)) = doc.physics_output(id) {
                object_name = Some(rig.external_id.clone());
                related_ids.push(rig.id.clone());
                Some("physics_output")
            } else if let Some((group, _)) = doc.pose_entry(id) {
                object_name = Some(group.name.clone());
                related_ids.push(group.id.clone());
                Some("pose_entry")
            } else if let Some((slot, p)) = doc.rig().and_then(|rig| {
                rig.slots
                    .iter()
                    .find_map(|s| s.placeholders.iter().find(|p| p.id == *id).map(|p| (s, p)))
            }) {
                object_name = Some(p.name.clone());
                related_ids.push(slot.id.clone());
                Some("slot_placeholder")
            } else if id == doc.id() {
                Some("document")
            } else {
                None
            };
            if let Some(clip) = &issue.clip_id {
                related_ids.push(clip.clone());
            }
            ExportPreflightIssue {
                code: issue.code.into(),
                stage: issue.stage.into(),
                severity: "blocker".into(),
                object_id: id.clone(),
                object_kind: kind.map(str::to_owned),
                related_ids,
                object_name,
                clip_id: issue.clip_id.clone(),
                message: issue.message.clone(),
                suggestion: issue.suggestion.into(),
                details: issue.details.clone(),
            }
        })
        .collect();
    let mut prerequisite = None;
    let mut stages = Vec::new();
    for stage in [
        "scene",
        "resources",
        "mesh_layout",
        "slot_skin",
        "animation",
        "encoding",
    ] {
        let blockers = diagnostics.iter().filter(|d| d.stage == stage).count();
        let skipped = matches!(stage, "slot_skin" | "animation" | "encoding")
            && prerequisite.is_some()
            && blockers == 0;
        stages.push(ExportPreflightStage {
            stage: stage.into(),
            status: if blockers > 0 {
                "failed"
            } else if skipped {
                "skipped"
            } else {
                "passed"
            }
            .into(),
            prerequisite: if skipped { prerequisite.clone() } else { None },
            blocker_count: blockers,
        });
        if prerequisite.is_none()
            && (blockers > 0 && matches!(stage, "resources" | "mesh_layout")
                || diagnostics
                    .iter()
                    .any(|d| d.stage == stage && d.code == "SPINE_ENCODING" && d.clip_id.is_none()))
        {
            prerequisite = Some(stage.to_string());
        }
    }
    ExportPreflightReport {
        schema_version: 1,
        rules_version: 1,
        format: ExportFormat::Spine,
        target_version: super::spine_version(doc).0.into(),
        source,
        content: doc.content_id(),
        decision: if diagnostics.is_empty() {
            "ready"
        } else {
            "blocked"
        }
        .into(),
        mesh_count: doc.mesh_order().len(),
        clip_count: doc.motion_order().len(),
        blocker_count: diagnostics.len(),
        total_issues: diagnostics.len(),
        returned_count: diagnostics.len(),
        truncated: false,
        stages,
        issues: diagnostics,
    }
}
