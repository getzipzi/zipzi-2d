//! Model3/MOC3/PSD import assembly and attachment preservation.
mod animations;
use super::{ImportedProject, ProjectImporter, ProjectResult, ResourceDiagnostic};
use crate::filesystem::{self as io};

use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};
use zipzi_core::document::{valid_attachment_path, PackageAttachment};
use zipzi_core::state::DocumentState;
use zipzi_core::Status;
use zipzi_moc3::{import_from_bare_moc3, import_from_model3_json, ImportReport};
use zipzi_psd::{import_psd_with_masks, ImportReport as PsdImportReport};

impl ProjectImporter {
    pub fn import_model3(
        &self,
        path: &Path,
    ) -> (ProjectResult, Option<ImportedProject>, Option<ImportReport>) {
        let content = match fs::read_to_string(path) {
            Ok(c) => c,
            Err(e) => {
                return (
                    ProjectResult::failed(
                        "PROJECT_IO",
                        &format!("Read model3 JSON {}: {}", path.display(), e),
                    ),
                    None,
                    None,
                );
            }
        };
        let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
        let mut res = match import_from_model3_json(&content, base_dir) {
            Ok(r) => r,
            Err(s) => return (ProjectResult::from_status(s), None, None),
        };

        let model3 = match serde_json::from_str::<serde_json::Value>(&content) {
            Ok(root) => root,
            Err(error) => {
                return (
                    ProjectResult::failed("INVALID_MODEL3_JSON", &error.to_string()),
                    None,
                    None,
                );
            }
        };
        let file_refs = &model3["FileReferences"];
        let cdi_ref = file_refs
            .get("DisplayInfo")
            .filter(|value| !value.is_null())
            .cloned();
        let cdi_diagnostics = if let Some(reference) = cdi_ref {
            let Some(relative) = reference.as_str() else {
                return (
                    ProjectResult::failed(
                        "INVALID_MODEL3_JSON",
                        "DisplayInfo path must be a string",
                    ),
                    None,
                    None,
                );
            };
            let path = Path::new(relative);
            if relative.is_empty()
                || path.components().any(|component| {
                    !matches!(
                        component,
                        std::path::Component::Normal(_) | std::path::Component::CurDir
                    )
                })
            {
                return (
                    ProjectResult::failed(
                        "INVALID_MODEL3_JSON",
                        "DisplayInfo path must stay inside the model directory",
                    ),
                    None,
                    None,
                );
            }
            let source = base_dir.join(path);
            let source = match source.canonicalize() {
                Ok(path) => path,
                Err(error) => {
                    return (
                        ProjectResult::failed(
                            "CDI_IO_ERROR",
                            &format!("Resolve DisplayInfo {}: {error}", source.display()),
                        ),
                        None,
                        None,
                    );
                }
            };
            if !base_dir
                .canonicalize()
                .is_ok_and(|base| source.starts_with(base))
            {
                return (
                    ProjectResult::failed(
                        "INVALID_MODEL3_JSON",
                        "DisplayInfo path must resolve inside the model directory",
                    ),
                    None,
                    None,
                );
            }
            let text = match fs::read_to_string(&source) {
                Ok(text) => text,
                Err(error) => {
                    return (
                        ProjectResult::failed(
                            "CDI_IO_ERROR",
                            &format!("Read DisplayInfo {}: {error}", source.display()),
                        ),
                        None,
                        None,
                    );
                }
            };
            match crate::import_cdi3(&res.document, &text) {
                Ok(imported) => {
                    res.document = imported.candidate;
                    res.report
                        .unimported_attachments
                        .retain(|item| !item.starts_with("DisplayInfo:"));
                    imported.diagnostics
                }
                Err(error) => {
                    return (
                        ProjectResult::failed(
                            &error.code,
                            &format!("{}: {}", error.path, error.message),
                        ),
                        None,
                        None,
                    );
                }
            }
        } else {
            Vec::new()
        };

        let pose_diagnostics =
            if let Some(reference) = file_refs.get("Pose").filter(|value| !value.is_null()) {
                let Some(relative) = reference.as_str() else {
                    return (
                        ProjectResult::failed("INVALID_MODEL3_JSON", "Pose path must be a string"),
                        None,
                        None,
                    );
                };
                let text = match read_model_attachment(base_dir, relative, "Pose") {
                    Ok((_, text)) => text,
                    Err(status) => return (ProjectResult::from_status(status), None, None),
                };
                let id = stable_pose_id(&res.document);
                match crate::import_pose3(&res.document, &id, &text) {
                    Ok(imported) => {
                        res.document = imported.candidate;
                        res.report
                            .unimported_attachments
                            .retain(|item| !item.starts_with("Pose:"));
                        imported.diagnostics
                    }
                    Err(error) => {
                        return (
                            ProjectResult::failed(
                                &error.code,
                                &format!("Pose {}: {}", error.path, error.message),
                            ),
                            None,
                            None,
                        )
                    }
                }
            } else {
                Vec::new()
            };

        let physics_diagnostics = if let Some(reference) =
            file_refs.get("Physics").filter(|value| !value.is_null())
        {
            let Some(relative) = reference.as_str() else {
                return (
                    ProjectResult::failed("INVALID_MODEL3_JSON", "Physics path must be a string"),
                    None,
                    None,
                );
            };
            if !valid_attachment_path(relative) {
                return (
                    ProjectResult::failed("INVALID_ATTACHMENT_PATH", relative),
                    None,
                    None,
                );
            }
            if !base_dir.join(relative).is_file() {
                vec![crate::PhysicsDiagnostic {
                    code: "MISSING_PHYSICS_ATTACHMENT".into(),
                    path: "$.FileReferences.Physics".into(),
                    message: format!("{relative} is absent"),
                }]
            } else {
                let text = match read_model_attachment(base_dir, relative, "Physics") {
                    Ok((_, text)) => text,
                    Err(status) => return (ProjectResult::from_status(status), None, None),
                };
                let id = stable_attachment_id(&res.document, b"physics");
                match crate::import_physics3(&res.document, &id, &text) {
                    Ok(imported) => {
                        res.document = imported.candidate;
                        res.report
                            .unimported_attachments
                            .retain(|item| !item.starts_with("Physics:"));
                        imported.diagnostics
                    }
                    Err(error) => {
                        return (
                            ProjectResult::failed(
                                &error.code,
                                &format!("Physics {}: {}", error.path, error.message),
                            ),
                            None,
                            None,
                        )
                    }
                }
            }
        } else {
            Vec::new()
        };

        let mut referenced_animations = HashSet::new();
        let expression_diagnostics = match animations::import_expressions(
            &mut res,
            file_refs,
            base_dir,
            &mut referenced_animations,
        ) {
            Ok(diagnostics) => diagnostics,
            Err(error) => return (error, None, None),
        };
        let motion_diagnostics = match animations::import_motions(
            &mut res,
            file_refs,
            base_dir,
            &mut referenced_animations,
        ) {
            Ok(diagnostics) => diagnostics,
            Err(error) => return (error, None, None),
        };

        let settings = match crate::model3::import_settings(&res.document, &model3) {
            Ok(settings) => settings,
            Err(status) => return (ProjectResult::from_status(status), None, None),
        };
        let result = import_edit(&mut res.document, |builder| {
            builder.set_model3_settings(settings)
        });
        if let Err(status) = result {
            return (ProjectResult::from_status(status), None, None);
        }
        res.report.unimported_attachments.retain(|item| {
            !item.starts_with("Groups:")
                && !item.starts_with("Layout:")
                && !item.starts_with("HitAreas:")
        });
        let mut managed_diagnostics = Vec::new();
        let mut managed = Vec::new();
        let mut paths = std::collections::HashSet::new();
        let referenced_files = res
            .document
            .model3_settings()
            .runtime_attachment_refs()
            .map(|(kind, reference)| {
                (
                    kind,
                    res.document.attachment_path(reference).unwrap().to_owned(),
                )
            })
            .chain(
                res.document
                    .motion_groups()
                    .iter()
                    .flat_map(|group| group.entries.iter())
                    .filter_map(|entry| {
                        entry.sound.as_ref().map(|path| {
                            (
                                "Sound",
                                res.document.attachment_path(path).unwrap().to_string(),
                            )
                        })
                    }),
            );
        for (kind, path) in referenced_files {
            if !valid_attachment_path(&path) {
                return (
                    ProjectResult::failed("INVALID_ATTACHMENT_PATH", &path),
                    None,
                    None,
                );
            }
            if !paths.insert(path.clone()) {
                continue;
            }
            if !base_dir.join(&path).is_file() {
                managed_diagnostics.push(ResourceDiagnostic {
                    asset_id: path.clone(),
                    code: format!("MISSING_{}_ATTACHMENT", kind.to_uppercase()),
                    message: format!("{kind} {path} is absent"),
                });
                continue;
            }
            let bytes = match read_model_attachment_bytes(base_dir, &path, kind) {
                Ok(bytes) => bytes,
                Err(status) => return (ProjectResult::from_status(status), None, None),
            };
            if kind == "UserData" && serde_json::from_slice::<serde_json::Value>(&bytes).is_err() {
                return (
                    ProjectResult::failed("INVALID_USERDATA_JSON", &path),
                    None,
                    None,
                );
            }
            if kind == "MotionSync" {
                if let Err(status) = crate::model3::validate_motion_sync(&bytes, &path) {
                    return (ProjectResult::from_status(status), None, None);
                }
            }
            managed.push(PackageAttachment {
                id: uuid::Uuid::new_v4().to_string(),
                path,
                bytes: Some(std::sync::Arc::new(bytes)),
            });
        }
        if let Err(status) = register_package_attachments(&mut res.document, managed) {
            return (ProjectResult::from_status(status), None, None);
        }
        for (kind, _) in res.document.model3_settings().runtime_attachment_refs() {
            let missing_code = format!("MISSING_{}_ATTACHMENT", kind.to_uppercase());
            if !managed_diagnostics
                .iter()
                .any(|item| item.code == missing_code)
            {
                let prefix = format!("{kind}:");
                res.report
                    .unimported_attachments
                    .retain(|item| !item.starts_with(&prefix));
            }
        }
        let mut project_result = ProjectResult::ok();
        for d in &res.diagnostics {
            project_result.diagnostics.push(ResourceDiagnostic {
                asset_id: d.code.clone(),
                code: d.code.clone(),
                message: d.message.clone(),
            });
        }
        for diagnostic in cdi_diagnostics {
            project_result.diagnostics.push(ResourceDiagnostic {
                asset_id: "DisplayInfo".into(),
                code: diagnostic.code,
                message: format!("{}: {}", diagnostic.path, diagnostic.message),
            });
        }
        for diagnostic in pose_diagnostics {
            project_result.diagnostics.push(ResourceDiagnostic {
                asset_id: "Pose".into(),
                code: diagnostic.code,
                message: format!("{}: {}", diagnostic.path, diagnostic.message),
            });
        }
        for diagnostic in physics_diagnostics {
            project_result.diagnostics.push(ResourceDiagnostic {
                asset_id: "Physics".into(),
                code: diagnostic.code,
                message: format!("{}: {}", diagnostic.path, diagnostic.message),
            });
        }
        project_result.diagnostics.extend(expression_diagnostics);
        project_result.diagnostics.extend(motion_diagnostics);
        project_result.diagnostics.extend(managed_diagnostics);
        let discovered_animations = animations::import_unreferenced_animations(
            &mut res.document,
            path,
            base_dir,
            &referenced_animations,
            &mut project_result.diagnostics,
        );
        let mut incomplete = res.report.unimported_attachments.clone();
        incomplete.extend(
            project_result
                .diagnostics
                .iter()
                .filter(|item| {
                    matches!(
                        item.code.as_str(),
                        "MISSING_MOTION_ATTACHMENT"
                            | "MISSING_SOUND_ATTACHMENT"
                            | "MISSING_USERDATA_ATTACHMENT"
                    )
                })
                .map(|item| format!("{}: {}", item.code, item.asset_id)),
        );
        let result = import_edit(&mut res.document, |builder| {
            builder.set_missing_attachments(incomplete)
        });
        if let Err(status) = result {
            return (ProjectResult::from_status(status), None, None);
        }
        for w in &res.report.warnings {
            project_result.warnings.push(w.clone());
        }

        let mut snapshot = match self.capture_files(
            res.document,
            &res.textures,
            &mut project_result.diagnostics,
        ) {
            Ok(value) => value,
            Err(status) => return (ProjectResult::from_status(status), None, None),
        };

        match io::local_path(path) {
            Ok(source) => snapshot.protected_paths.push(source),
            Err(status) => return (ProjectResult::from_status(status), None, None),
        }
        fn sources(value: &serde_json::Value, root: &Path, out: &mut Vec<PathBuf>) {
            match value {
                serde_json::Value::String(v) => {
                    if let Ok(path) = root.join(v).canonicalize() {
                        out.push(path);
                    }
                }
                serde_json::Value::Object(v) => {
                    for value in v.values() {
                        sources(value, root, out)
                    }
                }
                serde_json::Value::Array(v) => {
                    for value in v {
                        sources(value, root, out)
                    }
                }
                _ => {}
            }
        }
        sources(file_refs, base_dir, &mut snapshot.protected_paths);
        snapshot.protected_paths.extend(discovered_animations);
        (project_result, Some(snapshot), Some(res.report))
    }

