use super::*;
use crate::{CanvasScene, ComponentRef};
use zipzi_contract::kernel_commands::MeshBindingEdit;

pub(crate) enum WeightBindingEdit {
    Bind(Vec<String>),
    Islands(Vec<zipzi_core::VertexId>, Vec<String>),
    Prune(Option<usize>, f32),
    Update,
    UnbindWarp,
    Auto,
}

impl Document {
    pub(crate) fn edit_weight_bindings(
        &mut self,
        scene: &CanvasScene,
        object: &crate::ObjectRef,
        edit: WeightBindingEdit,
        components: &[ComponentRef],
    ) -> Result<()> {
        self.ensure_authoring_idle()?;
        self.ensure_editable(std::slice::from_ref(object))?;
        let before = self.model();
        let (label, operation) = match edit {
            WeightBindingEdit::UnbindWarp => {
                ensure!(
                    before
                        .transform(&object.id)
                        .is_some_and(|t| t.warp_skinning.is_some()),
                    "Select a bound Warp"
                );
                let mut draft = self
                    .session
                    .begin_draft("Unbind Warp", Some(self.session.version()))?;
                draft.batch(|c| c.set_geometry_weights(&object.id, None, None))?;
                let receipt = draft.commit_to(&mut self.session)?;
                self.consume_authoring_receipt(&receipt, Some(&before));
                return Ok(());
            }
            WeightBindingEdit::Bind(bones) => ("Bind mesh bones", MeshBindingEdit::Bind { bones }),
            WeightBindingEdit::Update => ("Update mesh bindings", MeshBindingEdit::Update),
            WeightBindingEdit::Islands(seeds, bones) => (
                "Bind selected mesh islands",
                MeshBindingEdit::AutoIslands { seeds, bones },
            ),
            WeightBindingEdit::Auto | WeightBindingEdit::Prune(..) => {
                let vertices: Vec<_> = components
                    .iter()
                    .filter(|c| &c.object == object)
                    .filter_map(ComponentRef::weight_vertex)
                    .collect();
                let vertices = (!vertices.is_empty()).then_some(vertices);
                if let WeightBindingEdit::Prune(max_influences, threshold) = edit {
                    (
                        "Clean mesh weights",
                        MeshBindingEdit::Prune {
                            vertices,
                            max_influences,
                            threshold,
                            restrict_to_bones: None,
                        },
                    )
                } else {
                    (
                        "Compute automatic weights",
                        MeshBindingEdit::Auto { vertices },
                    )
                }
            }
        };
        let mut draft = self
            .session
            .begin_draft(label, Some(self.session.version()))?;
        draft.batch(|c| {
            c.edit_mesh_binding(
                &object.id,
                operation,
                scene.parameter_values(),
                Default::default(),
                &Default::default(),
            )
        })?;
        let candidate = draft.candidate_document();
        if candidate.transform(&object.id) == before.transform(&object.id)
            && candidate.mesh(&object.id) == before.mesh(&object.id)
        {
            return Ok(());
        }
        let receipt = draft.commit_to(&mut self.session)?;
        self.consume_authoring_receipt(&receipt, Some(&before));
        Ok(())
    }
}
