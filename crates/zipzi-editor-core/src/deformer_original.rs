use crate::{Document, Editor, ObjectKind, ObjectRef, PropertyScope};
use anyhow::{Result, bail, ensure};
use zipzi_contract::document::OriginalShapeTarget;
use zipzi_core::{DeformerOriginalAction, DeformerOriginalShape, DeformerOriginalSource};

#[derive(Clone, Debug, PartialEq)]
pub struct DeformerOriginalTarget {
    pub object: ObjectRef,
    session: zipzi_sdk::SessionKey,
    version: zipzi_sdk::Version,
    preview_revision: u64,
    pub(crate) scope: PropertyScope,
    selection: Vec<ObjectRef>,
}
#[derive(Clone, Debug)]
pub struct DeformerOriginalInfo {
    pub source: Option<DeformerOriginalSource>,
    pub capture_error: Option<String>,
    /// Current and recorded [columns, rows].
    pub conversion_grid: Option<([u32; 2], [u32; 2])>,
    pub controller_grid: Option<([u32; 2], [u32; 2])>,
    pub interpolation_change: bool,
}
impl DeformerOriginalInfo {
    pub fn requires_conversion(&self) -> bool {
        self.conversion_grid.is_some()
            || self.controller_grid.is_some()
            || self.interpolation_change
    }
}
impl Document {
    pub fn deformer_original_target(&self, object: &ObjectRef) -> Option<DeformerOriginalTarget> {
        if self.has_pending_edit() {
            return None;
        }
        let model = self.model();
        match object.kind {
            ObjectKind::Deformer => {
                model.transform(&object.id)?;
            }
            ObjectKind::Bone => {
                model.bone(&object.id)?;
            }
            _ => return None,
        }
        Some(DeformerOriginalTarget {
            object: object.clone(),
            session: self.session.id,
            version: self.session.version(),
            preview_revision: self.preview_revision(),
            scope: self.property_scope(object),
            selection: self.context().selections.clone(),
        })
    }
    pub fn deformer_original_info(&self, object: &ObjectRef) -> Option<DeformerOriginalInfo> {
        let model = self.model();
        let t = model.transform(&object.id);
        let record = match object.kind {
            ObjectKind::Bone => model.bone(&object.id)?.original_shape.as_deref(),
            ObjectKind::Deformer => t?.original_shape.as_ref(),
            _ => return None,
        };
        let snapshot = record.and_then(|r| r.snapshot.as_ref());
        let mut info = DeformerOriginalInfo {
            source: snapshot.map(|s| s.source),
            capture_error: record.and_then(|r| r.capture_error.clone()),
            conversion_grid: None,
            controller_grid: None,
            interpolation_change: false,
        };
        if let Some(DeformerOriginalShape::Warp { warp: saved, .. }) = snapshot.map(|s| &s.shape) {
            let t = t?;
            let current = &t.warp;
            if (current.columns, current.rows) != (saved.columns, saved.rows) {
                info.conversion_grid =
                    Some(([current.columns, current.rows], [saved.columns, saved.rows]));
            }
            info.interpolation_change = current.quad != saved.quad;
            if let Some(controller) = &saved.bezier {
                if let Some(grid) = t
                    .warp_authoring
                    .as_ref()
                    .and_then(|s| s.bezier_grid)
                    .filter(|g| (g.columns, g.rows) != (controller.columns, controller.rows))
                {
                    info.controller_grid = Some((
                        [grid.columns, grid.rows],
                        [controller.columns, controller.rows],
                    ));
                }
            }
        }
        Some(info)
    }
    pub(crate) fn apply_deformer_original(
        &mut self,
        target: &DeformerOriginalTarget,
        action: DeformerOriginalAction,
    ) -> Result<()> {
        self.finish_edit()?;
        ensure!(
            self.deformer_original_target(&target.object).as_ref() == Some(target),
            "Original shape target changed"
        );
        self.ensure_editable(std::slice::from_ref(&target.object))?;
        if matches!(action, DeformerOriginalAction::Restore { .. }) {
            ensure!(
                target.scope.can_restore_original(target.object.kind),
                "Select a stored deformer shape before updating or restoring its original"
            );
        }
        let shape = if matches!(action, DeformerOriginalAction::AutoUpdate { .. }) {
            OriginalShapeTarget::Base
        } else {
            target.scope.original_shape_target()?
        };
        let context = self
            .snapshot()?
            .viewport_frame
            .parameters
            .iter()
            .map(|p| (p.id.clone(), p.value))
            .collect();
        let plan = self.plan_scene_content(
            zipzi_contract::document::SceneContentEdit::DeformerOriginal {
                transform_id: target.object.id.clone(),
                target: shape,
                action,
                context,
            },
        )?;
        self.execute_scene_content(&plan)?;
        Ok(())
    }
}
impl Editor {
    pub fn deformer_original_target(&self, object: &ObjectRef) -> Option<DeformerOriginalTarget> {
        self.document()?.deformer_original_target(object)
    }
}

impl PropertyScope {
    /// A stored pose needs every geometry source. Appearance is independent.
    pub fn can_edit_original(&self) -> bool {
        self.original_shape_target().is_ok()
    }
    // A bone restore writes the whole pose, including any unsampled channels.
    pub fn can_restore_original(&self, kind: ObjectKind) -> bool {
        self.can_edit_original()
            && (kind != ObjectKind::Bone
                || zipzi_core::skeleton::BoneChannel::ALL
                    .into_iter()
                    .filter(|c| c.appearance().is_none())
                    .all(|c| self.member_editable(c.port())))
    }

    fn original_shape_target(&self) -> Result<OriginalShapeTarget> {
        Ok(match self {
            Self::Object => OriginalShapeTarget::Base,
            Self::Shape { groups } => {
                let mut samples = std::collections::BTreeMap::new();
                for group in groups {
                    let geometry: Vec<_> = group
                        .fields
                        .iter()
                        .filter(|f| !zipzi_core::function::APPEARANCE_PORTS.contains(&f.as_str()))
                        .map(String::as_str)
                        .collect();
                    if geometry.is_empty() {
                        continue;
                    }
                    ensure!(
                        geometry.iter().all(|f| self.member_editable(f)),
                        "Select a stored deformer shape before updating or restoring its original"
                    );
                    let address = group.samples.as_ref().ok_or_else(|| {
                        anyhow::anyhow!(
                            "Select a stored sample for {} ({})",
                            geometry.join(", "),
                            group.binding
                        )
                    })?;
                    samples.insert(group.binding.clone(), address.clone());
                }
                ensure!(
                    !samples.is_empty(),
                    "Select a stored deformer shape before updating or restoring its original"
                );
                OriginalShapeTarget::Ordinary { samples }
            }
            _ => bail!("Select a stored deformer shape before updating or restoring its original"),
        })
    }
}
