use super::{read_model_attachment, stable_package_id, ProjectResult, ResourceDiagnostic};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use zipzi_core::document::MotionRegistration;
use zipzi_core::state::{DocumentBuilder, DocumentState};
use zipzi_core::Status;

pub(super) fn import_expressions(
    res: &mut zipzi_moc3::ImportResult,
    file_refs: &serde_json::Value,
    base_dir: &Path,
    referenced_animations: &mut HashSet<PathBuf>,
) -> Result<Vec<ResourceDiagnostic>, ProjectResult> {
    let mut expression_diagnostics = Vec::new();
    let Some(references) = file_refs
        .get("Expressions")
        .filter(|value| !value.is_null())
    else {
        return Ok(expression_diagnostics);
    };
    let Some(references) = references.as_array() else {
        return Err(ProjectResult::failed(
            "INVALID_MODEL3_JSON",
            "Expressions must be an array",
        ));
    };
    let mut expression_paths = HashMap::new();
    let mut sources = HashMap::new();
    let mut batch = ModelAnimationBatch::new(&res.document);
    for (index, registration) in references.iter().enumerate() {
        let Some(name) = registration.get("Name").and_then(|value| value.as_str()) else {
            return Err(ProjectResult::failed(
                "INVALID_MODEL3_JSON",
                &format!("Expressions[{index}].Name must be a string"),
            ));
        };
        let Some(relative) = registration.get("File").and_then(|value| value.as_str()) else {
            return Err(ProjectResult::failed(
                "INVALID_MODEL3_JSON",
                &format!("Expressions[{index}].File must be a string"),
            ));
        };
        if let Some(previous) = expression_paths.insert(name, relative) {
            if previous == relative {
                continue;
            }
            return Err(ProjectResult::failed(
                "DUPLICATE_EXPRESSION_NAME",
                &format!("Expressions[{index}].Name {name} has conflicting files"),
            ));
        }
        let (source, text) = read_model_attachment(base_dir, relative, "Expression")
            .map_err(ProjectResult::from_status)?;
        referenced_animations.insert(source);
        let origin = format!("Expressions[{index}] ({relative})");
        let id = zipzi_core::state::model3_expression_id(batch.document.id(), index, name, |id| {
            batch.staged_ids.contains(id) || batch.document.contains_id(id)
        });
        if let Err(status) = batch.add_expression(&id, name, &text, &mut expression_diagnostics) {
            return Err(ProjectResult::failed(
                &status.code,
                &format!("{origin}: {}", status.message),
            ));
        }
        sources.insert(id, origin);
    }
    res.document = batch
        .finish_registered(&sources)
        .map_err(ProjectResult::from_status)?;
    res.report
        .unimported_attachments
        .retain(|item| !item.starts_with("Expressions:"));
    Ok(expression_diagnostics)
}

