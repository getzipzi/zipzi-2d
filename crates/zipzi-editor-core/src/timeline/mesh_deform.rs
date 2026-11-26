use super::*;
use crate::{DocumentId, Editor};
use anyhow::{Result, ensure};
use zipzi_core::document::MotionClip;
use zipzi_core::state::DocumentState;
use zipzi_core::{Vec2, VertexId};

pub(super) struct MeshDeformSample {
    pub base: Vec2,
    pub offset: Vec2,
}

pub(super) fn sample_mesh_deform(
    model: &DocumentState,
    clip: &MotionClip,
    mesh: &str,
    vertex: VertexId,
    time: f32,
) -> Result<MeshDeformSample> {
    let geometry = model
        .mesh(mesh)
        .ok_or_else(|| anyhow::anyhow!("Mesh no longer exists"))?;
    let index = geometry
        .vertex_ids
        .iter()
        .position(|&id| id == vertex)
        .ok_or_else(|| anyhow::anyhow!("Vertex no longer exists"))?;
    let base = if model.binding_for_mesh(mesh).is_some()
        || model.blend_bindings_for_target(mesh).next().is_some()
    {
        let values = zipzi_animation::MotionEditingPreview::sample_parameters(model, clip, time)?;
        zipzi_core::evaluation::authoring_mesh_positions(model, mesh, &values)?[index]
    } else {
        geometry.base_positions[index]
    };
    let mut offset = Vec2::default();
    if let Some(track) = clip
        .skeletal
        .as_ref()
        .and_then(|motion| motion.channels.deforms.get(mesh))
    {
        zipzi_animation::skeletal::visit_mesh_deform_offsets(&track.keys, time, |point, weight| {
            if point.vertex_id == vertex {
                offset.x += point.offset.x * weight;
                offset.y += point.offset.y * weight;
            }
        });
    }
    Ok(MeshDeformSample { base, offset })
}

impl Editor {
    pub fn mesh_deform_vertex(&self, mesh: &str, key: Option<&TimelineKeyRef>) -> Option<VertexId> {
        let model = self.document()?.skeletal_document();
        let geometry = model.mesh(mesh)?;
        if let Some(&id) = self.timeline_view()?.mesh_deform_vertices.get(mesh)
            && geometry.vertex_ids.contains(&id)
        {
            return Some(id);
        }
        key.and_then(|key| {
            model
                .motion(&key.clip_id)?
                .skeletal
                .as_ref()?
                .channels
                .deforms
                .get(mesh)?
                .keys
                .iter()
                .find(|sample| sample.id == key.key_id)?
                .vertex_offsets
                .as_ref()?
                .first()
                .map(|point| point.vertex_id)
        })
        .or_else(|| geometry.vertex_ids.first().copied())
    }

    pub fn select_mesh_deform_vertex(
        &mut self,
        document: DocumentId,
        mesh: &str,
        vertex: VertexId,
    ) -> Result<()> {
        ensure!(
            self.timeline_projection()
                .is_some_and(|projection| projection
                    .channel(&TimelineChannelId::MeshDeform(mesh.into()))
                    .is_some()),
            "Mesh deform channel no longer exists"
        );
        ensure!(
            self.document().and_then(|doc| doc
                .skeletal_document()
                .mesh(mesh)
                .map(|mesh| mesh.vertex_ids.contains(&vertex)))
                == Some(true),
            "Vertex no longer exists"
        );
        self.update_timeline_view(document, |view| {
            view.mesh_deform_vertices.insert(mesh.into(), vertex);
        })
    }

    pub fn mesh_deform_position(&self, mesh: &str, vertex: VertexId, time: f32) -> Result<Vec2> {
        let projection = self
            .timeline_baseline_projection()
            .ok_or_else(|| anyhow::anyhow!("Select a motion"))?;
        let model = self
            .document()
            .ok_or_else(|| anyhow::anyhow!("Document closed"))?
            .skeletal_document();
        let clip = model
            .motion(&projection.clip_id)
            .ok_or_else(|| anyhow::anyhow!("Motion no longer exists"))?;
        let sample = sample_mesh_deform(&model, clip, mesh, vertex, time)?;
        Ok(Vec2::new(
            sample.base.x + sample.offset.x,
            sample.base.y + sample.offset.y,
        ))
    }
}
