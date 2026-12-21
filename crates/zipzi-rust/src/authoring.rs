//! Project import and full live preview for tools, excluded from game builds.
use crate::{CompiledModel, GameModel, Status, Texture};
use std::collections::BTreeMap;
pub use zipzi_animation::{AnimationError, MotionPreview, MotionSnapshot};
pub use zipzi_core::{state::DocumentState, DrawableFrame};
pub use zipzi_project::ResourceView;

use std::{path::Path, sync::Arc};
use zipzi_project::{
    archive::ArchiveError, ProjectImporter, ProjectIo, ResourceDiagnostic, ResourceStore,
};

/// Holds resource leases for live players. Compiled clips own their data.
#[derive(Clone)]
pub struct Model(Arc<Source>);

struct Source {
    spine: Option<String>,
    document: DocumentState,
    resources: ResourceView,
    diagnostics: Vec<ResourceDiagnostic>,
}

impl Model {
    /// Retain the exact resource view paired with a frozen SDK document for export.
    #[cfg(feature = "sdk")]
    pub fn from_snapshot(snapshot: &zipzi_sdk::Snapshot) -> Self {
        Self::new(snapshot.document().clone(), snapshot.resources().clone())
    }

    pub fn new(document: DocumentState, resources: ResourceView) -> Self {
        Self(Arc::new(Source {
            spine: None,
            document,
            resources,
            diagnostics: Vec::new(),
        }))
    }

    /// Open a native project using the caller's directory for resource leases.
    pub fn open(path: &Path, workspace: &Path) -> Result<Self, ArchiveError> {
        let loaded = ProjectIo::new(workspace, ResourceStore::default()).load(path, || true)?;
        Ok(Self(Arc::new(Source {
            spine: None,
            document: loaded.document,
            resources: loaded.resources,
            diagnostics: loaded.diagnostics,
        })))
    }

    /// Import JSON or binary with the matching atlas. Import is outside playback.
    pub fn import_spine(path: &Path) -> Result<Self, Status> {
        let imported = ProjectImporter {
            resources: ResourceStore::default(),
        }
        .import_spine(path)?;
        Ok(Self(Arc::new(Source {
            spine: Some(
                path.file_stem()
                    .and_then(|p| p.to_str())
                    .ok_or_else(|| Status::error("INVALID_NAME", "Expected UTF-8 model name"))?
                    .to_owned(),
            ),
            document: imported.document,
            resources: imported.resources,
            diagnostics: vec![],
        })))
    }

    pub fn document(&self) -> &DocumentState {
        &self.0.document
    }
    pub fn resources(&self) -> &ResourceView {
        &self.0.resources
    }
    pub fn diagnostics(&self) -> &[ResourceDiagnostic] {
        &self.0.diagnostics
    }

    /// Full live animation, including native Functions, mixing, physics and expressions.
    pub fn player(&self) -> Player {
        Player {
            model: self.clone(),
            playback: MotionPreview::new(self.document()),
            frame: DrawableFrame::default(),
        }
    }

    fn input(
        &self,
        options: &BuildOptions,
    ) -> Result<(zipzi_animation::playback::ModelInput, Vec<String>), Status> {
        let doc = self.document();
        let mut input = zipzi_animation::playback::model_input(doc)?;
        // Consider all slots and sequence frames, including inactive skins
        // and masks. An unrelated asset may still be an empty editor slot.
        let mut referenced = std::collections::HashSet::new();
        for entry in &input.meshes {
            referenced.insert(entry.mesh.texture_asset_id.as_str());
            if let Some(sequence) = &entry.mesh.sequence {
                referenced.extend(sequence.frames.iter().map(|f| f.asset.as_str()));
            }
        }
        input.textures.retain(|id| referenced.contains(id.as_str()));
        let textures = if let Some(name) = &self.0.spine {
            zipzi_animation::playback::identify_spine(
                &mut input,
                doc,
                options.namespace.as_deref().unwrap_or(name),
                &options.mapping,
            )?
        } else {
            if let Some(name) = &options.namespace {
                input.namespace = name.clone();
            }
            input.textures.clone()
        };
        Ok((input, textures))
    }

    pub fn compile(&self, options: &BuildOptions) -> Result<CompiledModel, Status> {
        zipzi_animation::playback::prepare_model(self.document(), self.input(options)?.0, None)
    }