pub(super) fn import_motions(
    res: &mut zipzi_moc3::ImportResult,
    file_refs: &serde_json::Value,
    base_dir: &Path,
    referenced_animations: &mut HashSet<PathBuf>,
) -> Result<Vec<ResourceDiagnostic>, ProjectResult> {
    let mut motion_diagnostics = Vec::new();
    let Some(references) = file_refs.get("Motions").filter(|value| !value.is_null()) else {
        return Ok(motion_diagnostics);
    };
    let Some(groups) = references.as_object() else {
        return Err(ProjectResult::failed(
            "INVALID_MODEL3_JSON",
            "Motions must be an object",
        ));
    };
    let mut imported_paths: HashMap<String, String> = HashMap::new();
    let mut motion_groups = Vec::new();
    let mut sources = HashMap::new();
    let mut motions = ModelAnimationBatch::new(&res.document);
    for (group_name, entries) in groups {
        let Some(entries) = entries.as_array() else {
            return Err(ProjectResult::failed(
                "INVALID_MODEL3_JSON",
                &format!("Motions.{group_name} must be an array"),
            ));
        };
        let mut registrations = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            let Some(object) = entry.as_object() else {
                return Err(ProjectResult::failed(
                    "INVALID_MODEL3_JSON",
                    &format!("Motions.{group_name}[{index}] must be an object"),
                ));
            };
            let Some(relative) = object.get("File").and_then(|value| value.as_str()) else {
                return Err(ProjectResult::failed(
                    "INVALID_MODEL3_JSON",
                    &format!("Motions.{group_name}[{index}].File must be a string"),
                ));
            };
            let valid_path = !relative.is_empty()
                && Path::new(relative).components().all(|component| {
                    matches!(
                        component,
                        std::path::Component::Normal(_) | std::path::Component::CurDir
                    )
                });
            if !valid_path {
                return Err(ProjectResult::failed(
                    "INVALID_MODEL3_JSON",
                    &format!("Motions.{group_name}[{index}].File escapes model directory"),
                ));
            }
            if !base_dir.join(relative).is_file() {
                motion_diagnostics.push(ResourceDiagnostic {
                    asset_id: relative.into(),
                    code: "MISSING_MOTION_ATTACHMENT".into(),
                    message: format!("Motions.{group_name}[{index}].File is absent"),
                });
                continue;
            }
            let fade = |key: &str| {
                let Some(value) = object.get(key) else {
                    return Ok(None);
                };
                value.as_f64()
                    .map(|number| number as f32)
                    .filter(|number| number.is_finite() && *number >= 0.0)
                    .map(Some)
                    .ok_or_else(|| ProjectResult::failed(
                        "INVALID_MODEL3_JSON",
                        &format!("Motions.{group_name}[{index}].{key} must be nonnegative finite number"),
                    ))
            };
            let fade_in = fade("FadeInTime")?;
            let fade_out = fade("FadeOutTime")?;
            let sound = match object.get("Sound") {
                None => None,
                Some(value) => match value.as_str() {
                    Some(value) => Some(value.to_string()),
                    None => {
                        return Err(ProjectResult::failed(
                            "INVALID_MODEL3_JSON",
                            &format!("Motions.{group_name}[{index}].Sound must be a string"),
                        ))
                    }
                },
            };
            let origin = format!("Motions.{group_name}[{index}] ({relative})");
            let clip_id = if let Some(id) = imported_paths.get(relative) {
                id.clone()
            } else {
                let (source, text) = read_model_attachment(base_dir, relative, "Motion")
                    .map_err(ProjectResult::from_status)?;
                referenced_animations.insert(source);
                let source_file = relative.rsplit('/').next().unwrap_or(relative);
                let mut name = source_file
                    .strip_suffix(".motion3.json")
                    .filter(|stem| !stem.is_empty())
                    .unwrap_or(source_file)
                    .to_string();
                if name.is_empty() {
                    name = format!("{group_name}_{index}");
                }
                let id = match motions.add_motion(relative, &name, &text, &mut motion_diagnostics) {
                    Ok(id) => id,
                    Err(status) => {
                        return Err(ProjectResult::failed(
                            &status.code,
                            &format!("{origin}: {}", status.message),
                        ))
                    }
                };
                sources.insert(id.clone(), origin.clone());
                imported_paths.insert(relative.to_string(), id.clone());
                id
            };
            let extensions = object
                .iter()
                .filter(|(key, _)| {
                    !matches!(
                        key.as_str(),
                        "File" | "FadeInTime" | "FadeOutTime" | "Sound"
                    )
                })
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            let registration_id = uuid::Uuid::new_v4().to_string();
            sources.insert(registration_id.clone(), origin);
            registrations.push(MotionRegistration {
                id: registration_id,
                clip_id,
                fade_in,
                fade_out,
                sound: sound.map(Into::into),
                extensions,
            });
        }
        let group_id = uuid::Uuid::new_v4().to_string();
        sources.insert(group_id.clone(), format!("Motions.{group_name}"));
        motion_groups.push(zipzi_core::document::MotionGroup {
            id: group_id,
            name: group_name.clone(),
            entries: registrations,
        });
    }
    let result = motions
        .builder
        .set_motion_groups(motion_groups)
        .and_then(|()| motions.builder.set_motion_roots(vec![]))
        .and_then(|()| motions.finish_registered(&sources));
    res.document = result.map_err(ProjectResult::from_status)?;
    res.report
        .unimported_attachments
        .retain(|item| !item.starts_with("Motions:"));
    Ok(motion_diagnostics)
}

enum AnimationSidecar {
    Expression,
    Motion,
}

struct DiscoveredAnimation {
    path: PathBuf,
    relative: String,
    name: String,
    kind: AnimationSidecar,
}

