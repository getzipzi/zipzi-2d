//! Read-only Cubism compatibility checks on a frozen document.
use crate::{export_preflight::OpaqueExportProblemCode, MotionExportLimits};
use zipzi_contract::{
    kernel::QuerySource,
    kernel_tasks::{
        ExportFormat, ExportPreflightIssue, ExportPreflightReport, ExportPreflightStage,
    },
};
use zipzi_core::{state::DocumentState, Status};

#[derive(Default)]
struct Diagnostics(Vec<ExportPreflightIssue>);
impl Diagnostics {
    fn add(
        &mut self,
        stage: &str,
        id: &str,
        code: &str,
        message: String,
    ) -> &mut ExportPreflightIssue {
        let suggestion = match code {
            "UNREPRESENTABLE_ID" => "Use 1–63 printable ASCII characters for the runtime ID.",
            "NEEDS_CONFIGURATION"
            | "ZERO_AXIS_BINDING_NOT_REPRESENTABLE"
            | "UNCONFIGURED_PARAMETER" => {
                "Assign the missing parameter or remove the unused binding."
            }
            "MISSING_PACKAGE_ATTACHMENT" => "Restore the missing file or remove its reference.",
            "MOTION_ACTIVATION_NOT_REPRESENTABLE" => {
                "Start at time zero or evaluate before the first key."
            }
            "TEXTURE_SAMPLING_NOT_REPRESENTABLE" => "Clear the texture addressing override.",
            _ => "",
        };
        self.0.push(ExportPreflightIssue {
            stage: stage.into(),
            object_id: id.into(),
            code: code.into(),
            message,
            severity: "blocker".into(),
            suggestion: suggestion.into(),
            object_kind: None,
            object_name: None,
            related_ids: vec![],
            clip_id: None,
            details: Default::default(),
        });
        self.0.last_mut().unwrap()
    }
}

/// Reserve scratch for the in-memory MOC, frame evaluation and per-object diagnostics.
/// The serialized report has its own reservation based on its exact wire size.
pub fn runtime_inspection_workspace(doc: &DocumentState) -> usize {
    use std::num::Saturating as Size;
    let settings = doc.model3_settings();
    let info = doc.display_info();
    let mut rows = Size(doc.parameter_order().len())
        + Size(doc.part_order().len())
        + Size(doc.transform_order().len())
        + Size(doc.asset_order().len())
        + Size(doc.package_attachments().len())
        + Size(doc.missing_attachments().len())
        + Size(doc.motion_registrations().count())
        + Size(settings.hit_areas.as_ref().map_or(0, Vec::len))
        + Size(info.parameters.as_ref().map_or(0, Vec::len));
    for group in settings.groups.iter().flatten() {
        rows += Size(group.parameters.len());
    }
    for set in info.combined_parameters.iter().flatten() {
        rows += Size(set.members.len());
    }
    if let Some(physics) = doc.physics() {
        for rig in physics.data.enabled_settings() {
            rows += Size(rig.inputs.len());
        }
    }
    let ids = [
        doc.mesh_order(),
        doc.transform_order(),
        doc.part_order(),
        doc.offscreen_order(),
        doc.glue_order(),
    ]
    .concat();
    // Both section buffers and packed bytes exist during layout finalization.
    let geometry = Size(doc.scene_payload_bytes(&ids)) * Size(3);
    let common = Size(zipzi_spine::export::inspection_workspace(doc));
    (common + geometry + rows * Size(1024)).0
}

pub fn runtime_report(
    doc: &DocumentState,
    source: QuerySource,
    keep_going: impl Fn() -> bool,
) -> Result<ExportPreflightReport, Status> {
    let check = || {
        if keep_going() {
            Ok(())
        } else {
            Err(Status::error("CANCELLED", "Export preflight cancelled"))
        }
    };
    check()?;
    let mut out = Diagnostics::default();
    inspect_model(doc, &mut out)?;
    inspect_motions(doc, &mut out, &check)?;
    inspect_expressions(doc, &mut out, &check)?;
    check()?;
    inspect_references(doc, &mut out);
    inspect_package(doc, &mut out);
    check()?;
    Ok(finish_report(doc, source, out))
}