    pub fn import_bare_moc3(
        &self,
        moc3_path: &Path,
        texture_map: &HashMap<usize, PathBuf>,
    ) -> (ProjectResult, Option<ImportedProject>, Option<ImportReport>) {
        let bytes = match fs::read(moc3_path) {
            Ok(b) => b,
            Err(e) => {
                return (
                    ProjectResult::failed(
                        "PROJECT_IO",
                        &format!("Read MOC3 {}: {}", moc3_path.display(), e),
                    ),
                    None,
                    None,
                );
            }
        };
        let res = match import_from_bare_moc3(&bytes, texture_map) {
            Ok(r) => r,
            Err(s) => return (ProjectResult::from_status(s), None, None),
        };

        let mut project_result = ProjectResult::ok();
        for d in &res.diagnostics {
            project_result.diagnostics.push(ResourceDiagnostic {
                asset_id: d.code.clone(),
                code: d.code.clone(),
                message: d.message.clone(),
            });
        }
        for w in &res.report.warnings {
            project_result.warnings.push(w.clone());
        }

        let mut snapshot = match self.capture_files(
            res.document,
            &res.textures,
            &mut project_result.diagnostics,
        ) {
            Ok(value) => value,
            Err(status) => return (ProjectResult::from_status(status), None, None),
        };

        match io::local_path(moc3_path) {
            Ok(source) => snapshot.protected_paths.push(source),
            Err(status) => return (ProjectResult::from_status(status), None, None),
        }
        (project_result, Some(snapshot), Some(res.report))
    }