pub(super) fn import_unreferenced_animations(
    document: &mut DocumentState,
    model_path: &Path,
    base_dir: &Path,
    referenced: &HashSet<PathBuf>,
    diagnostics: &mut Vec<ResourceDiagnostic>,
) -> Vec<PathBuf> {
    let (Ok(base_dir), Ok(model_path)) = (base_dir.canonicalize(), model_path.canonicalize())
    else {
        return Vec::new();
    };
    let mut directories = vec![base_dir.clone()];
    let mut files = Vec::new();
    while let Some(directory) = directories.pop() {
        let Ok(entries) = fs::read_dir(directory) else {
            continue;
        };
        let entries: Vec<_> = entries.flatten().collect();
        // A nested model owns its subtree. A shared package root is ambiguous,
        // so only its explicitly registered animations are imported.
        if entries.iter().any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .to_ascii_lowercase()
                .ends_with(".model3.json")
                && entry
                    .file_type()
                    .is_ok_and(|kind| kind.is_file() || kind.is_symlink())
                && entry.path().canonicalize().ok().as_ref() != Some(&model_path)
        }) {
            continue;
        }
        for entry in entries {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                directories.push(entry.path());
            } else if file_type.is_file() {
                let file_name = entry.file_name();
                let file_name = file_name.to_string_lossy();
                let lower = file_name.to_ascii_lowercase();
                let (suffix, kind) = if lower.ends_with(".exp3.json") {
                    (".exp3.json", AnimationSidecar::Expression)
                } else if lower.ends_with(".motion3.json") {
                    (".motion3.json", AnimationSidecar::Motion)
                } else {
                    continue;
                };
                let stem = &file_name[..file_name.len() - suffix.len()];
                let name = if stem.is_empty() {
                    file_name.as_ref()
                } else {
                    stem
                };
                files.push((entry.path(), name.to_string(), kind));
            }
        }
    }
    files.sort_unstable_by(|a, b| a.0.cmp(&b.0));

    let mut sidecars = Vec::new();
    for (path, name, kind) in files {
        let Ok(source) = path.canonicalize() else {
            continue;
        };
        if !source.starts_with(&base_dir) || referenced.contains(&source) {
            continue;
        }
        let relative = path
            .strip_prefix(&base_dir)
            .expect("scanned model directory")
            .to_string_lossy()
            .into_owned();
        sidecars.push(DiscoveredAnimation {
            path: source,
            relative,
            name,
            kind,
        });
    }
    if sidecars.is_empty() {
        return Vec::new();
    }
    import_discovered_animations(document, &sidecars, diagnostics)
}

fn import_discovered_animations(
    document: &mut DocumentState,
    files: &[DiscoveredAnimation],
    diagnostics: &mut Vec<ResourceDiagnostic>,
) -> Vec<PathBuf> {
    let report_error = |file: &DiscoveredAnimation, status: Status| ResourceDiagnostic {
        asset_id: file.relative.clone(),
        code: status.code,
        message: format!("{}: {}", file.relative, status.message),
    };
    let mut batch = ModelAnimationBatch::new(document);
    let mut imported = Vec::new();
    let mut batch_diagnostics = Vec::new();
    for file in files {
        match batch.add_discovered(file, &mut batch_diagnostics) {
            Ok(()) => imported.push(file.path.clone()),
            Err(status) => batch_diagnostics.push(report_error(file, status)),
        }
    }
    if let Ok(state) = batch.finish() {
        *document = state;
        diagnostics.extend(batch_diagnostics);
        return imported;
    }

    // Discovered sidecars are optional. Isolate validation failures so a bad
    // clip only produces its own diagnostic and the other clips are kept.
    imported.clear();
    for file in files {
        let mut batch = ModelAnimationBatch::new(document);
        let mut file_diagnostics = Vec::new();
        let result = batch
            .add_discovered(file, &mut file_diagnostics)
            .and_then(|()| batch.finish());
        match result {
            Ok(state) => {
                *document = state;
                imported.push(file.path.clone());
                diagnostics.extend(file_diagnostics);
            }
            Err(status) => diagnostics.push(report_error(file, status)),
        }
    }
    imported
}

struct ModelAnimationBatch<'a> {
    document: &'a DocumentState,
    builder: DocumentBuilder,
    staged_ids: HashSet<String>,
    new_motion_roots: Vec<MotionRegistration>,
}

impl<'a> ModelAnimationBatch<'a> {
    fn new(document: &'a DocumentState) -> Self {
        Self {
            document,
            builder: document.builder(),
            staged_ids: HashSet::new(),
            new_motion_roots: Vec::new(),
        }
    }

    fn stable_id(&self, parts: &[&[u8]]) -> String {
        stable_package_id(self.document.id(), parts, |id| {
            self.staged_ids.contains(id) || self.document.contains_id(id)
        })
    }

    fn add_expression(
        &mut self,
        id: &str,
        name: &str,
        text: &str,
        diagnostics: &mut Vec<ResourceDiagnostic>,
    ) -> Result<(), Status> {
        let (asset, expression_diagnostics) =
            crate::expression::decode_expression_asset(self.document, id, name, text).map_err(
                |error| Status::error(error.code, format!("{}: {}", error.path, error.message)),
            )?;
        self.builder.create_expression(asset)?;
        self.staged_ids.insert(id.into());
        diagnostics.extend(expression_diagnostics.into_iter().map(|diagnostic| {
            ResourceDiagnostic {
                asset_id: name.into(),
                code: diagnostic.code,
                message: format!("{}: {}", diagnostic.path, diagnostic.message),
            }
        }));
        Ok(())
    }