fn inspect_model(doc: &DocumentState, out: &mut Diagnostics) -> Result<(), Status> {
    for issue in zipzi_moc3::encoder::model_issues(doc) {
        let row = out.add("moc3", &issue.object, issue.code, issue.message);
        row.related_ids = issue.related;
        let binding = row.related_ids.first().unwrap_or(&row.object_id);
        if let Some(target) = doc
            .binding(binding)
            .map(|b| b.mesh_id.as_str())
            .or_else(|| doc.scene_binding(binding).map(|b| b.target_id()))
            .or_else(|| {
                doc.blend_binding(&row.object_id)
                    .map(|b| b.target_id.as_str())
            })
        {
            row.related_ids.push(target.to_owned());
        }
    }
    for id in doc.asset_order() {
        if !matches!(
            doc.asset(id).unwrap().content,
            zipzi_core::state::AssetContent::Image { .. }
        ) {
            out.add(
                "moc3",
                id,
                "MISSING_IMAGE_CONTENT",
                "Texture has no image content".into(),
            );
        }
    }
    // Run the same numeric conversions and structural checks as publication.
    // Only the MOC is materialized, never image data or destination files.
    if out.0.is_empty() {
        if let Err(e) = super::plan::checked_moc3(doc) {
            out.add("moc3", doc.id(), &e.code, e.message);
        }
    }
    for (id, message) in doc.track_export_conflicts(None, false)? {
        out.add("functions", &id, "FUNCTION_EXPORT_UNSUPPORTED", message);
    }
    Ok(())
}

fn inspect_motions(
    doc: &DocumentState,
    out: &mut Diagnostics,
    check: impl Fn() -> Result<(), Status>,
) -> Result<(), Status> {
    let mut remaining = MotionExportLimits::default();
    for id in doc.motion_order() {
        check()?;
        let clip = doc.motion(id).unwrap();
        let start = out.0.len();
        for b in zipzi_core::cubism::motion_blockers(clip) {
            out.add("motion3", b.object, b.code, b.detail);
        }
        for p in crate::motion::opaque_export_problems(doc, clip) {
            out.add(
                "motion3",
                id,
                p.code(),
                "Imported opaque fields no longer match their provenance".into(),
            );
        }
        for track in &clip.tracks {
            if let Err(e) = crate::motion::resolved_target(doc, track) {
                out.add("motion3", &track.id, &e.code, e.message);
            }
        }
        match crate::preflight_motion3(doc, id, &remaining) {
            Ok(s) => {
                remaining.max_workspace_bytes = remaining
                    .max_workspace_bytes
                    .saturating_sub(s.estimated_workspace_bytes);
                remaining.max_output_segments = remaining
                    .max_output_segments
                    .saturating_sub(s.estimated_output_segments);
            }
            Err(e)
                if e.code != "FUNCTION_EXPORT_UNSUPPORTED"
                    && !out.0[start..].iter().any(|i| i.code == e.code) =>
            {
                out.add("motion3", id, &e.code, format!("{}: {}", e.path, e.message));
            }
            _ => {}
        }
        for row in &mut out.0[start..] {
            row.clip_id = Some(id.clone());
            if row.object_id != *id {
                row.related_ids.push(id.clone());
            }
        }
    }
    Ok(())
}

fn inspect_expressions(
    doc: &DocumentState,
    out: &mut Diagnostics,
    check: impl Fn() -> Result<(), Status>,
) -> Result<(), Status> {
    for id in doc.expression_order() {
        check()?;
        let asset = doc.expression(id).unwrap();
        let start = out.0.len();
        for entry in &asset.entries {
            use zipzi_core::document::ExpressionTarget;
            let code = match &entry.target {
                ExpressionTarget::Unspecified => "UNCONFIGURED_PARAMETER",
                ExpressionTarget::Unresolved { runtime_id }
                    if doc.parameter_by_runtime_id(runtime_id).is_some() =>
                {
                    "UNRESOLVED_PARAMETER"
                }
                _ => continue,
            };
            out.add(
                "exp3",
                &entry.id,
                code,
                format!("Check parameter reference in {}", asset.name),
            )
            .related_ids
            .push(id.clone());
        }
        if let Err(e) = crate::expression::export_expression_entries(
            doc,
            id,
            crate::expression::ExpressionExport::RuntimePackage,
        ) {
            if e.code != "FUNCTION_EXPORT_UNSUPPORTED"
                && !out.0[start..].iter().any(|i| i.code == e.code)
            {
                out.add("exp3", id, &e.code, e.message);
            }
        }
    }
    Ok(())
}

