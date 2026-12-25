use super::*;
use crate::{DocumentId, Editor};
use anyhow::{Result, ensure};
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_core::skeleton::{DeformKey, MeshSkinInfluence, MeshSkinVertex};
use zipzi_core::{Vec2, VertexId};

pub(super) use zipzi_animation::sample_mesh_deform;

impl TimelineKeyRef {
    pub(crate) fn mesh_deform_key<'a>(
        &self,
        model: &'a zipzi_core::state::DocumentState,
        mesh: &str,
    ) -> Option<&'a DeformKey> {
        let track = model
            .motion(&self.clip_id)?
            .skeletal
            .as_ref()?
            .channels
            .deforms
            .get(mesh)?;
        track.keys.iter().find(|key| key.id == self.key_id)
    }
}

impl TimelineViewState {
    pub(crate) fn mesh_deform_influence<'a>(
        &self,
        mesh: &str,
        vertex: &'a MeshSkinVertex,
        keyed: Option<u32>,
    ) -> Option<&'a MeshSkinInfluence> {
        let find = |id| vertex.influences.iter().find(|i| i.id == id);
        self.mesh_deform_influences
            .get(&(mesh.into(), vertex.vertex_id))
            .and_then(|&id| find(id))
            .or_else(|| keyed.and_then(find))
            .or_else(|| vertex.influences.first())
    }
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
        let sample = key.and_then(|key| key.mesh_deform_key(&model, mesh));
        let weighted = sample.and_then(|key| key.influence_offsets.as_ref());
        let vertex = self
            .animation()?
            .selection
            .vertices
            .iter()
            .rev()
            .find(|point| point.object.id == mesh)
            .map(|point| point.id)
            .or_else(|| view.mesh_deform_vertices.get(mesh).copied())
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
        let keyed = weighted.and_then(|points| {
            points
                .iter()
                .find(|point| point.vertex_id == vertex)
                .map(|point| point.influence_id)
        });
        let influence = view.mesh_deform_influence(mesh, binding.vertex(vertex)?, keyed)?;
        Some((vertex, Some(influence.id)))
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
                    .channel(&TimelineChannelId::Property(StateProperty::MeshGeometry {
                        mesh: mesh.into()
                    }))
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
        })?;
        if self.editing_context() == Some(crate::EditingContext::Animation)
            && let Some(object) = self
                .workspace_selection()
                .iter()
                .find(|object| object.kind == crate::ObjectKind::Mesh && object.id == mesh)
        {
            // Keep timeline field inspection and key selection intact.
            let component = crate::ComponentRef {
                object: object.clone(),
                id: vertex,
            };
            let vertices = &mut self
                .active_session_mut()
                .unwrap()
                .animation
                .playback
                .selection
                .vertices;
            vertices.retain(|point| point.object != component.object);
            vertices.push(component);
        }
        Ok(())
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
        ensure!(
            skin.vertex(vertex)
                .is_some_and(|v| v.influences.iter().any(|i| i.id == influence)),
            "Bone influence no longer exists"
        );
        self.update_timeline_view(document, |view| {
            view.mesh_deform_influences
                .insert((mesh.to_owned(), vertex), influence);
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
        Ok(TimelineCommand::WriteMeshDeform {
            mesh: mesh.to_owned(),
            vertex,
            influence,
            selected_key: selected_key.cloned(),
            x,
            y,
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
            .timeline_edit()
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
