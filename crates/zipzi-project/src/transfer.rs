//! Native transfer adapters: fixed resource bytes and
//! complete grouped output. The editor never performs a second source read.
use crate::Publication;
use std::{
    fs,
    path::{Path, PathBuf},
};
use zipzi_core::{state::DocumentState, Status};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferFormat {
    Runtime,
    Psd,
    Spine,
}

type SpinePlan = Result<zipzi_spine::export::SpineExport, Vec<zipzi_spine::export::SpineIssue>>;

fn spine_plan_bytes(plan: &SpinePlan) -> usize {
    use zipzi_contract::binary_wire::WireWrite;
    match plan {
        Ok(export) => export
            .skeleton
            .capacity()
            .saturating_add(export.atlas.capacity())
            .saturating_add(export.images.expansion_bytes())
            .saturating_add(export.playback.expansion_bytes()),
        Err(issues) => issues.iter().fold(
            issues
                .capacity()
                .saturating_mul(size_of::<zipzi_spine::export::SpineIssue>()),
            |n, issue| {
                n.saturating_add(issue.object_id.capacity())
                    .saturating_add(issue.message.capacity())
                    .saturating_add(issue.clip_id.as_ref().map_or(0, String::capacity))
                    .saturating_add(issue.details.expansion_bytes())
            },
        ),
    }
}

pub struct TransferSnapshot {
    document: DocumentState,
    resources: crate::ResourceView,
    protected_paths: Vec<PathBuf>,
    spine: std::sync::OnceLock<SpinePlan>,
    version_label: Option<String>,
    bake: bool,
    spine_lease: Option<crate::TransferReservation>,
}
impl TransferSnapshot {
    pub fn new(
        document: DocumentState,
        resources: crate::ResourceView,
        protected_paths: Vec<PathBuf>,
    ) -> Result<Self, Status> {
        let resources = resources.for_state(&document)?;
        Ok(Self {
            document,
            resources,
            protected_paths,
            spine: Default::default(),
            version_label: None,
            bake: false,
            spine_lease: None,
        })
    }