fn inspect_package(doc: &DocumentState, out: &mut Diagnostics) {
    macro_rules! inspect {
        ($stage:literal,$id:expr,$call:expr) => {
            if let Err(e) = $call {
                if e.code != "FUNCTION_EXPORT_UNSUPPORTED"
                    && !out.0.iter().any(|i| i.stage == $stage && i.code == e.code)
                {
                    out.add($stage, $id, &e.code, e.message);
                }
            }
        };
    }
    inspect!("cdi3", "model", crate::export_cdi3(doc));
    inspect!("model3", "model", crate::model3::export_settings(doc));
    inspect!(
        "pose3",
        doc.pose().as_ref().map_or("pose", |p| p.id.as_str()),
        crate::export_pose3(doc)
    );
    inspect!(
        "physics3",
        doc.physics().as_ref().map_or("physics", |p| p.id.as_str()),
        crate::physics::export_physics_with_omissions(doc)
    );
    for e in doc.motion_roots() {
        if e.fade_in.is_some()
            || e.fade_out.is_some()
            || e.sound.is_some()
            || !e.extensions.is_empty()
        {
            out.add(
                "model3",
                &e.id,
                "ROOT_REGISTRATION_NOT_REPRESENTABLE",
                "Assign root registration overrides to an export group".into(),
            )
            .related_ids
            .push(e.clip_id.clone());
        }
    }
    let mut missing = std::collections::BTreeSet::new();
    for (id, r) in doc
        .motion_registrations()
        .filter_map(|e| e.sound.as_ref().map(|r| (e.id.as_str(), r)))
        .chain(
            doc.model3_settings()
                .runtime_attachment_refs()
                .map(|(_, r)| ("model", r)),
        )
    {
        if !doc.attachment_available(r) {
            let path = doc.attachment_path(r).unwrap_or("unresolved attachment");
            missing.insert(path);
            let row = out.add("model3", id, "MISSING_PACKAGE_ATTACHMENT", path.into());
            if let zipzi_core::document::AttachmentRef::Resolved { attachment_id } = r {
                row.related_ids.push(attachment_id.clone());
            }
        }
    }
    for path in doc.missing_attachments() {
        if !missing.contains(path.as_str()) {
            out.add(
                "model3",
                "model",
                "MISSING_PACKAGE_ATTACHMENT",
                path.clone(),
            );
        }
    }
}

fn finish_report(
    doc: &DocumentState,
    source: QuerySource,
    mut out: Diagnostics,
) -> ExportPreflightReport {
    for row in &mut out.0 {
        let id = &row.object_id;
        let object = doc
            .parameter(id)
            .map(|o| ("parameter", &o.name))
            .or_else(|| doc.mesh(id).map(|o| ("mesh", &o.name)))
            .or_else(|| doc.part(id).map(|o| ("part", &o.name)))
            .or_else(|| doc.transform(id).map(|o| ("transform", &o.name)))
            .or_else(|| doc.offscreen(id).map(|o| ("offscreen", &o.name)))
            .or_else(|| doc.glue(id).map(|o| ("glue", &o.name)))
            .or_else(|| doc.bone(id).map(|o| ("bone", &o.name)))
            .or_else(|| doc.slot(id).map(|o| ("slot", &o.name)))
            .or_else(|| doc.skin(id).map(|o| ("skin", &o.name)))
            .or_else(|| {
                doc.skeletal_constraint(id)
                    .map(|o| ("skeletal_constraint", &o.name))
            })
            .or_else(|| doc.asset(id).map(|o| ("asset", &o.name)))
            .or_else(|| doc.motion(id).map(|o| ("motion", &o.name)))
            .or_else(|| doc.expression(id).map(|o| ("expression", &o.name)));
        if let Some((kind, name)) = object {
            row.object_kind = Some(kind.into());
            row.object_name = Some(name.clone());
        }
    }
    let stages = [
        "moc3",
        "functions",
        "motion3",
        "exp3",
        "cdi3",
        "model3",
        "pose3",
        "physics3",
    ]
    .into_iter()
    .map(|stage| {
        let blocker_count = out.0.iter().filter(|i| i.stage == stage).count();
        ExportPreflightStage {
            stage: stage.into(),
            status: if blocker_count == 0 {
                "passed"
            } else {
                "failed"
            }
            .into(),
            prerequisite: None,
            blocker_count,
        }
    })
    .collect();
    let count = out.0.len();
    ExportPreflightReport {
        schema_version: 1,
        rules_version: 1,
        format: ExportFormat::Runtime,
        target_version: if zipzi_moc3::encoder::requires_v53(doc) {
            "5.3"
        } else {
            "5.0"
        }
        .into(),
        source,
        content: doc.content_id(),
        decision: if count == 0 { "ready" } else { "blocked" }.into(),
        mesh_count: doc.mesh_order().len(),
        clip_count: doc.motion_order().len(),
        blocker_count: count,
        total_issues: count,
        returned_count: count,
        truncated: false,
        stages,
        issues: out.0,
    }
}