    /// Decode and capture PSD artwork without owning or publishing a live model.
    pub fn import_psd(&self, source: &Path) -> Result<(ImportedProject, PsdImportReport), Status> {
        self.import_psd_with_masks(source, false)
    }

    pub fn import_psd_with_masks(
        &self,
        source: &Path,
        preserve_masks: bool,
    ) -> Result<(ImportedProject, PsdImportReport), Status> {
        let bytes = read_psd_bytes(source)?;
        let bundle = import_psd_with_masks(&bytes, preserve_masks)
            .map_err(|error| Status::error(error.code, error.message))?;
        let mut builder = bundle.document.builder();
        let mut images = Vec::new();
        for asset in bundle.assets {
            let image = self.resources.adopt_image(crate::prepare_png_content(
                asset.bytes.into(),
                self.resources.budget(),
            )?)?;
            let mut record = builder.asset(&asset.id).unwrap().clone();
            record.content = image_content(&image);
            builder.replace_asset(record)?;
            images.push(image);
        }
        let document = builder.freeze()?.state;
        let resources = crate::ResourceView::default()
            .with_images(images)
            .for_state(&document)?;
        Ok((
            ImportedProject {
                document,
                resources,
                protected_paths: vec![source.canonicalize().map_err(io::io_error)?],
            },
            bundle.report,
        ))
    }
}

