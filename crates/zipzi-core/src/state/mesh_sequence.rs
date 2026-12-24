//! Mesh sequence data retained for imported projects and rendering.
use super::*;
use crate::function::{
    Application, Call, Export, FunctionDef, FunctionGraph, StepTarget, StepValue, Timeline,
    CHARACTER_INSTANCE,
};
use crate::skeleton::AttachmentSequence;

document_reads! {
    pub fn mesh_sequence(&self, mesh: &str) -> Option<&AttachmentSequence> {
        self.mesh(mesh)?.sequence.as_ref()
    }

    /// A linked drawable can show its own setup frame even if its source is static.
    pub fn sequence_binding(&self, mesh: &str) -> Option<(&str, &AttachmentSequence)> {
        let geometry = self.mesh(mesh)?;
        let table = geometry.sequence.as_ref()?;
        let source = self.slot_member(mesh)
            .and_then(|(_, member)| member.timeline_source())
            .unwrap_or(&geometry.id);
        Some((source, table))
    }

    /// Imported playback tracks use the frame domain of the source.
    pub fn sequence_source(&self, mesh: &str) -> Result<(&str, &AttachmentSequence), Status> {
        let missing = || Status::error("MISSING_MESH_SEQUENCE", mesh);
        let (source, _) = self.sequence_binding(mesh).ok_or_else(missing)?;
        Ok((source, self.mesh_sequence(source).ok_or_else(missing)?))
    }
}

// Whole-graph writes can bypass the individual key commands. Protect both
// stored keys and their Character binding, including a step's parameter input.
// Calling an imported motion for playback does not change its source tracks.
pub(super) fn check_sequence_graph(
    before: &FunctionGraph,
    after: &FunctionGraph,
) -> Result<(), Status> {
    fn keys(graph: &FunctionGraph) -> impl Iterator<Item = (&String, &FunctionDef)> {
        graph.functions.iter().filter(|(_, def)| match def {
            FunctionDef::Timeline(Timeline::Sequence(_)) => true,
            FunctionDef::Steps(t) => t
                .keys
                .iter()
                .any(|k| matches!(k.value, StepValue::Sequence { .. })),
            _ => false,
        })
    }
    fn bindings(
        graph: &FunctionGraph,
    ) -> impl Iterator<Item = (&Application, Option<&Export>, Option<&Call>)> {
        let actor = graph.instances.get(CHARACTER_INSTANCE);
        let root = actor.and_then(|a| match graph.functions.get(&a.function_id)? {
            FunctionDef::Composite(c) => Some(c),
            _ => None,
        });
        actor
            .into_iter()
            .flat_map(|a| &a.applications)
            .filter(|a| matches!(a.target.selection(), Some(StepTarget::Sequence { .. })))
            .map(move |app| {
                let export = root.and_then(|c| c.outputs.iter().find(|e| e.id == app.output_id));
                let call = export.and_then(|e| root?.calls.iter().find(|c| c.id == e.call_id));
                (app, export, call)
            })
    }
    if !keys(before).eq(keys(after)) || !bindings(before).eq(bindings(after)) {
        return Err(Status::error(
            "READ_ONLY_SEQUENCE",
            "Imported sequence keys and mappings are read-only",
        ));
    }
    Ok(())
}
