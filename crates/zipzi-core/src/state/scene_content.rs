use super::*;
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct SceneContentOutcome {
    pub affected: Vec<String>,
    pub report: SceneContentReport,
    pub work: ConversionWork,
}
impl DocumentState {
    pub fn scene_content_value(
        &self,
        owner: &str,
        target: &SceneContentTarget,
    ) -> Result<SceneContentValue, Status> {
        self.content.model().scene_content_value(owner, target)
    }
}
impl DocumentBuilder {
    /// Set absolute base positions by stable vertex ID, carrying along bind points
    /// and explicitly stored sequence positions.
    pub fn set_vertex_positions(
        &mut self,
        mesh_id: &str,
        updates: &[(VertexId, Vec2)],
    ) -> Result<(), Status> {
        self.write(|this| {
            let patches = updates
                .iter()
                .map(|&(vertex_id, position)| VertexContentPatch {
                    vertex_id,
                    position: Some(position),
                    uv: None,
                });
            this.update_base_vertices(mesh_id, patches, None, &Default::default())?;
            Ok(())
        })
    }

    pub fn edit_scene_content(
        &mut self,
        edit: SceneContentEdit,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<SceneContentOutcome, Status> {
        self.write(|this| {
            if let SceneContentEdit::MeshVertices {
                mesh_id,
                target: ShapeTarget::Base,
                updates,
            } = edit
            {
                let work = this.update_base_vertices(
                    &mesh_id,
                    updates.into_iter(),
                    Some(limits),
                    control,
                )?;
                return Ok(SceneContentOutcome {
                    affected: vec![mesh_id],
                    report: SceneContentReport::default(),
                    work,
                });
            }
            if matches!(
                &edit,
                SceneContentEdit::InsertMeshVertices { .. }
                    | SceneContentEdit::DeleteMeshVertices { .. }
                    | SceneContentEdit::ReorderMeshVertices { .. }
            ) {
                this.validate_attachment_layouts()?;
            }
            let resize = match &edit {
                SceneContentEdit::ResizeWarp {
                    transform_id,
                    rows,
                    columns,
                    ..
                } => Some((transform_id.clone(), *rows, *columns)),
                _ => None,
            };
            let mut changes = this
                .content
                .model()
                .plan_scene_content_with_control(edit, limits, control)?;
            let mut motions = Vec::new();
            if let Some((transform_id, rows, columns)) = &resize {
                let model = this.content.model();
                if let Some(old) = model.get_transform(transform_id).and_then(|t| t.warp()) {
                    if (*rows, *columns) != (old.rows, old.columns)
                        && (1..=64).contains(rows)
                        && (1..=64).contains(columns)
                    {
                        for clip in model
                            .motion_order()
                            .iter()
                            .filter_map(|id| model.get_motion(id))
                        {
                            let Some(track) = clip
                                .skeletal
                                .as_ref()
                                .and_then(|s| s.channels.warps.get(transform_id))
                            else {
                                continue;
                            };
                            this.authoring_unlocked(&clip.id)?;
                            this.authoring_unlocked(&track.id)?;
                            for k in &track.keys {
                                this.authoring_unlocked(&k.id)?;
                            }
                            let mut clip = clip.clone();
                            let channels =
                                Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels);
                            for key in &mut channels.warps.get_mut(transform_id).unwrap().keys {
                                control.check()?;
                                if key.offsets.len() != old.points.len() {
                                    return Err(Status::error("INCOMPATIBLE_WARP_LAYOUT", &key.id));
                                }
                                key.offsets =
                                    crate::model_validation::scene_content::warp::resample(
                                        &key.offsets,
                                        old,
                                        *rows,
                                        *columns,
                                        control,
                                    )?
                                    .into();
                                key.rows = *rows;
                                key.columns = *columns;
                            }
                            motions.push(clip);
                        }
                    }
                }
            }
            this.install_scene_delta(changes.domain.delta)?;
            for clip in motions {
                changes.domain.affected.push(clip.id.clone());
                this.replace_authored_motion(clip)?;
            }
            if let Some(topology) = changes.topology {
                this.install_mesh_topology(topology)?;
            }
            control.check()?;
            Ok(SceneContentOutcome {
                affected: changes.domain.affected,
                report: changes.report,
                work: changes.cost,
            })
        })
    }

