use super::*;
use crate::{CanvasScene, ComponentRef};
use zipzi_contract::kernel_commands::MeshBindingEdit;

pub(crate) enum WeightBindingEdit {
    Bind(Vec<String>),
    Update,
    Auto,
}

impl Document {
    pub(crate) fn edit_weight_bindings(
        &mut self,
        scene: &CanvasScene,
        edit: WeightBindingEdit,
        components: &[ComponentRef],
    ) -> Result<()> {
        self.ensure_authoring_idle()?;
        let [object] = self.context().selections.as_slice() else {
            anyhow::bail!("Select one mesh")
        };
        self.ensure_editable(std::slice::from_ref(object))?;
        let before = self.model();
        let mesh = before
            .mesh(&object.id)
            .ok_or_else(|| anyhow!("Select a mesh"))?;
        let (label, operation) = match edit {
            WeightBindingEdit::Bind(bones) => ("Bind mesh bones", MeshBindingEdit::Bind { bones }),
            WeightBindingEdit::Update => ("Update mesh bindings", MeshBindingEdit::Update),
            WeightBindingEdit::Auto => {
                let vertices: Vec<_> = components
                    .iter()
                    .filter(|c| &c.object == object)
                    .map(|c| c.id)
                    .collect();
                (
                    "Compute automatic weights",
                    MeshBindingEdit::Auto {
                        vertices: (!vertices.is_empty()).then_some(vertices),
                    },
                )
            }
        };
        let mut draft = self
            .session
            .begin_draft(label, Some(self.session.version()))?;
        draft.batch(|c| {
            c.edit_mesh_binding(
                &mesh.id,
                operation,
                scene.parameter_values(),
                Default::default(),
                &Default::default(),
            )
        })?;
        if draft.candidate_document().mesh(&mesh.id) == Some(mesh) {
            return Ok(());
        }
        let receipt = draft.commit_to(&mut self.session)?;
        self.consume_authoring_receipt(&receipt, Some(&before));
        Ok(())
    }
}