    fn add_motion(
        &mut self,
        relative: &str,
        name: &str,
        text: &str,
        diagnostics: &mut Vec<ResourceDiagnostic>,
    ) -> Result<String, Status> {
        let id = self.stable_id(&[b"motion", relative.as_bytes()]);
        let name = unique_animation_name(name, &id, |name| {
            self.builder.motion_order().iter().any(|id| {
                self.builder
                    .motion(id)
                    .is_some_and(|clip| clip.name == name)
            })
        });
        let (clip, clip_diagnostics) =
            crate::motion::decode_motion_clip(self.document, &id, &name, text).map_err(
                |error| Status::error(error.code, format!("{}: {}", error.path, error.message)),
            )?;
        // New clip IDs use UUIDv8, like track and event IDs. Imported keys use UUIDv4.
        self.staged_ids.insert(id.clone());
        self.staged_ids
            .extend(clip.tracks.iter().map(|track| track.id.clone()));
        self.staged_ids
            .extend(clip.events.iter().map(|event| event.id.clone()));
        self.builder.create_motion(clip)?;
        diagnostics.extend(
            clip_diagnostics
                .into_iter()
                .map(|diagnostic| ResourceDiagnostic {
                    asset_id: relative.into(),
                    code: diagnostic.code,
                    message: format!("{}: {}", diagnostic.path, diagnostic.message),
                }),
        );
        Ok(id)
    }

    fn add_discovered(
        &mut self,
        file: &DiscoveredAnimation,
        diagnostics: &mut Vec<ResourceDiagnostic>,
    ) -> Result<(), Status> {
        let text = fs::read_to_string(&file.path).map_err(|error| {
            Status::error(
                "ATTACHMENT_IO_ERROR",
                format!("Read animation {}: {error}", file.path.display()),
            )
        })?;
        match file.kind {
            AnimationSidecar::Expression => {
                let id = self.stable_id(&[b"expression:", file.relative.as_bytes()]);
                let name = unique_animation_name(&file.name, &id, |name| {
                    self.builder.expression_order().iter().any(|id| {
                        self.builder
                            .expression(id)
                            .is_some_and(|asset| asset.name == name)
                    })
                });
                self.add_expression(&id, &name, &text, diagnostics)?;
            }
            AnimationSidecar::Motion => {
                let clip_id = self.add_motion(&file.relative, &file.name, &text, diagnostics)?;
                self.new_motion_roots.push(MotionRegistration {
                    id: uuid::Uuid::new_v4().to_string(),
                    clip_id,
                    fade_in: None,
                    fade_out: None,
                    sound: None,
                    extensions: Default::default(),
                });
            }
        }
        Ok(())
    }

    fn finish(mut self) -> Result<DocumentState, Status> {
        if !self.new_motion_roots.is_empty() {
            let mut roots = self.builder.motion_roots().clone();
            roots.append(&mut self.new_motion_roots);
            self.builder.set_motion_roots(roots)?;
        }
        Ok(self.builder.freeze()?.state)
    }

    fn finish_registered(
        mut self,
        sources: &HashMap<String, String>,
    ) -> Result<DocumentState, Status> {
        self.builder.validate_candidate().map_err(|mut status| {
            // Animation validation reports the record ID or a path starting with it.
            let id = status.message.split('.').next().unwrap_or_default();
            let source = sources.get(id).or_else(|| {
                uuid::Uuid::parse_str(id).ok()?;
                if let Some((asset, _)) = self.builder.expression_entry(id) {
                    return sources.get(&asset.id);
                }
                self.builder.motion_order().iter().find_map(|clip_id| {
                    let clip = self.builder.motion(clip_id)?;
                    let owns_id = clip
                        .tracks
                        .iter()
                        .any(|track| track.id == id || track.keys().any(|key| key.id == id))
                        || clip.events.iter().any(|event| event.id == id);
                    owns_id.then(|| sources.get(clip_id)).flatten()
                })
            });
            if let Some(source) = source {
                status.message = format!("{source}: {}", status.message);
            }
            status
        })?;
        self.finish()
    }
}

fn unique_animation_name(stem: &str, id: &str, is_taken: impl Fn(&str) -> bool) -> String {
    if !is_taken(stem) {
        return stem.to_owned();
    }
    let base = format!("{stem}-{}", &id[..8]);
    let mut name = base.clone();
    let mut suffix = 2;
    while is_taken(&name) {
        name = format!("{base}-{suffix}");
        suffix += 1;
    }
    name
}
