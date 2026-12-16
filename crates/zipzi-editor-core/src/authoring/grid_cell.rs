//! Insert the entire missing slice before changing a field. Every resampling
//! reads an unmodified surface; only the requested intersection is overwritten.
use super::*;
use crate::GridCellEdit;
use anyhow::{Result, ensure};
use zipzi_core::document::{BindingGridEdit, GridOperation};

impl Document {
    pub fn write_grid_cell(
        &mut self,
        plan: &GridCellEdit,
        opacity: Option<f32>,
    ) -> Result<OperationResult> {
        self.ensure_authoring_idle()?;
        ensure!(
            !self.has_pending_edit()
                && self.parameter_timeline_id() == Some(plan.view)
                && self.session.version() == plan.version
                && self.preview_revision() == plan.preview_revision
                && self.context().selection.as_ref() == Some(&plan.row.mesh),
            "The Timeline path, selection or pose has changed"
        );
        ensure!(
            opacity.is_none_or(|v| (0.0..=1.0).contains(&v)),
            "Opacity must be between zero and one"
        );
        self.ensure_editable(&[
            plan.row.mesh.clone(),
            ObjectRef::new(ObjectKind::MeshBinding, &plan.row.binding),
        ])?;
        let source = self.session.capture_authoring();
        ensure!(source.version() == plan.version, "The document changed");
        let mut draft = source.begin_draft("Set mesh function key")?;
        let id = &plan.row.binding;
        draft.apply(|commands| {
            for c in plan.coordinates.iter().filter(|c| c.insert) {
                commands.edit_binding_grid(
                    BindingGridEdit::Edit {
                        owner: id.clone(),
                        operation: GridOperation::InsertSample {
                            axis_id: c.axis.clone(),
                            id: c.sample.clone(),
                            value: c.value,
                        },
                    },
                    Default::default(),
                    &Default::default(),
                )?;
            }
            let candidate = commands.read_document()?;
            let binding = candidate
                .binding(id)
                .ok_or_else(|| anyhow::anyhow!("Binding disappeared"))?;
            ensure!(binding.keyforms.len() == plan.new_size, "Grid size changed");
            let mut form = binding
                .keyforms
                .iter()
                .find(|f| {
                    f.samples
                        .iter()
                        .eq(plan.coordinates.iter().map(|c| &c.sample))
                })
                .ok_or_else(|| anyhow::anyhow!("Grid coordinate disappeared"))?
                .clone();
            if let Some(value) = opacity
                && form.appearance.opacity != value
            {
                form.appearance.opacity = value;
                commands.set_mesh_keyform(id, form)?;
            }
            Ok(())
        })?;
        let receipt = draft.commit_to(&mut self.session)?;
        if receipt.kind != zipzi_sdk::PublicationKind::Unchanged {
            self.pristine_blank = None;
            self.consume_authoring_receipt(&receipt, None);
            self.context.reconcile(&self.object_index());
        }
        Ok(self.authoring_result(receipt))
    }
}

impl crate::Editor {
    pub fn write_grid_cell(
        &mut self,
        document: crate::DocumentId,
        plan: &GridCellEdit,
        opacity: Option<f32>,
    ) -> Result<OperationResult> {
        ensure!(
            self.editing_context() == Some(crate::EditingContext::Modeling)
                && (!self.function_editor_enabled()
                    || self.edit_target() == crate::EditTarget::Character),
            "Modeling context changed"
        );
        self.ensure_authoring_session(document, "Function")?;
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|doc| doc.write_grid_cell(plan, opacity))
    }
}
