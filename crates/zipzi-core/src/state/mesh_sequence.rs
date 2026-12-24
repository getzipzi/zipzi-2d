//! Mesh sequence data retained for imported projects and rendering.
use super::*;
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
