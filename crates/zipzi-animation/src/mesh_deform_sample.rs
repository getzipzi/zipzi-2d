use crate::{skeletal, MotionEditingPreview};
use std::collections::HashMap;
use zipzi_core::{document::MotionClip, state::DocumentState, Mesh, Status, Vec2, VertexId};

pub use zipzi_contract::authoring::reports::{MeshDeformSample, MeshDeformSpace};

type Target = (VertexId, Option<u32>);

/// One mesh at a fixed authoring time. Sample bindings, attachment geometry
/// and deform tracks once when a gesture needs many vertex positions.
pub struct MeshDeformPose {
    samples: HashMap<Target, MeshDeformSample>,
}

impl MeshDeformPose {
    pub fn sample(
        doc: &DocumentState,
        clip: &MotionClip,
        mesh: &str,
        time: f32,
    ) -> Result<Self, Status> {
        let mesh = checked_mesh(doc, mesh, time)?;
        let mut samples = HashMap::with_capacity(mesh.vertex_ids.len());
        if let Some(skin) = &mesh.skinning {
            for vertex in &skin.vertices {
                for influence in &vertex.influences {
                    samples.insert(
                        (vertex.vertex_id, Some(influence.id)),
                        MeshDeformSample {
                            space: MeshDeformSpace::BoneLocal,
                            base: Vec2::default(),
                            offset: Vec2::default(),
                        },
                    );
                }
            }
        } else {
            visit_bases(
                doc,
                clip,
                mesh,
                time,
                0..mesh.vertex_ids.len(),
                |vertex, base| {
                    samples.insert(
                        (vertex, None),
                        MeshDeformSample {
                            space: MeshDeformSpace::MeshLocal,
                            base,
                            offset: Vec2::default(),
                        },
                    );
                },
            )?;
        }
        visit_offsets(clip, mesh, time, |target, delta| {
            if let Some(sample) = samples.get_mut(&target) {
                sample.offset.x += delta.x;
                sample.offset.y += delta.y;
            }
        });
        Ok(Self { samples })
    }

    pub fn get(&self, vertex: VertexId, influence: Option<u32>) -> Option<&MeshDeformSample> {
        self.samples.get(&(vertex, influence))
    }
}

pub fn sample_mesh_deform(
    doc: &DocumentState,
    clip: &MotionClip,
    mesh: &str,
    vertex: VertexId,
    influence: Option<u32>,
    time: f32,
) -> Result<MeshDeformSample, Status> {
    let mesh = checked_mesh(doc, mesh, time)?;
    let index = mesh
        .vertex_ids
        .iter()
        .position(|&id| id == vertex)
        .ok_or_else(|| Status::error("MISSING_VERTEX", vertex.to_string()))?;
    let mut base = Vec2::default();
    let space = if let Some(skin) = &mesh.skinning {
        if !skin
            .vertex(vertex)
            .is_some_and(|v| v.influences.iter().any(|i| Some(i.id) == influence))
        {
            return Err(Status::error("MISSING_SKIN_INFLUENCE", vertex.to_string()));
        }
        MeshDeformSpace::BoneLocal
    } else {
        if influence.is_some() {
            return Err(Status::error("MISSING_SKIN_INFLUENCE", &mesh.id));
        }
        visit_bases(doc, clip, mesh, time, index..index + 1, |_, position| {
            base = position
        })?;
        MeshDeformSpace::MeshLocal
    };
    let mut offset = Vec2::default();
    visit_offsets(clip, mesh, time, |target, delta| {
        if target == (vertex, influence) {
            offset.x += delta.x;
            offset.y += delta.y;
        }
    });
    Ok(MeshDeformSample {
        space,
        base,
        offset,
    })
}

fn checked_mesh<'a>(doc: &'a DocumentState, mesh: &str, time: f32) -> Result<&'a Mesh, Status> {
    if !time.is_finite() || time < 0. {
        return Err(Status::error(
            "INVALID_TIME",
            "Expected finite nonnegative clip time",
        ));
    }
    doc.mesh(mesh)
        .ok_or_else(|| Status::error("MISSING_MESH", mesh))
}

fn visit_bases(
    doc: &DocumentState,
    clip: &MotionClip,
    mesh: &Mesh,
    time: f32,
    indices: std::ops::Range<usize>,
    mut visit: impl FnMut(VertexId, Vec2),
) -> Result<(), Status> {
    let id = &mesh.id;
    let positions = if doc.binding_for_mesh(id).is_some()
        || doc.blend_bindings_for_target(id).next().is_some()
    {
        let values = MotionEditingPreview::sample_parameters(doc, clip, time)
            .map_err(|err| Status::error("MOTION_SAMPLE_FAILED", err.to_string()))?;
        Some(zipzi_core::evaluation::authoring_mesh_positions(
            doc, id, &values,
        )?)
    } else {
        None
    };
    let positions = positions.as_deref().unwrap_or(&mesh.base_positions);
    let count = mesh.vertex_ids.len();
    let channels = match (doc.rig(), doc.slot_member(id)) {
        (Some(rig), Some((_, member))) => {
            skeletal::sample_rigid_mesh_channels(rig, clip, member, count, time)?
        }
        _ => None,
    };
    let frame = if let Some(channels) = &channels {
        let slot = doc.mesh_order().iter().position(|mesh| mesh == id).unwrap();
        let rig = doc.prepared_rig().map_err(Clone::clone)?.unwrap();
        rig.rigid_mesh_geometry(slot, count, Some(channels))?
    } else {
        None
    };
    for i in indices {
        let base = frame.as_ref().map_or(positions[i], |f| {
            f.position(i, mesh.base_positions[i], positions[i])
        });
        visit(mesh.vertex_ids[i], base);
    }
    Ok(())
}

fn visit_offsets(clip: &MotionClip, mesh: &Mesh, time: f32, mut visit: impl FnMut(Target, Vec2)) {
    let Some(track) = clip
        .skeletal
        .as_ref()
        .and_then(|s| s.channels.deforms.get(&mesh.id))
    else {
        return;
    };
    if mesh.skinning.is_some() {
        skeletal::visit_mesh_influence_offsets(&track.keys, time, |p, w| {
            visit(
                (p.vertex_id, Some(p.influence_id)),
                Vec2::new(w * p.offset.x, w * p.offset.y),
            )
        });
    } else {
        skeletal::visit_mesh_deform_offsets(&track.keys, time, |p, w| {
            visit(
                (p.vertex_id, None),
                Vec2::new(w * p.offset.x, w * p.offset.y),
            )
        });
    }
}
