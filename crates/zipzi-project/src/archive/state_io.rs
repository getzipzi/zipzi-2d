//! Value-only native project I/O. No live document, transaction or history owner.
use super::*;
use crate::{ResourceStore, ResourceView};
use zipzi_core::state::{AssetContent, DocumentState};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectMetadata {
    pub path: PathBuf,
    pub fingerprint: ProjectFingerprint,
}

#[derive(Debug, Clone)]
pub struct LoadedProject {
    pub document_version: u64,
    pub document: DocumentState,
    pub resources: ResourceView,
    pub metadata: ProjectMetadata,
    pub diagnostics: Vec<crate::ResourceDiagnostic>,
    pub stats: ProjectLoadStats,
}

#[derive(Debug, Clone)]
pub struct ProjectLoadStats {
    pub counts: IoCounts,
    pub unique_assets: usize,
    pub asset_bytes: u64,
    pub peak_working_bytes: u64,
}
impl crate::codec::DecodedState {
    // Admission tests measure this same path, including the v56 graph check.
    pub(super) fn freeze(self) -> Result<(DocumentState, Vec<crate::ResourceDiagnostic>)> {
        let document = match self.functions {
            Some(data) if self.version == crate::codec::SCALAR_DOCUMENT_VERSION => {
                DocumentState::from_scalar_functions(self.model, data)?
            }
            Some(data) if self.version >= crate::codec::CALLABLE_DOCUMENT_VERSION => {
                DocumentState::from_callable_functions(self.model, data)?
            }
            Some(data) => DocumentState::from_function_data(self.model, data)?,
            None => DocumentState::from_owned(self.model)?,
        };
        let document = if let Some(stages) = self.stages {
            document.restore_native_stages(&stages)?
        } else {
            document
        };
        let mut diagnostics = Vec::new();
        if let Some(migration) = self.migration {
            if document.contains_id(&migration.retired_rig_id) {
                return Err(Status::error("DUPLICATE_ID", migration.retired_rig_id).into());
            }
            diagnostics = migration.diagnostics;
        }
        Ok((document, diagnostics))
    }
}

/// Reusable I/O policy. All model and resource inputs/results are owned values.
#[derive(Clone)]
pub struct ProjectIo {
    upgrade_copy: bool,
    pub(super) archive: ProjectArchiveStore,
    resources: ResourceStore,
}
impl ProjectIo {
    pub fn new(workspace_parent: impl Into<PathBuf>, resources: ResourceStore) -> Self {
        Self {
            upgrade_copy: false,
            archive: ProjectArchiveStore::new(workspace_parent),
            resources,
        }
    }
    /// Opt in for a single Save As to an unused path. No replacement permit
    /// is valid for an upgrade copy.
    pub fn for_upgrade_copy(mut self) -> Self {
        self.upgrade_copy = true;
        self
    }
    pub fn save_document_version(&self, state: &DocumentState) -> u64 {
        if self.upgrade_copy {
            crate::codec::SCALAR_DOCUMENT_VERSION
        } else {
            crate::codec::save_document_version(state)
        }
    }

    pub fn is_upgrade_copy(&self) -> bool {
        self.upgrade_copy
    }

