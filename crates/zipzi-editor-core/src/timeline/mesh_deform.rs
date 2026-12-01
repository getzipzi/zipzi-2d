use super::*;
use crate::{DocumentId, Editor};
use anyhow::{Result, ensure};
use zipzi_core::{Vec2, VertexId};

pub(super) use zipzi_animation::sample_mesh_deform;

impl Editor {
    pub fn mesh_deform_target(
        &self,
        mesh: &str,
        key: Option<&TimelineKeyRef>,
    ) -> Option<(VertexId, Option<u32>)> {
        let model = self.document()?.skeletal_document();
        let geometry = model.mesh(mesh)?;
        let view = self.timeline_view()?;
        let sample = key.and_then(|key| {
            model
                .motion(&key.clip_id)?
                .skeletal
                .as_ref()?
                .channels
                .deforms
                .get(mesh)?
                .keys
                .iter()
                .find(|sample| sample.id == key.key_id)
        });
        let weighted = sample.and_then(|key| key.influence_offsets.as_ref());
        let vertex = view
            .mesh_deform_vertices
            .get(mesh)
            .copied()
            .filter(|id| geometry.vertex_ids.contains(id))
            .or_else(|| weighted.and_then(|points| points.first().map(|point| point.vertex_id)))
            .or_else(|| {
                sample.and_then(|key| {
                    key.vertex_offsets
                        .as_ref()?
                        .first()
                        .map(|point| point.vertex_id)
                })
            })
            .or_else(|| geometry.vertex_ids.first().copied())?;
        let Some(binding) = &geometry.skinning else {
            return Some((vertex, None));
        };
        let weights = &binding.vertex(vertex)?.influences;
        let influence = view
            .mesh_deform_influences
            .get(&(mesh.into(), vertex))
            .copied()
            .filter(|id| weights.iter().any(|weight| weight.id == *id))
            .or_else(|| {
                weighted.and_then(|points| {
                    points
                        .iter()
                        .find(|point| point.vertex_id == vertex)
                        .map(|point| point.influence_id)
                })
            })
            .or_else(|| weights.first().map(|weight| weight.id))?;
        Some((vertex, Some(influence)))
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

    pub fn select_mesh_deform_influence(
        &mut self,
        document: DocumentId,
        mesh: &str,
        vertex: VertexId,
        influence: u32,
    ) -> Result<()> {
        ensure!(
            self.document().and_then(|doc| {
                let model = doc.skeletal_document();
                let vertex = model.mesh(mesh)?.skinning.as_ref()?.vertex(vertex)?;
                Some(
                    vertex
                        .influences
                        .iter()
                        .any(|weight| weight.id == influence),
                )
            }) == Some(true),
            "Bone influence no longer exists"
        );
        self.update_timeline_view(document, |view| {
            view.mesh_deform_influences
                .insert((mesh.into(), vertex), influence);
        })
    }

    pub fn mesh_deform_position(
        &self,
        mesh: &str,
        vertex: VertexId,
        influence: Option<u32>,
        time: f32,
    ) -> Result<Vec2> {
        let projection = self
            .timeline_baseline_projection()
            .ok_or_else(|| anyhow::anyhow!("Select a motion"))?;
        let model = self
            .document()
            .ok_or_else(|| anyhow::anyhow!("Document closed"))?
            .skeletal_document();
        let clip = self
            .canvas_pose_candidate()
            .and_then(|_| self.timeline_edit())
            .map(|edit| &edit.candidate)
            .filter(|clip| clip.id == projection.clip_id)
            .or_else(|| model.motion(&projection.clip_id))
            .ok_or_else(|| anyhow::anyhow!("Motion no longer exists"))?;
        let sample = sample_mesh_deform(&model, clip, mesh, vertex, influence, time)?;
        Ok(Vec2::new(
            sample.base.x + sample.offset.x,
            sample.base.y + sample.offset.y,
        ))
    }
}