    pub fn document(&self) -> &DocumentState {
        &self.document
    }
    fn spine(&self) -> Result<&zipzi_spine::export::SpineExport, Status> {
        self.spine_plan()
            .as_ref()
            .map_err(|issues| zipzi_spine::export::SpineIssue::status(issues))
    }
    fn spine_plan(&self) -> &SpinePlan {
        self.spine.get_or_init(|| {
            zipzi_spine::export::plan_with_options(
                &self.document,
                self.bake,
                self.version_label.as_deref(),
                || true,
                || Ok(()),
            )
            .expect("unconditional admission")
        })
    }
    pub fn spine_issues(&self) -> &[zipzi_spine::export::SpineIssue] {
        self.spine_plan().as_ref().err().map_or(&[], Vec::as_slice)
    }
    pub fn set_spine_version_label(&mut self, label: Option<String>) {
        if self.version_label != label {
            self.version_label = label;
            self.spine = Default::default();
            self.spine_lease = None;
        }
    }
    pub fn set_spine_baking(&mut self, bake: bool) {
        if self.bake != bake {
            self.bake = bake;
            self.spine = Default::default();
            self.spine_lease = None;
        }
    }
    pub fn prepare_spine(
        &mut self,
        budget: &crate::ImageMemoryBudget,
        keep_running: impl Fn() -> bool,
    ) -> Result<(), Status> {
        if !self.bake {
            self.document.check_flat_export(None)?;
        }
        if self.spine_lease.is_some() {
            return Ok(());
        }
        let lease = if let Some(plan) = self.spine.get() {
            budget.reserve_transfer(spine_plan_bytes(plan))?
        } else {
            let lease = budget
                .reserve_transfer(zipzi_spine::export::inspection_workspace(&self.document))?;
            let plan = zipzi_spine::export::plan_with_options(
                &self.document,
                self.bake,
                self.version_label.as_deref(),
                keep_running,
                || {
                    lease.ensure_at_least(
                        zipzi_spine::export::encoding_workspace(&self.document, self.bake)
                            .saturating_add(1 << 20),
                    )
                },
            )?;
            let retained = spine_plan_bytes(&plan);
            lease.ensure_at_least(retained)?;
            lease.shrink_to(retained);
            self.spine = plan.into();
            lease
        };
        self.spine_lease = Some(lease);
        Ok(())
    }
    pub fn with_export_settings(
        mut self,
        settings: zipzi_core::ExportSettings,
    ) -> Result<Self, Status> {
        let mut setup = self.document.setup();
        if setup.export != settings {
            setup.export = settings;
            let mut draft = self.document.builder();
            draft.set_setup(setup)?;
            self.document = draft.freeze()?.state;
            self.spine = Default::default();
            self.spine_lease = None;
        }
        Ok(self)
    }
    /// Estimate Spine job storage without materializing geometry or animation JSON.
    pub fn spine_job_workspace(&self) -> Result<usize, Status> {
        let mut bytes = match self.spine.get() {
            Some(plan @ Ok(_)) => {
                // Publication copies the cached skeleton, atlas and report into its output.
                self.spine_lease.as_ref().map_or_else(
                    || spine_plan_bytes(plan).saturating_mul(2),
                    crate::TransferReservation::reserved_bytes,
                )
            }
            Some(Err(issues)) => return Err(zipzi_spine::export::SpineIssue::status(issues)),
            None => {
                zipzi_spine::export::preflight_workspace_with_baking(&self.document, self.bake)?
            }
        };
        let mut pages = std::collections::HashSet::new();
        for id in self.document.mesh_order() {
            let mesh = self.document.mesh(id).unwrap();
            // Repeat and clamp variants have separate output files.
            let assets = std::iter::once(mesh.texture_asset_id.as_str()).chain(
                self.document
                    .mesh_sequence(id)
                    .filter(|_| self.bake)
                    .into_iter()
                    .flat_map(|seq| seq.frames.iter().map(|f| f.asset.as_str())),
            );
            for asset in assets {
                if pages.insert((asset, mesh.texture_repeat.unwrap_or(true))) {
                    let image = self.resources.asset_image(
                        self.document
                            .asset(asset)
                            .ok_or_else(|| Status::error("SPINE_MISSING_IMAGE", asset))?,
                    )?;
                    bytes = bytes.saturating_add(image.png_size_bound());
                }
            }
        }
        Ok(bytes)
    }

    /// Check format requirements before choosing a destination.
    pub fn check_export(&self, format: TransferFormat) -> Result<usize, Status> {
        let doc = &self.document;
        if format == TransferFormat::Runtime || (format == TransferFormat::Spine && !self.bake) {
            doc.check_flat_export(None)?;
        }
        match format {
            TransferFormat::Runtime => crate::package::check_runtime_export(doc),
            TransferFormat::Spine => {
                let plan = self.spine()?;
                Ok(plan.skeleton.len().saturating_add(plan.atlas.len()))
            }
            TransferFormat::Psd => Ok(0),
        }
    }
    pub fn publish(
        &self,
        format: TransferFormat,
        destination: &Path,
    ) -> Result<Publication, Status> {
        if format == TransferFormat::Runtime || (format == TransferFormat::Spine && !self.bake) {
            self.document.check_flat_export(None)?;
        }
        let parent = destination
            .parent()
            .ok_or_else(|| Status::error("INVALID_DESTINATION", "Missing output parent"))?;
        let resolved = fs::canonicalize(parent)
            .map_err(|e| Status::error("INVALID_DESTINATION", e.to_string()))?
            .join(
                destination
                    .file_name()
                    .ok_or_else(|| Status::error("INVALID_DESTINATION", "Missing output name"))?,
            );
        if self
            .protected_paths
            .iter()
            .any(|p| p.starts_with(&resolved))
        {
            return Err(Status::error(
                "INVALID_DESTINATION",
                "Output would replace source project or resources",
            ));
        }
        if let Ok(meta) = fs::symlink_metadata(destination) {
            if meta.file_type().is_symlink() {
                return Err(Status::error(
                    "INVALID_DESTINATION",
                    "Output must not be a symbolic link",
                ));
            }
        }
        let mut publication = match format {
            TransferFormat::Spine => {
                let plan = crate::package::ExportPlan::from_spine(
                    &self.document,
                    &self.resources,
                    &self.protected_paths,
                    self.spine()?,
                )?;
                crate::package::publish_managed_export_plan(&plan, destination)
            }
            TransferFormat::Psd => {
                let psd_error =
                    |e: zipzi_psd::export::Error| Status::error("PSD_EXPORT", e.to_string());
                let (bytes, report) = zipzi_psd::export::from_document(&self.document, &|asset| {
                    let image = self
                        .resources
                        .read_texture(asset)
                        .map_err(|s| zipzi_psd::export::Error::InvalidInput(s.message))?;
                    Ok(zipzi_core::image::DecodedImage {
                        width: image.width,
                        height: image.height,
                        rgba: image.rgba.to_vec(),
                    })
                })
                .map_err(psd_error)?;
                let mut publication = crate::publish_export_bytes(&bytes, destination)
                    .map_err(|e| Status::error("PSD_IO", e.to_string()))?;
                publication.notices = report.warnings;
                Ok(publication)
            }
            TransferFormat::Runtime => {
                let plan = crate::package::build_export_plan_with(
                    &self.document,
                    &self.protected_paths,
                    &|asset| self.resources.read_asset(asset),
                )?;
                crate::package::publish_managed_export_plan(&plan, destination)
            }
        }?;
        if format == TransferFormat::Spine && self.document.has_shared_motion_curves() {
            publication.notices.push(
                "Shared curves become independent tracks in this export. The native project retains the shared definitions.".into()
            );
        }
        Ok(publication)
    }
}

