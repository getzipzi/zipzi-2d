//! Bind points are recorded in each bone's local space. Painting and Auto only
//! change their proportions; Update explicitly captures the displayed pose.
use super::*;
use crate::{CanvasScene, ComponentRef, ModelPoint};
use std::collections::HashSet;
use zipzi_contract::document::{DeletionTolerance, ReparentEdit, ReparentStrategy, SceneEdit};
use zipzi_core::{
    Vec2, VertexId,
    skeleton::{BoneInfluence, BoneWorld, MeshSkinInfluence, MeshSkinVertex, MeshSkinning},
};

pub(crate) enum WeightBindingEdit {
    Bind(Vec<String>),
    Update,
    Auto,
}

struct BindBone {
    id: String,
    world: BoneWorld,
    reference: BoneWorld,
    tip: [f64; 2],
}

impl BindBone {
    fn local(&self, p: ModelPoint, delta: [f64; 2]) -> Result<Vec2> {
        let [x, y] = self
            .world
            .inverse_point([p.x.into(), p.y.into()])
            .ok_or_else(|| anyhow!("Cannot bind to a singular bone transform"))?;
        // Skinning adds the current shape displacement in setup-bone space.
        let [dx, dy] = if delta == [0., 0.] {
            delta
        } else {
            self.reference
                .inverse_vector(delta)
                .ok_or_else(|| anyhow!("Singular setup bone transform"))?
        };
        Ok(Vec2::new((x - dx) as f32, (y - dy) as f32))
    }

    fn distance_squared(&self, point: ModelPoint) -> f64 {
        let [x, y] = self.world.origin;
        let (dx, dy) = (self.tip[0] - x, self.tip[1] - y);
        let (px, py) = (f64::from(point.x) - x, f64::from(point.y) - y);
        let length2 = dx * dx + dy * dy;
        let t = if length2 == 0. {
            0.
        } else {
            ((px * dx + py * dy) / length2).clamp(0., 1.)
        };
        (px - t * dx).powi(2) + (py - t * dy).powi(2)
    }
}

/// Seed from bone segments, then average adjacent vertices across triangle
/// edges. Disconnected islands never contribute to one another's smoothing.
fn automatic_weights(
    mesh: &Mesh,
    points: &[ModelPoint],
    bones: &[BindBone],
    slots: &HashMap<VertexId, usize>,
) -> Vec<Vec<f32>> {
    let mut neighbors = vec![Vec::new(); points.len()];
    for triangle in &mesh.triangles {
        let [a, b, c] = triangle.map(|id| slots[&id]);
        for (a, b) in [(a, b), (b, c), (c, a)] {
            neighbors[a].push(b);
            neighbors[b].push(a);
        }
    }
    let mut length_sum = 0.;
    let mut edge_count = 0;
    for (i, adjacent) in neighbors.iter_mut().enumerate() {
        adjacent.sort_unstable();
        adjacent.dedup();
        for &j in adjacent.iter() {
            length_sum += (f64::from(points[i].x) - f64::from(points[j].x))
                .hypot(f64::from(points[i].y) - f64::from(points[j].y));
            edge_count += 1;
        }
    }
    let radius2 = (0.05 * length_sum / edge_count.max(1) as f64)
        .powi(2)
        .max(1e-20);
    let seeds: Vec<Vec<f64>> = points
        .iter()
        .map(|&p| {
            let mut row: Vec<_> = bones
                .iter()
                .map(|b| 1. / (b.distance_squared(p) + radius2))
                .collect();
            let sum: f64 = row.iter().sum();
            for w in &mut row {
                *w /= sum;
            }
            row
        })
        .collect();
    neighbors
        .iter()
        .enumerate()
        .map(|(i, adjacent)| {
            seeds[i]
                .iter()
                .enumerate()
                .map(|(b, &w)| {
                    if adjacent.is_empty() {
                        return w as f32;
                    }
                    let mean =
                        adjacent.iter().map(|&j| seeds[j][b]).sum::<f64>() / adjacent.len() as f64;
                    (0.85 * w + 0.15 * mean) as f32
                })
                .collect()
        })
        .collect()
}

