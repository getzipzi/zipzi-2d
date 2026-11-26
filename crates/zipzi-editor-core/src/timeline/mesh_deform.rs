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
    influence: Option<u32>,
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
    let mut base = if let Some(binding) = &geometry.skinning {
        ensure!(
            binding.vertex(vertex).is_some_and(|vertex| vertex
                .influences
                .iter()
                .any(|input| influence == Some(input.id))),
            "Bone influence no longer exists"
        );
        Vec2::default()
    } else if model.binding_for_mesh(mesh).is_some()
        || model.blend_bindings_for_target(mesh).next().is_some()
    {
        let values = zipzi_animation::MotionEditingPreview::sample_parameters(model, clip, time)?;
        zipzi_core::evaluation::authoring_mesh_positions(model, mesh, &values)?[index]
    } else {
        geometry.base_positions[index]
    };
    if geometry.skinning.is_none()
        && let Some(rig) = model.rig()
        && let Some(attachment) = rig.attachments.iter().find(|a| a.mesh_id == mesh)
        && let Some(channels) = zipzi_animation::skeletal::sample_rigid_attachment_channels(
            rig,
            clip,
            attachment,
            geometry.vertex_ids.len(),
            time,
        )?
    {
        let slot = model
            .mesh_order()
            .iter()
            .position(|id| id == mesh)
            .expect("admitted Mesh");
        let prepared = model
            .prepared_rig()
            .map_err(Clone::clone)?
            .expect("admitted skeleton");
        if let Some(frame) =
            prepared.rigid_attachment_geometry(slot, geometry.vertex_ids.len(), Some(&channels))?
        {
            base = frame.position(index, geometry.base_positions[index], base);
        }
    }
    let mut offset = Vec2::default();
    if let Some(track) = clip
        .skeletal
        .as_ref()
        .and_then(|motion| motion.channels.deforms.get(mesh))
    {
        if let Some(influence) = influence {
            zipzi_animation::skeletal::visit_mesh_influence_offsets(
                &track.keys,
                time,
                |point, weight| {
                    if point.vertex_id == vertex && point.influence_id == influence {
                        offset.x += point.offset.x * weight;
                        offset.y += point.offset.y * weight;
                    }
                },
            );
            return Ok(MeshDeformSample { base, offset });
        }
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