pub fn resolve_model3_entry(path: &Path) -> Result<PathBuf, Status> {
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("moc3"))
    {
        return Ok(path.to_path_buf());
    }
    let io_error = |action: &str, file: &Path, error: std::io::Error| {
        Status::error("MODEL3_IO", format!("{action} {}: {error}", file.display()))
    };
    let selected = fs::canonicalize(path).map_err(|e| io_error("Resolve MOC3", path, e))?;
    let parent = path
        .parent()
        .ok_or_else(|| Status::error("MODEL3_ENTRY", "Missing model directory"))?;
    let preferred = path.with_extension("model3.json");
    let mut named_matches = Vec::new();
    let mut unnamed_matches = Vec::new();
    // An unreadable sibling must not prevent a valid match.
    let mut lookup_error = None;
    for entry in fs::read_dir(parent).map_err(|e| io_error("List model directory", parent, e))? {
        let entry = entry.map_err(|e| io_error("Read model directory entry", parent, e))?;
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !name.ends_with(".model3.json") {
            continue;
        }
        let candidate = entry.path();
        let bytes = match fs::read(&candidate) {
            Ok(bytes) => bytes,
            Err(e) => {
                if lookup_error.is_none() || candidate == preferred {
                    lookup_error = Some(io_error("Read model3 JSON", &candidate, e));
                }
                continue;
            }
        };
        let Ok(json) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            continue;
        };
        let Some(reference) = json.pointer("/FileReferences/Moc").and_then(|v| v.as_str()) else {
            continue;
        };
        let referenced = parent.join(reference);
        match fs::canonicalize(&referenced) {
            Ok(resolved) if resolved == selected => {}
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                if lookup_error.is_none() || candidate == preferred {
                    lookup_error = Some(io_error("Resolve referenced MOC3", &referenced, e));
                }
                continue;
            }
            _ => continue,
        }
        if candidate == preferred {
            return Ok(candidate);
        }
        let matches = if name == ".model3.json" {
            &mut unnamed_matches
        } else {
            &mut named_matches
        };
        matches.push(candidate);
    }
    // A viewer can store a separate configuration in the stemless entry.
    let mut matches = if named_matches.is_empty() {
        unnamed_matches
    } else {
        named_matches
    };
    if matches.is_empty() {
        if let Some(error) = lookup_error {
            return Err(error);
        }
    }
    if matches.len() != 1 {
        return Err(Status::error(
            "MODEL3_ENTRY",
            format!(
                "Expected one model3 entry referencing {}, found {}",
                path.display(),
                matches.len()
            ),
        ));
    }
    Ok(matches.remove(0))
}
