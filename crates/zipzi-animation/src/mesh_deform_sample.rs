use crate::{skeletal, MotionEditingPreview};
use zipzi_core::{document::MotionClip, state::DocumentState, Status, Vec2, VertexId};

pub use zipzi_contract::authoring::reports::{MeshDeformSample, MeshDeformSpace};
pub fn sample_mesh_deform(
    doc: &DocumentState,
    clip: &MotionClip,
    mesh: &str,
    vertex: VertexId,
    influence: Option<u32>,
    time: f32,
) -> Result<MeshDeformSample, Status> {
    if !time.is_finite() || time < 0. {
        return Err(Status::error(
            "INVALID_TIME",
            "Expected finite nonnegative clip time",
        ));
    }
    let m = doc
        .mesh(mesh)
        .ok_or_else(|| Status::error("MISSING_MESH", mesh))?;
    let index = m
        .vertex_ids
        .iter()
        .position(|&id| id == vertex)
        .ok_or_else(|| Status::error("MISSING_VERTEX", vertex.to_string()))?;
    let track = clip
        .skeletal
        .as_ref()
        .and_then(|s| s.channels.deforms.get(mesh));
    let mut offset = Vec2::default();
    if let Some(skin) = &m.skinning {
        let id = influence
            .filter(|id| {
                skin.vertex(vertex)
                    .is_some_and(|v| v.influences.iter().any(|i| i.id == *id))
            })
            .ok_or_else(|| Status::error("MISSING_SKIN_INFLUENCE", vertex.to_string()))?;
        if let Some(track) = track {
            skeletal::visit_mesh_influence_offsets(&track.keys, time, |sample, w| {
                if sample.vertex_id == vertex && sample.influence_id == id {
                    offset.x += w * sample.offset.x;
                    offset.y += w * sample.offset.y;
                }
            });
        }
        return Ok(MeshDeformSample {
            space: MeshDeformSpace::BoneLocal,
            base: Vec2::default(),
            offset,
        });
    }
    if influence.is_some() {
        return Err(Status::error("MISSING_SKIN_INFLUENCE", mesh));
    }
    let original = m.base_positions[index];
    let mut base = original;
    if doc.binding_for_mesh(mesh).is_some() || doc.blend_bindings_for_target(mesh).next().is_some()
    {
        let values = MotionEditingPreview::sample_parameters(doc, clip, time)
            .map_err(|err| Status::error("MOTION_SAMPLE_FAILED", err.to_string()))?;
        base = zipzi_core::evaluation::authoring_mesh_positions(doc, mesh, &values)?[index];
    }
    if let (Some(rig), Some((_, member))) = (doc.rig(), doc.slot_member(mesh)) {
        let count = m.vertex_ids.len();
        if let Some(channels) =
            skeletal::sample_rigid_mesh_channels(rig, clip, member, count, time)?
        {
            let slot = doc.mesh_order().iter().position(|id| id == mesh).unwrap();
            let rig = doc.prepared_rig().map_err(Clone::clone)?.unwrap();
            if let Some(frame) = rig.rigid_mesh_geometry(slot, count, Some(&channels))? {
                base = frame.position(index, original, base);
            }
        }
    }
    if let Some(track) = track {
        skeletal::visit_mesh_deform_offsets(&track.keys, time, |sample, w| {
            if sample.vertex_id == vertex {
                offset.x += w * sample.offset.x;
                offset.y += w * sample.offset.y;
            }
        });
    }
    Ok(MeshDeformSample {
        space: MeshDeformSpace::MeshLocal,
        base,
        offset,
    })
}
