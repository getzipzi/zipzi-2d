//! Immutable, inspectable package bytes and references, prepared before publication.
use super::{validate_package_paths, RuntimeValidation};

use crate::{export_cdi3, export_motion3_with_summary, export_pose3, MotionExportLimits};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
};
use zipzi_core::{state::DocumentState, types::Status};
use zipzi_moc3::encode_moc3;

fn asset_filename(
    directory: &str,
    name: &str,
    id: &str,
    extension: &str,
    used: &mut HashSet<String>,
) -> String {
    // Keep user-facing asset names readable without letting a name create a
    // path component or exceed common filesystem filename limits.
    let name = name.strip_suffix(&format!(".{extension}")).unwrap_or(name);
    let mut stem = String::new();
    for ch in name.chars().take(64) {
        let safe = if ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.') {
            ch
        } else {
            '_'
        };
        if stem.len() + safe.len_utf8() > 180 {
            break;
        }
        stem.push(safe);
    }
    let stem = stem.trim_matches(['.', '_']);
    let stem = if stem.is_empty() { "asset" } else { stem };
    let stem = if matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    ) {
        format!("asset_{stem}")
    } else {
        stem.to_string()
    };
    let mut candidate = format!("{directory}/{stem}.{extension}");
    if !used.insert(candidate.to_lowercase()) {
        candidate = format!("{directory}/{stem}-{}.{extension}", &id[..8]);
        let mut suffix = 2;
        while !used.insert(candidate.to_lowercase()) {
            candidate = format!("{directory}/{stem}-{}-{suffix}.{extension}", &id[..8]);
            suffix += 1;
        }
    }
    candidate
}

#[cfg(test)]
mod filename_tests {
    use super::asset_filename;
    use std::collections::HashSet;