/// Keep pre-existing influence IDs, order, and duplicate-bone proportions.
fn bind_vertex(
    vertex: &mut MeshSkinVertex,
    bones: &[BindBone],
    slots: &HashMap<&str, usize>,
    p: ModelPoint,
    delta: [f64; 2],
    update: bool,
    weights: Option<&[f32]>,
    extend_layout: bool,
) -> Result<()> {
    let mut first = vec![None; bones.len()];
    let mut total = vec![0.; bones.len()];
    for (index, influence) in vertex.influences.iter_mut().enumerate() {
        let Some(&b) = slots.get(influence.bind.bone_id.as_str()) else {
            continue;
        };
        first[b].get_or_insert(index);
        total[b] += influence.bind.weight;
        if update {
            influence.bind.local = bones[b].local(p, delta)?;
        }
    }
    // Some imported files round each weight independently. A shared bind
    // point reproduces the displayed vertex only if the coefficients sum to one.
    if update {
        let sum: f64 = vertex
            .influences
            .iter()
            .map(|i| f64::from(i.bind.weight))
            .sum();
        if sum > 0. && (sum - 1.).abs() > 1e-6 {
            for i in &mut vertex.influences {
                i.bind.weight = (f64::from(i.bind.weight) / sum) as f32;
            }
        }
    }
    if extend_layout {
        let max_id = vertex.influences.iter().map(|i| i.id).max();
        let mut next_id = max_id.map_or(0, |id| id.wrapping_add(1));
        for (b, bone) in bones.iter().enumerate() {
            if first[b].is_some() {
                continue;
            }
            if max_id.is_some_and(|max| next_id <= max) {
                while vertex.influences.iter().any(|i| i.id == next_id) {
                    next_id = next_id.wrapping_add(1);
                }
            }
            first[b] = Some(vertex.influences.len());
            vertex.influences.push(MeshSkinInfluence {
                id: next_id,
                bind: BoneInfluence {
                    bone_id: bone.id.clone(),
                    local: bone.local(p, delta)?,
                    weight: 0.,
                },
            });
            next_id = next_id.wrapping_add(1);
        }
    }
    if let Some(weights) = weights {
        for (index, influence) in vertex.influences.iter_mut().enumerate() {
            let b = slots[influence.bind.bone_id.as_str()];
            let fraction = if total[b] > 0. {
                influence.bind.weight / total[b]
            } else {
                f32::from(first[b] == Some(index))
            };
            influence.bind.weight = weights[b] * fraction;
        }
    }
    Ok(())
}