fn inspect_references(doc: &DocumentState, out: &mut Diagnostics) {
    use zipzi_core::document::{CdiParameterEntry, CdiParameterRef};
    let info = doc.display_info();
    for entry in info.parameters.iter().flatten() {
        if let CdiParameterEntry::Unresolved {
            runtime_id,
            group_id,
            ..
        } = entry
        {
            out.add(
                "cdi3",
                group_id.as_deref().unwrap_or("model"),
                "UNRESOLVED_PARAMETER",
                format!("{runtime_id} is absent from the model"),
            );
        }
    }
    for set in info.combined_parameters.iter().flatten() {
        for member in &set.members {
            let (code, message) = match &member.target {
                CdiParameterRef::Unspecified => {
                    ("UNCONFIGURED_CDI_MEMBER", "Choose a parameter".to_owned())
                }
                CdiParameterRef::Unresolved { runtime_id } => (
                    "UNRESOLVED_PARAMETER",
                    format!("{runtime_id} is absent from the model"),
                ),
                _ => continue,
            };
            out.add("cdi3", &member.id, code, message)
                .related_ids
                .push(set.id.clone());
        }
    }
    let settings = doc.model3_settings();
    for group in settings.groups.iter().flatten() {
        for member in &group.parameters {
            if let Err(e) = crate::model3::model_runtime_id(doc, &member.target, true) {
                out.add("model3", &member.id, &e.code, e.message)
                    .related_ids
                    .push(group.id.clone());
            }
        }
    }
    for area in settings.hit_areas.iter().flatten() {
        if let Err(e) = crate::model3::model_runtime_id(doc, &area.mesh, false) {
            out.add("model3", &area.id, &e.code, e.message);
        }
    }
    if let Some(pose) = doc.pose() {
        for g in &pose.groups {
            for entry in &g.entries {
                for (id, target) in std::iter::once((&entry.id, &entry.part))
                    .chain(entry.links.iter().flatten().map(|l| (&l.id, &l.target)))
                {
                    if let Err(e) = crate::pose::pose_runtime_id(doc, target, id.clone()) {
                        out.add("pose3", id, &e.code, e.message)
                            .related_ids
                            .extend([entry.id.clone(), g.id.clone(), pose.id.clone()]);
                    }
                }
            }
        }
    }
    if let Some(physics) = doc.physics() {
        for e in crate::physics::inspect_channels(physics, &mut Vec::new()) {
            out.add("physics3", &e.path, &e.code, e.message)
                .related_ids
                .push(physics.id.clone());
        }
    }
    for group in doc.motion_groups() {
        for entry in &group.entries {
            if let Err(e) = super::plan::validate_registration(entry) {
                out.add("model3", &entry.id, &e.code, e.message)
                    .related_ids
                    .push(entry.clip_id.clone());
            }
        }
    }
    let paths = super::plan::PackagePaths::new(doc);
    if let Err(e) = paths.validate() {
        let id = doc
            .package_attachments()
            .iter()
            .find(|a| a.path.eq_ignore_ascii_case(&e.message))
            .map_or(doc.id(), |a| a.id.as_str());
        out.add("model3", id, &e.code, e.message);
    }
    for attachment in paths.unreferenced(doc) {
        out.add(
            "model3",
            &attachment.id,
            "UNREFERENCED_ATTACHMENT",
            attachment.path.clone(),
        );
    }
    for (id, e) in super::plan::attachment_content_errors(doc) {
        out.add("model3", id, &e.code, e.message);
    }
}
