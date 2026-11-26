use super::*;
use std::collections::BTreeMap;
use zipzi_core::skeleton::{DeformKey, MeshVertexOffset, SkeletalChannels, SkeletalKeyTrack};
use zipzi_core::{Vec2, VertexId};

impl CurveWorkspace {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn write_mesh_deform_key(
        &mut self,
        document: &DocumentBuilder,
        mesh: &str,
        vertex_id: VertexId,
        new_track: &str,
        new_key: &str,
        time: f32,
        offset: Vec2,
    ) -> Result<(), Status> {
        self.apply(document, |clip| {
            time_in_clip(clip, time)?;
            let geometry = document
                .mesh(mesh)
                .ok_or_else(|| error("MISSING_MESH", mesh))?;
            if !geometry.vertex_ids.contains(&vertex_id) {
                return Err(error(
                    "MISSING_DEFORM_VERTEX",
                    format!("{mesh}: {vertex_id}"),
                ));
            }
            if !offset.x.is_finite() || !offset.y.is_finite() {
                return Err(error("INVALID_MOTION_VALUE", mesh));
            }
            let track = skeletal::authored_channels(document, &clip.id, &mut clip.skeletal)
                .deforms
                .entry(mesh.into())
                .or_insert_with(|| SkeletalKeyTrack {
                    id: new_track.into(),
                    keys: Default::default(),
                });
            let point = MeshVertexOffset { vertex_id, offset };
            let index = match track.keys.binary_search_by(|key| {
                if key.time == time {
                    std::cmp::Ordering::Equal
                } else {
                    key.time.total_cmp(&time)
                }
            }) {
                Ok(index) => {
                    let samples = track.keys[index]
                        .vertex_offsets
                        .as_mut()
                        .ok_or_else(|| error("INVALID_MESH_DEFORM_KEY", mesh))?;
                    match samples.binary_search_by_key(&vertex_id, |sample| sample.vertex_id) {
                        Ok(index) => samples[index] = point,
                        Err(index) => samples.insert(index, point),
                    }
                    return Ok(());
                }
                Err(index) => index,
            };
            let mut offsets = BTreeMap::<VertexId, Vec2>::new();
            zipzi_animation::skeletal::visit_mesh_deform_offsets(
                &track.keys,
                time,
                |sample, weight| {
                    let offset = offsets.entry(sample.vertex_id).or_default();
                    offset.x += sample.offset.x * weight;
                    offset.y += sample.offset.y * weight;
                },
            );
            offsets.insert(vertex_id, offset);
            track.keys.insert(
                index,
                DeformKey {
                    id: new_key.into(),
                    time,
                    offset: 0,
                    values: Default::default(),
                    interpolation: None,
                    vertex_offsets: Some(
                        offsets
                            .into_iter()
                            .map(|(vertex_id, offset)| MeshVertexOffset { vertex_id, offset })
                            .collect(),
                    ),
                },
            );
            Ok(())
        })
    }
}

pub(super) fn delete_keys(
    channels: &mut SkeletalChannels,
    track_id: &str,
    removed: &HashSet<&str>,
) -> Result<bool, Status> {
    let Some((mesh, track)) = channels.deforms.iter_mut().find(|(_, track)| {
        track.id == track_id
            && track
                .keys
                .first()
                .is_some_and(|key| key.vertex_offsets.is_some())
    }) else {
        return Ok(false);
    };
    if let Some(id) = removed
        .iter()
        .find(|id| !track.keys.iter().any(|key| key.id == **id))
    {
        return Err(error("MISSING_MOTION_KEY", *id));
    }
    track.keys.retain(|key| !removed.contains(key.id.as_str()));
    if track.keys.is_empty() {
        let mesh = mesh.clone();
        channels.deforms.remove(&mesh);
    }
    Ok(true)
}