    pub fn with_filesystem(mut self, filesystem: Arc<dyn ArchiveFileSystem>) -> Self {
        self.archive = self.archive.with_filesystem(filesystem);
        self
    }
    pub fn with_limits(mut self, limits: ArchiveIoLimits) -> Self {
        self.archive = self.archive.with_limits(limits);
        self
    }
    pub fn with_disk_budget(mut self, budget: ProjectDiskBudget) -> Self {
        self.archive = self.archive.with_disk_budget(budget);
        self
    }
    pub fn normalize_path(&self, path: &Path) -> std::result::Result<PathBuf, Status> {
        crate::filesystem::reject_symlink(path)?;
        crate::filesystem::local_path(path)
    }
    pub fn fingerprint(
        &self,
        path: &Path,
        keep_going: impl FnMut() -> bool,
    ) -> Result<ProjectFingerprint> {
        self.archive.fingerprint(path, keep_going)
    }
    pub fn load(&self, path: &Path, mut keep_going: impl FnMut() -> bool) -> Result<LoadedProject> {
        check(&mut keep_going)?;
        let path = self.normalize_path(path)?;
        self.archive.prepare_workspace()?;
        let loaded = reader::open_content(
            &path,
            &self.archive.workspace_parent,
            self.archive.limits,
            self.archive.disk_budget.clone(),
            self.archive.open_memory.as_deref(),
            &self.resources,
            &mut keep_going,
        )?;
        let mut decoded = loaded.document;
        for (record, descriptor) in decoded.model.assets.iter_mut().zip(&decoded.images) {
            check(&mut keep_going)?;
            let Some(content) = &descriptor.content else {
                continue;
            };
            // A malformed/missing image remains explicitly unresolved. Other
            // valid resources still load, matching the native recovery contract.
            if loaded
                .diagnostics
                .iter()
                .any(|d| d.asset_id == descriptor.id)
            {
                continue;
            }
            let image = loaded
                .images
                .get(&content.source)
                .ok_or_else(|| Status::error("MISSING_RESOURCE", &descriptor.id))?;
            if (image.width(), image.height()) != (content.width, content.height) {
                return Err(Status::error("RESOURCE_DIMENSIONS", &descriptor.id).into());
            }
            record.content = AssetContent::Image {
                resource: image.key(),
                width: image.width(),
                height: image.height(),
            };
        }
        let resources = ResourceView::default().with_images(loaded.images.into_values());
        let mut diagnostics = loaded.diagnostics;
        let document_version = decoded.version;
        let (document, migration_diagnostics) = decoded.freeze()?;
        diagnostics.extend(migration_diagnostics);
        let resources = resources.for_state(&document)?;
        check(&mut keep_going)?;
        Ok(LoadedProject {
            document_version,
            document,
            resources,
            metadata: ProjectMetadata {
                path,
                fingerprint: loaded.fingerprint,
            },
            stats: ProjectLoadStats {
                counts: loaded.counts,
                unique_assets: loaded.unique_assets,
                asset_bytes: loaded.asset_bytes,
                peak_working_bytes: loaded.peak_working_bytes,
            },
            diagnostics,
        })
    }
    /// File projection leaves all content identities and historical resource keys unchanged.
    pub fn save(
        &self,
        state: &DocumentState,
        resources: &ResourceView,
        target: &Path,
        expected: Option<&ProjectFingerprint>,
        mut keep_going: impl FnMut() -> bool,
    ) -> Result<ArchiveSaveReceipt> {
        check(&mut keep_going)?;
        self.archive.prepare_workspace()?;
        let target = self.normalize_path(target)?;
        if self.upgrade_copy && (expected.is_some() || target.try_exists()?) {
            return Err(Status::error(
                "INVALID_DESTINATION",
                "Choose a new file for an upgrade copy",
            )
            .into());
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        check_archive_target(&target, expected, &mut keep_going)?;
        let mut upgraded;
        let state = if self.upgrade_copy {
            upgraded = state.clone();
            upgraded.enable_scalar_functions();
            &upgraded
        } else {
            state
        };
        let prepared =
            writer::prepare_state(state, resources, self.archive.limits, &mut keep_going)?;
        self.archive
            .publish_prepared(prepared, &target, expected, keep_going)
    }
}

impl ProjectIo {
    pub fn set_save_preview(&mut self, preview: Option<ProjectPreview>) -> Option<ProjectPreview> {
        self.archive.set_save_preview(preview)
    }
    pub fn set_save_progress(
        &mut self,
        progress: Option<ProjectSaveProgress>,
    ) -> Option<ProjectSaveProgress> {
        self.archive.set_save_progress(progress)
    }
    pub fn set_open_memory(
        &mut self,
        memory: Option<Arc<crate::TransferReservation>>,
    ) -> Option<Arc<crate::TransferReservation>> {
        self.archive.set_open_memory(memory)
    }
}