    pub fn bake(&self, options: &BuildOptions) -> Result<Package, Status> {
        let (input, sources) = self.input(options)?;
        zipzi_animation::playback::prepare_model(self.document(), input.clone(), None)?;
        let mut payloads = vec![];
        let mut resources = vec![];
        let mut by_hash = BTreeMap::new();
        for (id, source) in input.textures.iter().zip(&sources) {
            let asset = self
                .document()
                .asset(source)
                .ok_or_else(|| Status::error("MISSING_TEXTURE", source))?;
            let image = self.resources().read_asset(asset).map_err(|mut error| {
                let owners = input
                    .meshes
                    .iter()
                    .filter_map(|entry| {
                        let mesh = &entry.mesh;
                        (mesh.texture_asset_id.as_str() == id
                            || mesh.sequence.as_ref().is_some_and(|seq| {
                                seq.frames.iter().any(|frame| frame.asset == *id)
                            }))
                        .then_some(mesh.id.as_str())
                    })
                    .collect::<Vec<_>>();
                error.message = format!(
                    "mesh [{}] -> texture {id} -> source {source}: {}",
                    owners.join(", "),
                    error.message
                );
                error
            })?;
            let payload = *by_hash.entry(image.sha256.clone()).or_insert_with(|| {
                payloads.push(image.bytes);
                (payloads.len() - 1) as u32
            });
            resources.push(Texture {
                id: id.clone(),
                width: image.width,
                height: image.height,
                payload,
                sha256: image.sha256,
            });
        }
        let bytes = crate::wire::encode(input, resources)?;
        let decoded = GameModel::from_bytes(&bytes)?;
        let included: std::collections::HashSet<_> = sources.iter().collect();
        let report = ExportReport {
            motions: decoded.model.motions().len(),
            skins: decoded.model.skins().len(),
            meshes: decoded.model.mesh_ids().len(),
            registrations: decoded.model.registrations().len(),
            unused_assets: self
                .document()
                .asset_order()
                .iter()
                .filter(|id| !included.contains(id))
                .cloned()
                .collect(),
        };
        Ok(Package {
            report,
            bytes,
            payloads,
            source_textures: sources,
        })
    }
}

#[derive(Default)]
pub struct BuildOptions {
    pub namespace: Option<String>,
    pub mapping: BTreeMap<String, String>,
}
/// Counts verified on readback. Source-only metadata is never shipped.
#[derive(Debug, PartialEq, Eq)]
pub struct ExportReport {
    pub motions: usize,
    pub skins: usize,
    pub meshes: usize,
    pub registrations: usize,
    /// Source IDs with no texture reference in any mesh or sequence.
    pub unused_assets: Vec<String>,
}
pub struct Package {
    pub report: ExportReport,
    /// Mapping back to this import, never written to the package.
    pub source_textures: Vec<String>,
    pub bytes: Vec<u8>,
    pub payloads: Vec<Vec<u8>>,
}
impl Package {
    pub fn publish(&self, output: &Path) -> Result<(), Box<dyn std::error::Error>> {
        if output.try_exists()? {
            return Err("Output already exists".into());
        }
        let parent = output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let temp = tempfile::tempdir_in(parent)?;
        let dir = temp.path().join("model");
        std::fs::create_dir(&dir)?;
        for (i, png) in self.payloads.iter().enumerate() {
            std::fs::write(dir.join(format!("{i}.png")), png)?;
        }
        std::fs::write(dir.join("model.zzr"), &self.bytes)?;
        GameModel::load(&dir)?;
        std::fs::rename(dir, output)?;
        Ok(())
    }
}

/// One independent playback clock and its geometry workspace.
pub struct Player {
    model: Model,
    playback: MotionPreview,
    frame: DrawableFrame,
}
impl Player {
    pub fn model(&self) -> &Model {
        &self.model
    }
    /// Schedule motion IDs, expressions and live parameter inputs on the shared clock.
    pub fn playback_mut(&mut self) -> &mut MotionPreview {
        &mut self.playback
    }
    pub fn snapshot(&self) -> &MotionSnapshot {
        self.playback.snapshot()
    }

    /// Advance in seconds. The returned drawables already include model opacity.
    pub fn advance(&mut self, dt: f32) -> Result<&DrawableFrame, AnimationError> {
        self.playback.advance(dt)?;
        self.evaluate()
    }
    pub fn seek(&mut self, seconds: f32) -> Result<&DrawableFrame, AnimationError> {
        self.playback.seek(seconds)?;
        self.evaluate()
    }
    fn evaluate(&mut self) -> Result<&DrawableFrame, AnimationError> {
        self.playback.evaluate_drawables_into(&mut self.frame)?;
        zipzi_animation::apply_model_opacity(
            &mut self.frame,
            self.playback.snapshot().model_opacity,
        )?;
        Ok(&self.frame)
    }
}