pub(super) fn read_psd_bytes(source: &Path) -> Result<Vec<u8>, Status> {
    let size = fs::metadata(source).map_err(io::io_error)?.len();
    if size > 512 * 1024 * 1024 {
        return Err(Status::error("PSD_LIMIT", "PSD exceeds 512 MiB"));
    }
    fs::read(source).map_err(io::io_error)
}

fn read_model_attachment(
    base_dir: &Path,
    relative: &str,
    kind: &str,
) -> Result<(PathBuf, String), Status> {
    let path = Path::new(relative);
    if relative.is_empty()
        || path.components().any(|component| {
            !matches!(
                component,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        })
    {
        return Err(Status::error(
            "INVALID_MODEL3_JSON",
            format!("{kind} path must stay inside the model directory"),
        ));
    }
    let source = base_dir.join(path);
    let source = source.canonicalize().map_err(|error| {
        Status::error(
            "ATTACHMENT_IO_ERROR",
            format!("Resolve {kind} {}: {error}", source.display()),
        )
    })?;
    if !base_dir
        .canonicalize()
        .is_ok_and(|base| source.starts_with(base))
    {
        return Err(Status::error(
            "INVALID_MODEL3_JSON",
            format!("{kind} path resolves outside the model directory"),
        ));
    }
    let text = fs::read_to_string(&source).map_err(|error| {
        Status::error(
            "ATTACHMENT_IO_ERROR",
            format!("Read {kind} {}: {error}", source.display()),
        )
    })?;
    Ok((source, text))
}

fn read_model_attachment_bytes(
    base_dir: &Path,
    relative: &str,
    kind: &str,
) -> Result<Vec<u8>, Status> {
    if !valid_attachment_path(relative) {
        return Err(Status::error("INVALID_ATTACHMENT_PATH", relative));
    }
    let source = base_dir.join(relative);
    let source = source.canonicalize().map_err(|error| {
        Status::error(
            "ATTACHMENT_IO_ERROR",
            format!("Resolve {kind} {}: {error}", source.display()),
        )
    })?;
    if !base_dir
        .canonicalize()
        .is_ok_and(|base| source.starts_with(base))
    {
        return Err(Status::error(
            "INVALID_ATTACHMENT_PATH",
            format!("{kind} resolves outside model directory"),
        ));
    }
    fs::read(&source).map_err(|error| {
        Status::error(
            "ATTACHMENT_IO_ERROR",
            format!("Read {kind} {}: {error}", source.display()),
        )
    })
}

fn stable_package_id(
    document_id: &str,
    parts: &[&[u8]],
    contains_id: impl Fn(&str) -> bool,
) -> String {
    for salt in 0u64.. {
        let mut digest = Sha256::new();
        digest.update(document_id);
        for part in parts {
            digest.update(part);
        }
        digest.update(salt.to_le_bytes());
        let mut bytes: [u8; 16] = digest.finalize()[..16]
            .try_into()
            .expect("SHA-256 has 16 bytes");
        bytes[6] = (bytes[6] & 0x0f) | 0x80;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let id = format!(
            "{}-{}-{}-{}-{}",
            &hex[..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..]
        );
        if !contains_id(&id) {
            return id;
        }
    }
    unreachable!("salt space exhausted")
}

fn stable_pose_id(document: &DocumentState) -> String {
    stable_attachment_id(document, b"pose")
}

fn stable_attachment_id(document: &DocumentState, marker: &[u8]) -> String {
    stable_package_id(document.id(), &[marker], |id| document.contains_id(id))
}

fn import_edit(
    state: &mut DocumentState,
    edit: impl FnOnce(&mut zipzi_core::state::DocumentBuilder) -> Result<(), Status>,
) -> Result<(), Status> {
    let mut builder = state.builder();
    edit(&mut builder)?;
    *state = builder.freeze()?.state;
    Ok(())
}
fn register_package_attachments(
    state: &mut DocumentState,
    attachments: Vec<PackageAttachment>,
) -> Result<(), Status> {
    if attachments.is_empty() && state.package_attachments().is_empty() {
        return Ok(());
    }
    let paths: HashMap<_, _> = attachments
        .iter()
        .map(|a| (a.path.clone(), a.id.clone()))
        .collect();
    let resolve = |r: &mut zipzi_core::document::AttachmentRef| {
        if let zipzi_core::document::AttachmentRef::Unresolved { path } = r {
            if let Some(id) = paths.get(path) {
                *r = zipzi_core::document::AttachmentRef::Resolved {
                    attachment_id: id.clone(),
                };
            }
        }
    };
    import_edit(state, |b| {
        b.set_package_attachments(attachments)?;
        let mut groups = b.motion_groups().clone();
        let mut roots = b.motion_roots().clone();
        let mut settings = b.model3_settings().clone();
        for e in groups
            .iter_mut()
            .flat_map(|g| &mut g.entries)
            .chain(&mut roots)
        {
            if let Some(r) = &mut e.sound {
                resolve(r);
            }
        }
        for r in [&mut settings.user_data, &mut settings.motion_sync]
            .into_iter()
            .flatten()
        {
            resolve(r);
        }
        b.set_motion_groups(groups)?;
        b.set_motion_roots(roots)?;
        b.set_model3_settings(settings)
    })
}
fn image_content(image: &crate::ImageResource) -> zipzi_core::state::AssetContent {
    zipzi_core::state::AssetContent::Image {
        resource: image.key(),
        width: image.width(),
        height: image.height(),
    }
}
impl ProjectImporter {
    fn capture_files(
        &self,
        state: DocumentState,
        descriptors: &[zipzi_moc3::TextureSlotInfo],
        diagnostics: &mut Vec<ResourceDiagnostic>,
    ) -> Result<ImportedProject, Status> {
        let mut b = state.builder();
        let mut images = Vec::new();
        let mut cropped = HashMap::new();
        let mut protected_paths = Vec::new();
        let mut pages = Vec::new();
        for id in state.asset_order() {
            let record = state.asset(id).unwrap();
            let zipzi_core::state::AssetContent::Unresolved { source } = &record.content else {
                continue;
            };
            if source.starts_with("cubism-texture-slot:") {
                continue;
            }
            let Some(descriptor) = descriptors
                .iter()
                .find(|d| d.source == *source && d.width > 0 && d.height > 0)
            else {
                continue;
            };
            pages.push((record, source, descriptor));
        }
        // Decode larger pages before retained crops consume the decode workspace.
        pages.sort_by_key(|(_, _, descriptor)| {
            std::cmp::Reverse(u64::from(descriptor.width) * u64::from(descriptor.height))
        });
        let users = crate::atlas::mesh_texture_users(&state);
        for (record, source, descriptor) in pages {
            let captured = crate::prepare_image_content_with_budget(
                Path::new(source),
                self.resources.budget(),
            )
            .and_then(|image| {
                let content = image.content();
                if (content.width, content.height) != (descriptor.width, descriptor.height)
                    || (!descriptor.sha256.is_empty() && content.sha256 != descriptor.sha256)
                {
                    return Err(Status::error("RESOURCE_CHANGED", source));
                }
                self.resources.adopt_image(image)
            });
            match captured {
                Ok(image) => {
                    protected_paths.push(io::local_path(Path::new(source))?);
                    if let Some(meshes) = users.get(&record.id) {
                        crate::atlas::unpack_atlas_page(
                            &mut b,
                            meshes,
                            &image.texture(),
                            &self.resources,
                            &mut cropped,
                        )?;
                        b.remove_asset(&record.id)?;
                    } else {
                        let mut record = record.clone();
                        record.content = image_content(&image);
                        b.replace_asset(record)?;
                        images.push(image);
                    }
                }
                Err(status) => diagnostics.push(ResourceDiagnostic {
                    asset_id: record.id.clone(),
                    code: status.code,
                    message: status.message,
                }),
            }
        }
        let document = b.freeze()?.state;
        let resources = crate::ResourceView::default()
            .with_images(images.into_iter().chain(cropped.into_values()))
            .for_state(&document)?;
        // Reap the final page's weak buffer entries even if no more allocations follow.
        self.resources.budget().usage();
        Ok(ImportedProject {
            document,
            resources,
            protected_paths,
        })
    }
}

#[cfg(test)]
mod atlas_capture_tests {
    use super::*;
    use zipzi_core::state::{AssetContent, AssetRecord};
    use zipzi_core::{Mesh, Vec2};

    #[test]
    fn captures_multiple_atlases_under_a_single_page_decode_budget() {
        let directory = tempfile::tempdir().unwrap();
        let store = crate::ResourceStore::new(crate::ImageMemoryBudget::new(40 << 10));
        let importer = ProjectImporter {
            resources: store.clone(),
        };
        let mut builder = DocumentState::new(
            uuid::Uuid::new_v4().to_string(),
            zipzi_core::Canvas::new(64., 64., Vec2::default(), 1.).into(),
        )
        .unwrap()
        .builder();
        let mut descriptors = Vec::new();
        for slot in 0..2 {
            let path = directory.path().join(format!("{slot}.png"));
            let mut encoder = png::Encoder::new(fs::File::create(&path).unwrap(), 64, 64);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&vec![100 + slot as u8; 64 * 64 * 4])
                .unwrap();
            let asset_id = uuid::Uuid::new_v4().to_string();
            let source = path.to_str().unwrap().to_owned();
            builder
                .create_asset(AssetRecord {
                    id: asset_id.clone(),
                    name: format!("Page {slot}"),
                    content: AssetContent::Unresolved {
                        source: source.clone(),
                    },
                })
                .unwrap();
            builder
                .create_mesh(Mesh {
                    id: uuid::Uuid::new_v4().to_string(),
                    runtime_id: format!("Mesh{slot}"),
                    texture_asset_id: asset_id.clone().into(),
                    vertex_ids: vec![0, 1, 2],
                    base_positions: vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)],
                    uvs: vec![
                        Vec2::new(0.25, 0.25),
                        Vec2::new(0.5, 0.25),
                        Vec2::new(0.25, 0.5),
                    ],
                    triangles: vec![[0, 1, 2]],
                    ..Default::default()
                })
                .unwrap();
            descriptors.push(zipzi_moc3::TextureSlotInfo {
                slot,
                asset_id,
                name: String::new(),
                source,
                width: 64,
                height: 64,
                sha256: String::new(),
            });
        }
        let state = builder.freeze().unwrap().state;
        let mut diagnostics = Vec::new();
        let project = importer
            .capture_files(state, &descriptors, &mut diagnostics)
            .unwrap();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(project.resources.len(), 2);
        assert_eq!(project.document.asset_order().len(), 2);
        let usage = store.budget().usage();
        assert_eq!(usage.png_bytes, 0);
        assert!(usage.rgba_bytes < 16 << 10);
    }
}