impl Document {
    pub(crate) fn edit_weight_bindings(
        &mut self,
        scene: &CanvasScene,
        edit: WeightBindingEdit,
        components: &[ComponentRef],
    ) -> Result<()> {
        self.ensure_authoring_idle()?;
        let [object] = self.context().selections.as_slice() else {
            anyhow::bail!("Select one mesh")
        };
        self.ensure_editable(std::slice::from_ref(object))?;
        let before = self.model();
        let mesh = before
            .mesh(&object.id)
            .ok_or_else(|| anyhow!("Select a mesh"))?;
        let first = mesh.skinning.is_none();
        let bound = mesh
            .skinning
            .as_deref()
            .map(MeshSkinning::referenced_bones)
            .unwrap_or_default();
        let (label, ids) = match &edit {
            WeightBindingEdit::Bind(ids) => ("Bind mesh bones", ids.clone()),
            WeightBindingEdit::Update | WeightBindingEdit::Auto => {
                ensure!(!first, "Bind bones to the mesh first");
                let label = if matches!(edit, WeightBindingEdit::Auto) {
                    "Compute automatic weights"
                } else {
                    "Update mesh bindings"
                };
                (
                    label,
                    before
                        .bone_order()
                        .iter()
                        .filter(|id| bound.contains_key(id.as_str()))
                        .cloned()
                        .collect(),
                )
            }
        };
        ensure!(!ids.is_empty(), "Choose bones to bind");
        let selected: HashSet<_> = components
            .iter()
            .filter(|c| &c.object == object)
            .map(|c| c.id)
            .collect();
        let rig = before
            .prepared_rig()
            .map_err(|e| anyhow!("{}", e.message))?
            .ok_or_else(|| anyhow!("Missing skeleton"))?;
        let setup: HashMap<_, _> = before.bone_order().iter().zip(rig.bind_worlds()).collect();
        let bones = ids
            .into_iter()
            .map(|id| {
                let record = before
                    .bone_record(&id)
                    .filter(|b| b.part_id.as_str() == mesh.part_id)
                    .ok_or_else(|| anyhow!("Choose bones in the mesh’s Part"))?;
                let world = *scene
                    .skeleton
                    .worlds
                    .get(&id)
                    .ok_or_else(|| anyhow!("Missing posed bone"))?;
                Ok(BindBone {
                    world,
                    reference: *setup[&id],
                    tip: world.point([record.bone.length.into(), 0.]),
                    id,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let points: HashMap<_, _> = scene
            .with_original_points(self)?
            .mesh(&mesh.id)
            .ok_or_else(|| anyhow!("Mesh is unavailable in this pose"))?
            .vertices
            .iter()
            .copied()
            .collect();
        let points: Vec<_> = mesh.vertex_ids.iter().map(|id| points[id]).collect();
        let slots: HashMap<_, _> = mesh
            .vertex_ids
            .iter()
            .copied()
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect();
        let auto = first || matches!(edit, WeightBindingEdit::Auto);
        let weights = auto.then(|| automatic_weights(mesh, &points, &bones, &slots));
        let version = self.session.version();
        let mut draft = self.session.begin_draft(label, Some(version))?;
        if first && mesh.parent_id.is_some() {
            // Convert the mesh and its authored shape data in the same Undo step.
            let mut context = self.preservation_context();
            context.parameter_domain.clear();
            let tolerance = DeletionTolerance::default();
            let reparent = ReparentEdit {
                sources: vec![mesh.id.clone()],
                parent_id: String::new(),
                strategy: ReparentStrategy::PreserveEditState,
                placement: None,
                tolerance: tolerance.absolute,
                relative_tolerance: tolerance.relative,
                context: Some(context),
            };
            draft.batch(|c| {
                c.edit_scene(
                    SceneEdit::Reparent { edit: reparent },
                    Default::default(),
                    &Default::default(),
                )
            })?;
        }
        let candidate = draft.candidate_document();
        let mesh = candidate.mesh(&mesh.id).unwrap();
        let authored = zipzi_core::evaluation::authoring_mesh_positions(
            &*candidate,
            &mesh.id,
            scene.parameter_values(),
        )?;
        let mut skin = mesh
            .skinning
            .as_deref()
            .cloned()
            .unwrap_or_else(|| MeshSkinning {
                vertices: mesh
                    .vertex_ids
                    .iter()
                    .map(|&vertex_id| MeshSkinVertex {
                        vertex_id,
                        influences: Vec::new(),
                    })
                    .collect(),
            });
        let bone_slots: HashMap<_, _> = bones
            .iter()
            .enumerate()
            .map(|(i, b)| (b.id.as_str(), i))
            .collect();
        // Update works on imported packed deforms as well. Their animation keys
        // address the existing influence slots, so keep sparse vertices sparse.
        use zipzi_core::evaluation::EvaluationModel;
        let extend_layout = !matches!(edit, WeightBindingEdit::Update)
            || !before
                .slot_member(&mesh.id)
                .is_some_and(|(_, member)| before.member_has_animated_positions(member));
        for v in skin.vertices.iter_mut() {
            if matches!(edit, WeightBindingEdit::Auto)
                && !selected.is_empty()
                && !selected.contains(&v.vertex_id)
            {
                continue;
            }
            let slot = slots[&v.vertex_id];
            let p = points[slot];
            let delta = [
                f64::from(authored[slot].x) - f64::from(mesh.base_positions[slot].x),
                f64::from(authored[slot].y) - f64::from(mesh.base_positions[slot].y),
            ];
            bind_vertex(
                v,
                &bones,
                &bone_slots,
                p,
                delta,
                matches!(edit, WeightBindingEdit::Update),
                weights.as_ref().map(|rows| rows[slot].as_slice()),
                extend_layout,
            )?;
        }
        if mesh.skinning.as_deref() == Some(&skin) {
            return Ok(());
        }
        draft.batch(|c| c.set_mesh_skinning(&mesh.id, Some(skin)))?;
        let receipt = draft.commit_to(&mut self.session)?;
        self.consume_authoring_receipt(&receipt, Some(&before));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rebind_in_a_rotated_pose_keeps_an_active_shape_displacement_once() {
        let bone = BindBone {
            id: "arm".into(),
            world: BoneWorld {
                origin: [12., -9.],
                x_axis: [0., 3.],
                y_axis: [-2., 0.],
            },
            reference: BoneWorld {
                origin: [7., 1.],
                x_axis: [2., 0.],
                y_axis: [0., 4.],
            },
            tip: [12., 21.],
        };
        let p = ModelPoint { x: 20., y: 3. };
        let local = bone.local(p, [6., -8.]).unwrap();
        let shape_delta = bone.reference.inverse_vector([6., -8.]).unwrap();
        assert_eq!(
            bone.world.point([
                f64::from(local.x) + shape_delta[0],
                f64::from(local.y) + shape_delta[1]
            ]),
            [20., 3.]
        );
    }
}