    #[test]
    fn readable_names_remain_safe_and_case_collisions_get_stable_suffixes() {
        let mut used = HashSet::new();
        assert_eq!(
            asset_filename(
                "motions",
                "mtn_01",
                "00000000-0000-4000-8000-000000000001",
                "motion3.json",
                &mut used
            ),
            "motions/mtn_01.motion3.json"
        );
        assert_eq!(
            asset_filename(
                "motions",
                "MTN_01",
                "12345678-0000-4000-8000-000000000002",
                "motion3.json",
                &mut used
            ),
            "motions/MTN_01-12345678.motion3.json"
        );
        assert_eq!(
            asset_filename(
                "expressions",
                "../CON",
                "00000000-0000-4000-8000-000000000003",
                "exp3.json",
                &mut used
            ),
            "expressions/asset_CON.exp3.json"
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFileKind {
    Moc,
    Model,
    Texture,
    DisplayInfo,
    Expression,
    Motion,
    Physics,
    Pose,
    Attachment,
}

#[derive(Debug)]
pub struct ExportFile {
    kind: ExportFileKind,
    bytes: Vec<u8>,
    sha256: String,
}
impl ExportFile {
    pub fn kind(&self) -> ExportFileKind {
        self.kind
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn sha256(&self) -> &str {
        &self.sha256
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageReference {
    pub from: String,
    pub to: String,
}

/// The constructor validates all paths/references and captures source bytes once.
/// Fields are private: validation and publication observe exactly these bytes.
#[derive(Debug)]
pub struct ExportPlan {
    pub(super) files: BTreeMap<String, ExportFile>,
    pub(super) report: Value,
    pub(super) source_paths: Vec<PathBuf>,
    references: Vec<PackageReference>,
    source: zipzi_core::state::ContentId,
}
impl ExportPlan {
    pub(crate) fn from_spine(
        doc: &DocumentState,
        resources: &crate::ResourceView,
        protected_paths: &[PathBuf],
        export: &zipzi_spine::export::SpineExport,
    ) -> Result<Self, Status> {
        let mut files = BTreeMap::new();
        let mut add = |name: &str, kind, bytes: Vec<u8>| {
            let sha256 = crate::content_sha256(&bytes);
            files.insert(
                name.to_owned(),
                ExportFile {
                    kind,
                    bytes,
                    sha256,
                },
            );
        };
        add(
            "skeleton.json",
            ExportFileKind::Model,
            export.skeleton.as_bytes().to_vec(),
        );
        add(
            "skeleton.atlas",
            ExportFileKind::Attachment,
            export.atlas.as_bytes().to_vec(),
        );
        let mut references = Vec::new();
        for (filename, id) in &export.images {
            let asset = doc.asset(id).expect("export planned a frozen image");
            let (png, sha256) = resources.asset_image(asset)?.encoded_png()?;
            files.insert(
                filename.clone(),
                ExportFile {
                    kind: ExportFileKind::Texture,
                    bytes: png.to_vec(),
                    sha256,
                },
            );
            references.push(PackageReference {
                from: "skeleton.atlas".into(),
                to: filename.clone(),
            });
        }
        Ok(Self {
            files,
            report: serde_json::json!({"format":export.format,"playback":export.playback}),
            source_paths: protected_paths.to_vec(),
            references,
            source: doc.content_id(),
        })
    }
    pub fn report(&self) -> &Value {
        &self.report
    }
    pub fn files(&self) -> &BTreeMap<String, ExportFile> {
        &self.files
    }
    pub fn references(&self) -> &[PackageReference] {
        &self.references
    }
    pub fn source_content(&self) -> zipzi_core::state::ContentId {
        self.source
    }
}

pub fn build_export_plan(
    doc: &DocumentState,
    resources: &crate::ResourceView,
) -> Result<ExportPlan, Status> {
    build_export_plan_with(doc, &[], &|asset| resources.read_asset(asset))
}

pub(crate) fn check_runtime_export(doc: &DocumentState) -> Result<usize, Status> {
    doc.check_flat_export(None)?;
    let clips = crate::preflight_motion_exports(doc, &MotionExportLimits::default())
        .map_err(|e| Status::error(e.code, format!("{}: {}", e.path, e.message)));
    let model = zipzi_moc3::check_native_model(doc);
    let estimate = match (clips, model) {
        (Ok(estimate), Ok(())) => Ok(estimate.estimated_workspace_bytes),
        (Err(mut e), Err(m)) => {
            e.message.push_str(&format!("\n{} · {}", m.code, m.message));
            Err(e)
        }
        (Err(e), _) | (_, Err(e)) => Err(e),
    }?;
    if !doc.missing_attachments().is_empty() {
        return Err(Status::error(
            "MISSING_PACKAGE_ATTACHMENT",
            doc.missing_attachments().join(", "),
        ));
    }
    if doc.motion_roots().iter().any(|e| {
        e.fade_in.is_some() || e.fade_out.is_some() || e.sound.is_some() || !e.extensions.is_empty()
    }) {
        return Err(Status::error(
            "ROOT_REGISTRATION_NOT_REPRESENTABLE",
            "Assign root registration overrides to an export group",
        ));
    }
    for reference in doc
        .motion_registrations()
        .filter_map(|e| e.sound.as_ref())
        .chain(
            doc.model3_settings()
                .runtime_attachment_refs()
                .map(|(_, reference)| reference),
        )
    {
        if !doc.attachment_available(reference) {
            return Err(Status::error(
                "MISSING_PACKAGE_ATTACHMENT",
                doc.attachment_path(reference)
                    .unwrap_or("unresolved attachment"),
            ));
        }
    }
    Ok(estimate)
}

pub(super) fn checked_moc3(doc: &DocumentState) -> Result<zipzi_moc3::Moc3Artifact, Status> {
    let artifact = encode_moc3(doc)?;
    zipzi_moc3::inspect_moc3_safety(&artifact.bytes)?;
    Ok(artifact)
}

pub(super) fn validate_registration(
    entry: &zipzi_core::document::MotionRegistration,
) -> Result<(), Status> {
    for key in entry.extensions.keys() {
        if matches!(
            key.as_str(),
            "File" | "FadeInTime" | "FadeOutTime" | "Sound"
        ) {
            return Err(Status::error(
                "EXTENSION_KEY_COLLISION",
                format!("motion registration {key}"),
            ));
        }
    }
    Ok(())
}

// Missing references are handled by the availability check before publication.
pub(super) fn attachment_content_errors(
    doc: &DocumentState,
) -> impl Iterator<Item = (&str, Status)> {
    doc.model3_settings()
        .runtime_attachment_refs()
        .filter_map(|(kind, reference)| {
            let zipzi_core::document::AttachmentRef::Resolved { attachment_id } = reference else {
                return None;
            };
            let attachment = doc.attachment(attachment_id)?;
            let bytes = attachment.bytes.as_deref()?;
            let result = match kind {
                "UserData" => crate::model3::validate_user_data(doc, bytes),
                "MotionSync" => crate::model3::validate_motion_sync(bytes, &attachment.path),
                _ => unreachable!("known model3 attachment"),
            };
            result.err().map(|e| (attachment_id.as_str(), e))
        })
}

pub(super) struct PackagePaths<'a> {
    pub(super) referenced: HashSet<&'a str>,
    expressions: BTreeMap<String, String>,
    motions: BTreeMap<String, String>,
    texture_count: usize,
}

impl<'a> PackagePaths<'a> {
    pub(super) fn new(doc: &'a DocumentState) -> Self {
        let mut used_paths: HashSet<String> = doc
            .package_attachments()
            .iter()
            .map(|item| item.path.to_lowercase())
            .collect();
        let expressions = doc
            .expression_order()
            .iter()
            .map(|id| {
                let name = &doc.expression(id).unwrap().name;
                (
                    id.clone(),
                    asset_filename("expressions", name, id, "exp3.json", &mut used_paths),
                )
            })
            .collect();
        let motions = doc
            .motion_order()
            .iter()
            .map(|id| {
                let name = &doc.motion(id).unwrap().name;
                (
                    id.clone(),
                    asset_filename("motions", name, id, "motion3.json", &mut used_paths),
                )
            })
            .collect();
        let sounds = doc
            .motion_groups()
            .iter()
            .flat_map(|g| &g.entries)
            .filter_map(|e| e.sound.as_ref());
        let referenced = doc
            .model3_settings()
            .runtime_attachment_refs()
            .map(|(_, r)| r)
            .chain(sounds)
            .filter_map(|r| doc.attachment_path(r))
            .collect();
        Self {
            referenced,
            expressions,
            motions,
            texture_count: doc.asset_order().len(),
        }
    }

    pub(super) fn unreferenced<'b>(
        &'b self,
        doc: &'b DocumentState,
    ) -> impl Iterator<Item = &'b zipzi_core::document::PackageAttachment> {
        doc.package_attachments()
            .iter()
            .filter(|a| !self.referenced.contains(a.path.as_str()))
    }

    pub(super) fn validate(&self) -> Result<(), Status> {
        let mut reserved = std::collections::HashSet::from([
            "model.moc3".to_string(),
            "model.model3.json".to_string(),
            "model.cdi3.json".to_string(),
            "model.pose3.json".to_string(),
            "model.physics3.json".to_string(),
            "export-report.json".to_string(),
        ]);
        reserved.extend((0..self.texture_count).map(zipzi_moc3::encoder::texture_path));
        validate_package_paths(
            reserved
                .iter()
                .chain(self.expressions.values())
                .chain(self.motions.values())
                .map(String::as_str)
                .chain(self.referenced.iter().copied()),
        )?;
        Ok(())
    }
}

pub fn build_export_plan_with(
    doc: &DocumentState,
    protected_paths: &[PathBuf],
    read: &dyn Fn(&zipzi_core::state::AssetRecord) -> Result<crate::AssetData, Status>,
) -> Result<ExportPlan, Status> {
    check_runtime_export(doc)?;
    let artifact = checked_moc3(doc)?;
    let cdi_json = export_cdi3(doc)
        .map_err(|error| Status::error(error.code, format!("{}: {}", error.path, error.message)))?;
    let paths = PackagePaths::new(doc);
    let mut expressions = Vec::new();
    for id in doc.expression_order() {
        let asset = doc.expression(id).expect("ordered expression exists");
        let content = crate::expression::export_expression_entries(
            doc,
            id,
            crate::expression::ExpressionExport::RuntimePackage,
        )
        .map_err(|error| Status::error(error.code, format!("{}: {}", error.path, error.message)))?;
        expressions.push((paths.expressions[id].clone(), asset.name.clone(), content));
    }
    let mut motions = Vec::new();
    let motion_paths = &paths.motions;
    let mut motion_summaries = BTreeMap::new();
    let mut motion_total = crate::MotionExportSummary::default();
    for id in doc.motion_order() {
        let clip = doc.motion(id).expect("ordered motion exists");
        let exported = export_motion3_with_summary(doc, id, &MotionExportLimits::default())
            .map_err(|error| {
                Status::error(error.code, format!("{}: {}", error.path, error.message))
            })?;
        motion_total.auto_smooth_segments += exported.summary.auto_smooth_segments;
        motion_total.frame_step_intervals += exported.summary.frame_step_intervals;
        motion_total.output_segments += exported.summary.output_segments;
        motion_total.boundary_segments += exported.summary.boundary_segments;
        motion_summaries.insert(id.clone(), exported.summary);
        let path = motion_paths[id].clone();
        motions.push((path, clip.name.clone(), exported.json));
    }
    // Keep the job receipt bounded independently of clip count and user names.
    let mut motion_notices: Vec<_> = motion_total
        .notice("Animation curves")
        .into_iter()
        .collect();
    if doc.has_shared_motion_curves() {
        motion_notices.push("motion3 stores shared curves as independent tracks. The native project retains the shared definitions.".into());
    }
    let pose = export_pose3(doc)
        .map_err(|error| Status::error(error.code, format!("{}: {}", error.path, error.message)))?;
    let (physics, unassigned_physics_outputs) = crate::physics::export_physics_with_omissions(doc)
        .map_err(|error| Status::error(error.code, format!("{}: {}", error.path, error.message)))?;
    let mut model3: Value = serde_json::from_str(&artifact.model3_json)
        .map_err(|error| Status::error("INVALID_MODEL3_JSON", error.to_string()))?;
    model3["FileReferences"]["DisplayInfo"] = Value::String("model.cdi3.json".into());
    if pose.is_some() {
        model3["FileReferences"]["Pose"] = Value::String("model.pose3.json".into());
    }
    if physics.is_some() {
        model3["FileReferences"]["Physics"] = Value::String("model.physics3.json".into());
    }
    if !expressions.is_empty() {
        model3["FileReferences"]["Expressions"] = Value::Array(
            expressions
                .iter()
                .map(|(path, name, _)| serde_json::json!({"Name": name, "File": path}))
                .collect(),
        );
    }
    if !motions.is_empty() || !doc.motion_groups().is_empty() {
        let mut groups = serde_json::Map::new();
        let mut registered = std::collections::HashSet::new();
        for group in doc.motion_groups() {
            let mut entries = Vec::new();
            for entry in &group.entries {
                let path = motion_paths[&entry.clip_id].clone();
                let mut value = serde_json::Map::new();
                value.insert("File".into(), Value::String(path));
                if let Some(sound) = &entry.sound {
                    value.insert(
                        "Sound".into(),
                        Value::String(doc.attachment_path(sound).unwrap().to_string()),
                    );
                }
                if let Some(fade) = entry.fade_in {
                    value.insert("FadeInTime".into(), serde_json::json!(fade));
                }
                if let Some(fade) = entry.fade_out {
                    value.insert("FadeOutTime".into(), serde_json::json!(fade));
                }
                validate_registration(entry)?;
                value.extend(entry.extensions.clone());
                entries.push(Value::Object(value));
                registered.insert(entry.clip_id.as_str());
            }
            groups.insert(group.name.clone(), Value::Array(entries));
        }
        let remaining: Vec<_> = doc
            .motion_roots()
            .iter()
            .map(|entry| serde_json::json!({"File": motion_paths[&entry.clip_id]}))
            .collect();
        if !remaining.is_empty() {
            groups
                .entry("Default".to_string())
                .or_insert_with(|| Value::Array(Vec::new()))
                .as_array_mut()
                .expect("Default group is an array")
                .extend(remaining);
        }
        model3["FileReferences"]["Motions"] = Value::Object(groups);
    }
    for (key, value) in crate::model3::export_settings(doc)? {
        model3[key] = value;
    }
    for (kind, reference) in doc.model3_settings().runtime_attachment_refs() {
        let path = doc
            .attachment_path(reference)
            .expect("checked attachment reference");
        model3["FileReferences"][kind] = Value::String(path.to_owned());
    }
    let managed: std::collections::HashMap<_, _> = doc
        .package_attachments()
        .iter()
        .map(|attachment| (attachment.path.as_str(), attachment))
        .collect();
    if let Some(attachment) = paths.unreferenced(doc).next() {
        return Err(Status::error("UNREFERENCED_ATTACHMENT", &attachment.path));
    }
    paths.validate()?;
    if let Some((_, error)) = attachment_content_errors(doc).next() {
        return Err(error);
    }
    let referenced = paths.referenced;
    let model3_json = serde_json::to_string_pretty(&model3)
        .map_err(|error| Status::error("INVALID_MODEL3_JSON", error.to_string()))?;
    // Verify even unused project assets before encoding the captured package.
    // The bytes checked here are the exact bytes written below; never reopen after validation.
    let mut verified = std::collections::HashMap::new();
    for id in doc.asset_order() {
        let data = read(doc.asset(id).unwrap())?;
        verified.insert(id.as_str(), data.bytes);
    }
    let moc_version = artifact.bytes[4];
    let mut managed_paths = referenced.iter().copied().collect::<Vec<_>>();
    managed_paths.sort();
    let mut report = serde_json::json!({
        "status": "published",
        "encoding": "passed",
        "structural_validation": "passed",
        "runtime_validation": RuntimeValidation::NotPerformed.report_value(),
        "framework_model3_loader_validation": "not_performed",
        "framework_animation_validation": "not_performed",
        "framework_render_validation": "not_performed",
        "cdi_validation": "passed",
        "expression_validation": "passed",
        "motion_validation": "passed",
        "pose_validation": if pose.is_some() { "passed" } else { "not_present" },
        "physics_validation": if physics.is_some() { "passed" } else { "not_present" },
        "managed_attachments": managed_paths,
        "expressions": expressions.iter().map(|(path, name, _)| serde_json::json!({"path": path, "name": name})).collect::<Vec<_>>(),
        "motions": motions.iter().map(|(path, name, _)| serde_json::json!({"path": path, "name": name})).collect::<Vec<_>>(),
        "motion_baking": motion_summaries,
        "motion_baking_notices": motion_notices,
        "unassigned_physics_outputs": unassigned_physics_outputs,
        "moc_version": moc_version,

        "package_reference_validation": "passed",
        "textures": artifact.textures.iter().map(|slot| serde_json::json!({
            "asset_id": slot.asset_id,
            "path": slot.package_path, "width": slot.width, "height": slot.height,
        })).collect::<Vec<_>>(),
    });
    if doc.editor_state().cursor_preview_bindings.is_some() {
        report["cursor_preview"] = serde_json::json!({
            "code": "CURSOR_PREVIEW_RUNTIME_UNSUPPORTED",
            "message": "Mouse mappings are preserved in ZipziCursorPreview in model3.json. Standard Cubism runtimes require application-side input handling.",
        });
    }
    let mut files = BTreeMap::new();
    let mut add = |path: String, kind, bytes: Vec<u8>| -> Result<(), Status> {
        let sha256 = crate::content_sha256(&bytes);
        if files
            .insert(
                path.clone(),
                ExportFile {
                    kind,
                    bytes,
                    sha256,
                },
            )
            .is_some()
        {
            return Err(Status::error("ATTACHMENT_PATH_COLLISION", path));
        }
        Ok(())
    };
    add("model.moc3".into(), ExportFileKind::Moc, artifact.bytes)?;
    add(
        "model.model3.json".into(),
        ExportFileKind::Model,
        model3_json.into_bytes(),
    )?;
    add(
        "model.cdi3.json".into(),
        ExportFileKind::DisplayInfo,
        cdi_json.into_bytes(),
    )?;
    if let Some(content) = pose {
        add(
            "model.pose3.json".into(),
            ExportFileKind::Pose,
            content.into_bytes(),
        )?;
    }
    if let Some(content) = physics {
        add(
            "model.physics3.json".into(),
            ExportFileKind::Physics,
            content.into_bytes(),
        )?;
    }
    for (path, _, content) in expressions {
        add(path, ExportFileKind::Expression, content.into_bytes())?;
    }
    for (path, _, content) in motions {
        add(path, ExportFileKind::Motion, content.into_bytes())?;
    }
    for path in referenced {
        add(
            path.into(),
            ExportFileKind::Attachment,
            managed[path]
                .bytes
                .as_ref()
                .ok_or_else(|| Status::error("MISSING_PACKAGE_ATTACHMENT", path))?
                .as_ref()
                .clone(),
        )?;
    }
    for slot in artifact.textures {
        add(
            slot.package_path,
            ExportFileKind::Texture,
            verified
                .remove(slot.asset_id.as_str())
                .expect("verified texture"),
        )?;
    }
    let references = model_references(&model3)?;
    for reference in &references {
        if !files.contains_key(&reference.to) {
            return Err(Status::error("MISSING_PACKAGE_ATTACHMENT", &reference.to));
        }
    }
    let source_paths = protected_paths.to_vec();
    Ok(ExportPlan {
        files,
        report,
        source_paths,
        references,
        source: doc.content_id(),
    })
}

fn model_references(model: &Value) -> Result<Vec<PackageReference>, Status> {
    let refs = &model["FileReferences"];
    let mut targets = Vec::new();
    for key in [
        "Moc",
        "DisplayInfo",
        "Physics",
        "Pose",
        "UserData",
        "MotionSync",
    ] {
        if let Some(value) = refs.get(key) {
            targets.push(value);
        }
    }
    if let Some(textures) = refs.get("Textures").and_then(Value::as_array) {
        targets.extend(textures);
    }
    if let Some(expressions) = refs.get("Expressions").and_then(Value::as_array) {
        for item in expressions {
            targets.push(&item["File"]);
        }
    }
    if let Some(groups) = refs.get("Motions").and_then(Value::as_object) {
        for entries in groups.values().filter_map(Value::as_array) {
            for item in entries {
                targets.push(&item["File"]);
                if let Some(sound) = item.get("Sound") {
                    targets.push(sound);
                }
            }
        }
    }
    targets
        .into_iter()
        .map(|target| {
            target
                .as_str()
                .map(|to| PackageReference {
                    from: "model.model3.json".into(),
                    to: to.into(),
                })
                .ok_or_else(|| {
                    Status::error("INVALID_MODEL3_JSON", "File reference must be a string")
                })
        })
        .collect()
}
