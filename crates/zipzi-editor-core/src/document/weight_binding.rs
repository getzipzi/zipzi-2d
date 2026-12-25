use super::*;
use crate::{CanvasScene, ComponentRef};
use zipzi_contract::kernel_commands::MeshBindingEdit;

pub(crate) enum WeightBindingEdit {
    Bind(Vec<String>),
    Islands(Vec<zipzi_core::VertexId>, Vec<String>),
    Prune(Option<usize>, f32),
    Update,
    UnbindSkinning,
    Auto,
}

impl Document {
    /// Evaluate a disposable draft. The posed bone and the binding never enter
    /// the document edit lifecycle, history, save path or export frame.
    pub(crate) fn binding_trial(
        &mut self,
        base: &CanvasScene,
        id: &str,
        bones: Vec<String>,
        angle: i8,
    ) -> Result<(zipzi_core::state::DocumentState, Arc<CanvasScene>)> {
        self.ensure_authoring_idle()?;
        let mut bone = self
            .model()
            .bone(bones.last().ok_or_else(|| anyhow!("Select a bone"))?)
            .cloned()
            .ok_or_else(|| anyhow!("Missing bone"))?;
        let mut draft = self
            .session
            .begin_draft("Preview skin binding", Some(self.session.version()))?;
        draft.batch(|c| {
            c.edit_mesh_binding(
                id,
                MeshBindingEdit::Bind { bones },
                base.parameter_values(),
                Default::default(),
                &Default::default(),
            )?;
            if angle != 0 {
                bone.setup.rotation += f32::from(angle);
                c.set_bone_definition(bone)?;
            }
            Ok(())
        })?;
        let view = self.view_of(draft.read_snapshot()?);
        let model = view.model();
        let mut preview = PreviewState::with_rig_pose();
        preview.set_shape_slice(self.session.preview.shape_slice().clone());
        preview.set_character_exclusions(self.session.preview.character_exclusions().clone());
        preview
            .replace(model, 0, self.session.preview_values().clone())
            .map_err(|s| anyhow!("{}: {}", s.code, s.message))?;
        let frame = preview
            .frame(model, 0)
            .map_err(|s| anyhow!("{}: {}", s.code, s.message))?;
        let snapshot = SceneSnapshot {
            viewport_frame: view.object_state_index().viewport_frame(&frame),
            runtime_frame: frame,
            modeling_rig_pose: preview.rig_pose(),
            ..base.source.clone()
        };
        let scene = CanvasScene::build(self, &view, snapshot, None);
        Ok((model.clone(), Arc::new(scene)))
    }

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
            WeightBindingEdit::UnbindSkinning => {
                ensure!(
                    before.geometry_skinning(&object.id).is_some(),
                    "Select a skinned mesh or Warp"
                );
                let mut draft = self
                    .session
                    .begin_draft("Unbind skinning", Some(self.session.version()))?;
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
