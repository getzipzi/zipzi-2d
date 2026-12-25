use super::*;
use std::collections::BTreeMap;
use zipzi_core::skeleton::{
    DeformKey, MeshInfluenceOffset, MeshVertexOffset, SkeletalChannels, SkeletalKeyTrack,
};
use zipzi_core::{Vec2, VertexId};

impl CurveWorkspace {
    pub(crate) fn write_warp_key(
        &mut self,
        document: &DocumentBuilder,
        deformer: String,
        track_id: String,
        key_id: String,
        time: f32,
        offsets: Option<Vec<Vec2>>,
        bezier: Option<zipzi_contract::warp_bezier::WarpBezier>,
    ) -> Result<(), Status> {
        use zipzi_core::skeleton::WarpKey;
        document.authoring_unlocked(&deformer)?;
        let w = document
            .transform(&deformer)
            .and_then(|t| t.warp())
            .ok_or_else(|| error("INVALID_WARP_TARGET", &deformer))?;
        self.apply(document, |clip| {
            time_in_clip(clip, time)?;
            let t = skeletal::authored_channels(document, &clip.id, &mut clip.skeletal)
                .warps
                .entry(deformer)
                .or_insert_with(|| SkeletalKeyTrack {
                    id: track_id,
                    keys: Default::default(),
                });
            let at = t.keys.partition_point(|k| k.time < time);
            let existing = t.keys.get(at).filter(|k| k.time == time);
            if offsets.is_none() && bezier.is_some() {
                return Err(error("INVALID_WARP_BEZIER", &key_id));
            }
            if existing.is_some() && offsets.is_none() {
                return Ok(());
            }
            let points = offsets
                .or_else(|| WarpKey::sample(&t.keys, time))
                .unwrap_or_else(|| vec![Vec2::default(); w.points.len()]);
            let key = WarpKey {
                id: existing.map_or(key_id, |k| k.id.clone()),
                time,
                rows: w.rows,
                columns: w.columns,
                offsets: points.into(),
                bezier,
            };
            if existing.is_some() {
                t.keys[at] = key;
            } else {
                t.keys.insert(at, key);
            }
            Ok(())
        })
    }

    /// Validate each target here. The caller validates the complete clip once
    /// after all mesh tracks have been written to this temporary workspace.
    pub(crate) fn write_mesh_deform_key_unchecked(
        &mut self,
        document: &DocumentBuilder,
        mesh: &str,
        new_track: &str,
        new_key: &str,
        time: f32,
        changes: &[(VertexId, Option<u32>, Vec2)],
    ) -> Result<(), Status> {
        let clip = &mut self.clip;
        time_in_clip(clip, time)?;
        let geometry = document
            .mesh(mesh)
            .ok_or_else(|| error("MISSING_MESH", mesh))?;
        let vertex_ids = (changes.len() > 1)
            .then(|| geometry.vertex_ids.iter().copied().collect::<HashSet<_>>());
        let skin_vertices = geometry
            .skinning
            .as_ref()
            .and_then(|skin| (changes.len() > 1).then(|| skin.vertices_by_id()));
        let contains_vertex = |id| {
            vertex_ids.as_ref().map_or_else(
                || geometry.vertex_ids.contains(&id),
                |ids| ids.contains(&id),
            )
        };
        for &(vertex_id, influence_id, offset) in changes {
            if !contains_vertex(vertex_id) {
                return Err(error(
                    "MISSING_DEFORM_VERTEX",
                    format!("{mesh}: {vertex_id}"),
                ));
            }
            match (influence_id, &geometry.skinning) {
                (Some(id), Some(binding))
                    if skin_vertices
                        .as_ref()
                        .map_or_else(
                            || binding.vertex(vertex_id),
                            |vertices| vertices.get(&vertex_id).copied(),
                        )
                        .is_some_and(|vertex| {
                            vertex.influences.iter().any(|influence| influence.id == id)
                        }) =>
                {
                    ()
                }
                (None, None) => (),
                (Some(id), _) => {
                    return Err(error(
                        "MISSING_DEFORM_INFLUENCE",
                        format!("{mesh}: {vertex_id}/{id}"),
                    ))
                }
                (None, Some(_)) => return Err(error("DEFORM_INFLUENCE_REQUIRED", mesh)),
            }
            if !offset.x.is_finite() || !offset.y.is_finite() {
                return Err(error("INVALID_MOTION_VALUE", mesh));
            }
        }
        let weighted = geometry.skinning.is_some();
        let track = skeletal::authored_channels(document, &clip.id, &mut clip.skeletal)
            .deforms
            .entry(mesh.into())
            .or_insert_with(|| SkeletalKeyTrack {
                id: new_track.into(),
                keys: Default::default(),
            });
        let insertion = track.keys.binary_search_by(|key| {
            if key.time == time {
                std::cmp::Ordering::Equal
            } else {
                key.time.total_cmp(&time)
            }
        });
        let mut offsets = BTreeMap::new();
        let mut add = |target, point: Vec2, weight| {
            let value: &mut Vec2 = offsets.entry(target).or_default();
            value.x += point.x * weight;
            value.y += point.y * weight;
        };
        if weighted {
            zipzi_animation::skeletal::visit_mesh_influence_offsets(
                &track.keys,
                time,
                |sample, weight| {
                    add(
                        (sample.vertex_id, Some(sample.influence_id)),
                        sample.offset,
                        weight,
                    );
                },
            );
        } else {
            zipzi_animation::skeletal::visit_mesh_deform_offsets(
                &track.keys,
                time,
                |sample, weight| {
                    add((sample.vertex_id, None), sample.offset, weight);
                },
            );
        }
        for &(vertex_id, influence_id, offset) in changes {
            offsets.insert((vertex_id, influence_id), offset);
        }
        let mut key = DeformKey {
            id: insertion.map_or_else(|_| new_key.into(), |index| track.keys[index].id.clone()),
            time,
            offset: 0,
            values: Default::default(),
            interpolation: None,
            vertex_offsets: None,
            influence_offsets: None,
        };
        if weighted {
            key.influence_offsets = Some(
                offsets
                    .into_iter()
                    .map(|((vertex_id, influence_id), offset)| MeshInfluenceOffset {
                        vertex_id,
                        influence_id: influence_id.expect("weighted targets"),
                        offset,
                    })
                    .collect(),
            );
        } else {
            key.vertex_offsets = Some(
                offsets
                    .into_iter()
                    .map(|((vertex_id, _), offset)| MeshVertexOffset { vertex_id, offset })
                    .collect(),
            );
        }
        match insertion {
            Ok(index) => track.keys[index] = key,
            Err(index) => track.keys.insert(index, key),
        }
        Ok(())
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
                .is_some_and(|key| key.vertex_offsets.is_some() || key.influence_offsets.is_some())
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
