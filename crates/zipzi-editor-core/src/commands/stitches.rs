use super::CommandId;
use crate::{Editor, EditorCommand, ViewportBinding};
use anyhow::Result;

impl Editor {
    pub(super) fn glue_stitch_selection_valid(&self) -> bool {
        self.document().is_some_and(|document| {
            let selection = &document.context().selections;
            selection.len() == 2
                && selection[0] != selection[1]
                && selection
                    .iter()
                    .all(|object| object.kind == crate::ObjectKind::Mesh)
        })
    }

    pub(super) fn can_edit_stitches(&self, id: CommandId) -> bool {
        if id == CommandId::GlueStitch {
            self.glue_stitch_selection_valid()
        } else {
            self.document().is_some_and(|document| {
                let selection = &document.context().selections;
                selection.len() == 1 && selection[0].kind == crate::ObjectKind::Glue
            })
        }
    }

    pub(super) fn open_stitch_editor(
        &mut self,
        id: CommandId,
        binding: ViewportBinding,
    ) -> Result<()> {
        let target = if id == CommandId::GlueEditStitches {
            let document = self.document().unwrap();
            let object = document.context().selection.as_ref().unwrap();
            let glue = document
                .model()
                .glue(&object.id)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("Select a Glue"))?;
            let parts = vec![
                crate::ObjectRef::new(crate::ObjectKind::Mesh, glue.mesh_a_id.as_str()),
                crate::ObjectRef::new(crate::ObjectKind::Mesh, glue.mesh_b_id.as_str()),
            ];
            self.execute(EditorCommand::SelectObjects(parts))?;
            Some(glue.id)
        } else {
            None
        };
        self.enter_manual_mesh_in_viewport(binding.document, Some(binding.viewport))?;
        if let Some(target) = target {
            self.set_manual_glue_target(binding, Some(target))?;
        }
        Ok(())
    }
}