    fn update_base_vertices(
        &mut self,
        id: &str,
        updates: impl ExactSizeIterator<Item = VertexContentPatch>,
        limits: Option<ConversionLimits>,
        control: &ConversionControl,
    ) -> Result<ConversionWork, Status> {
        control.check()?;
        self.authoring_unlocked(id)?;
        let old = self
            .mesh(id)
            .ok_or_else(|| Status::error("MISSING_MESH", id))?;
        let count = old.vertex_ids.len();
        if old.base_positions.len() != count || old.uvs.len() != count {
            return Err(Status::error(
                "INVALID_LENGTH",
                "Vertex IDs, positions and UVs must match",
            ));
        }

        let mut work = ConversionWork::default();
        if let Some(limits) = limits {
            let payload =
                cost::scene_payload(&self.content.model(), &HashSet::from([id.to_owned()]));
            // Include the stable-ID index and the resolved updates/displacements.
            let payload = payload
                .saturating_add(count.saturating_mul(32))
                .saturating_add(updates.len().saturating_mul(96));
            work = limits.check_conversion(0, payload)?;
        }

        let slots: HashMap<_, _> = old
            .vertex_ids
            .iter()
            .copied()
            .enumerate()
            .map(|(slot, id)| (id, slot))
            .collect();
        if slots.len() != count {
            return Err(Status::error("DUPLICATE_VERTEX", id));
        }
        let mut seen = HashSet::new();
        let mut patches = Vec::new();
        let mut displacements = HashMap::new();
        let frames = old.sequence.as_ref();
        let linked_positions = old.skinning.is_some() || frames.is_some();
        for (i, mut patch) in updates.enumerate() {
            if i % 256 == 0 {
                control.checkpoint()?;
            }
            if !seen.insert(patch.vertex_id) {
                let code = if limits.is_some() {
                    "DUPLICATE_SELECTION"
                } else {
                    "DUPLICATE_VERTEX"
                };
                return Err(Status::error(code, patch.vertex_id.to_string()));
            }
            if patch
                .position
                .into_iter()
                .chain(patch.uv)
                .any(|v| !v.x.is_finite() || !v.y.is_finite())
            {
                return Err(Status::error("INVALID_POSITION", id));
            }
            let &slot = slots
                .get(&patch.vertex_id)
                .ok_or_else(|| Status::error("MISSING_VERTEX", patch.vertex_id.to_string()))?;
            let previous = old.base_positions[slot];
            patch.position = patch.position.filter(|p| *p != previous);
            patch.uv = patch.uv.filter(|uv| *uv != old.uvs[slot]);
            if let Some(position) = patch.position.filter(|_| linked_positions) {
                let delta = [
                    f64::from(position.x) - f64::from(previous.x),
                    f64::from(position.y) - f64::from(previous.y),
                ];
                displacements.insert(patch.vertex_id, (slot, delta));
            }
            if patch.position.is_some() || patch.uv.is_some() {
                patches.push((slot, patch));
            }
        }
        if patches.is_empty() {
            control.check()?;
            return Ok(work);
        }

        if let Some(limits) = limits {
            if !displacements.is_empty() && old.skinning.is_some() {
                // Include the temporary bone records, tree and world matrices
                // needed when this candidate's bind cache is cold.
                use crate::skeleton::{Bone, BoneWorld};
                let per_bone =
                    size_of::<Bone>() + 2 * size_of::<BoneWorld>() + 16 * size_of::<usize>();
                let payload =
                    self.content
                        .bones
                        .ordered()
                        .fold(work.payload_bytes, |bytes, record| {
                            let bone = &record.bone;
                            bytes
                                .saturating_add(per_bone)
                                .saturating_add(bone.id.len())
                                .saturating_add(bone.name.len())
                                .saturating_add(bone.parent_id.as_ref().map_or(0, String::len))
                        });
                work = limits.check_conversion(0, payload)?;
            }
        }
        let mut sequence = None;
        if let Some(source) = frames.filter(|_| !displacements.is_empty()) {
            let explicit = source
                .frames
                .iter()
                .filter(|f| f.positions.is_some())
                .count();
            if explicit != 0 {
                if let Some(limits) = limits {
                    work = limits.check_conversion(explicit, work.payload_bytes)?;
                }
                control.checkpoint()?;
                let mut updated = source.clone();
                for positions in updated
                    .frames
                    .iter_mut()
                    .filter_map(|f| f.positions.as_mut())
                {
                    if positions.len() != count {
                        return Err(Status::error(
                            "INVALID_LENGTH",
                            "Sequence frame does not match mesh vertex count",
                        ));
                    }
                    for (i, &(slot, delta)) in displacements.values().enumerate() {
                        if i % 256 == 0 {
                            control.checkpoint()?;
                        }
                        translate(&mut positions[slot], delta);
                    }
                }
                sequence = Some(updated);
            }
        }

        control.check()?;
        let mut mesh = old.clone();
        if let Some(skinning) = mesh.skinning.as_mut().filter(|_| !displacements.is_empty()) {
            let worlds = self.bone_bind_worlds()?;
            for (i, vertex) in Arc::make_mut(skinning).vertices.iter_mut().enumerate() {
                if i % 256 == 0 {
                    control.checkpoint()?;
                }
                let Some(&(_, delta)) = displacements.get(&vertex.vertex_id) else {
                    continue;
                };
                for influence in vertex.influences.iter_mut().filter(|i| i.bind.weight != 0.) {
                    let world = worlds
                        .get(&influence.bind.bone_id)
                        .ok_or_else(|| Status::error("MISSING_BONE", &influence.bind.bone_id))?;
                    let local = world
                        .inverse_vector(old.skinning.as_ref().unwrap().model_delta(delta))
                        .ok_or_else(|| Status::error("SINGULAR_BIND_BASIS", id))?;
                    translate(&mut influence.bind.local, local);
                }
            }
        }
        for (slot, patch) in patches {
            if let Some(position) = patch.position {
                mesh.base_positions[slot] = position;
            }
            if let Some(uv) = patch.uv {
                mesh.uvs[slot] = uv;
            }
        }
        control.check()?;
        if sequence.is_some() {
            mesh.sequence = sequence;
        }
        self.replace_mesh(mesh)?;
        control.check()?;
        Ok(work)
    }
}

fn translate(point: &mut Vec2, [x, y]: [f64; 2]) {
    point.x = (f64::from(point.x) + x) as f32;
    point.y = (f64::from(point.y) + y) as f32;
}

impl DocumentBuilder {
    pub fn patch_scene_content(
        &mut self,
        owner: &str,
        target: &SceneContentTarget,
        expected: SceneContentValue,
        value: SceneContentValue,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<SceneContentOutcome, Status> {
        self.write(|this| {
            let model = this.content.model();
            if model.scene_content_value(owner, target)? != expected {
                return Err(Status::error("STALE_FIELD", owner));
            }
            let edit = model.scene_content_patch(owner, target, value)?;
            this.edit_scene_content(edit, limits, control)
        })
    }
}
