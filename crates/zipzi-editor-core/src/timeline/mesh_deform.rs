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
            view.mesh_vertex_selections
                .insert(mesh.into(), [(vertex, 1.)].into());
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
        let model = self
            .document()
            .ok_or_else(|| anyhow::anyhow!("Document closed"))?
            .skeletal_document();
        let skin = model
            .mesh(mesh)
            .and_then(|m| m.skinning.as_ref())
            .ok_or_else(|| anyhow::anyhow!("Mesh has no bone influences"))?;
        let bone = &skin
            .vertex(vertex)
            .and_then(|v| v.influences.iter().find(|i| i.id == influence))
            .ok_or_else(|| anyhow::anyhow!("Bone influence no longer exists"))?
            .bind
            .bone_id;
        let mut choices = vec![(vertex, influence)];
        if let Some(selection) = self
            .timeline_view()
            .and_then(|v| v.mesh_vertex_selections.get(mesh))
            .filter(|s| s.contains_key(&vertex))
        {
            for &id in selection.keys().filter(|&&id| id != vertex) {
                if let Some(input) = skin
                    .vertex(id)
                    .and_then(|v| v.influences.iter().find(|i| i.bind.bone_id == *bone))
                {
                    choices.push((id, input.id));
                }
            }
        }
        self.update_timeline_view(document, |view| {
            for (id, influence) in choices {
                view.mesh_deform_influences
                    .insert((mesh.to_owned(), id), influence);
            }
        })
    }

    pub fn mesh_deform_field_command(
        &self,
        mesh: &str,
        vertex: VertexId,
        influence: Option<u32>,
        selected_key: Option<&TimelineKeyRef>,
        x: Option<f32>,
        y: Option<f32>,
    ) -> Result<TimelineCommand> {
        let write = |vertex, influence| TimelineCommand::WriteMeshDeform {
            mesh: mesh.to_owned(),
            vertex,
            influence,
            selected_key: selected_key.cloned(),
            x,
            y,
        };
        if selected_key.is_none()
            && let Some(selection) = self.animation_vertex_selection(mesh)
        {
            ensure!(!selection.is_empty(), "Select a mesh vertex");
            if selection.len() < 2 || !selection.contains_key(&vertex) {
                return Ok(write(vertex, influence));
            }
            let writes = selection
                .keys()
                .map(|&id| Ok(write(id, self.selected_deform_influence(mesh, id)?)))
                .collect::<Result<Vec<_>>>()?;
            return Ok(TimelineCommand::WriteSelection(writes));
        }
        Ok(write(vertex, influence))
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
