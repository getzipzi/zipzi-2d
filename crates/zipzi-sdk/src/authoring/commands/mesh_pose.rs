use super::*;
use zipzi_contract::{document::ShapeTarget, kernel_commands::MeshPoseDisplacement};
use zipzi_core::{
    evaluation::{
        self,
        pose_edit::{skin_edit_basis, GlueInverse, MIN_EDIT_GAIN},
        MeshParentSpace,
    },
    state::DocumentState,
    DeltaKeyforms, PreviewValues,
};

/// Verify the explicit write destination in the same parameter pose used for the inverse.
fn shape<'a>(
    doc: &'a DocumentState,
    mesh: &'a Mesh,
    target: &ShapeTarget,
    values: &PreviewValues,
) -> Result<(&'a [Vec2], f32), Status> {
    let ordinary = doc
        .binding_for_mesh(&mesh.id)
        .filter(|b| b.axes.iter().any(|a| !a.parameter_id.is_empty()));
    match target {
        ShapeTarget::Base if ordinary.is_none() => Ok((&mesh.base_positions, 1.)),
        ShapeTarget::Ordinary {
            binding_id,
            samples,
        } => {
            let binding = ordinary
                .filter(|b| b.id == *binding_id)
                .ok_or_else(|| error("MISSING_BINDING", binding_id))?;
            let layout = zipzi_core::function::GridLayout::new(&binding.axes);
            let slot = layout.ordered_slot(samples)?;
            let row = binding
                .columns
                .positions(slot)
                .ok_or_else(|| error("MISSING_FUNCTION_OUTPUT", binding_id))?;
            if !layout
                .coordinates(slot)
                .unwrap()
                .all(|(a, s)| (values[&a.parameter_id] - s.value).abs() < 1e-6)
            {
                return Err(error("POSE_TARGET_MISMATCH", binding_id));
            }
            Ok((row, 1.))
        }
        ShapeTarget::Blend {
            binding_id,
            sample_id,
        } => {
            let resolved = evaluation::resolve_blend_edit_target(
                doc,
                &mesh.id,
                values,
                Some(binding_id),
                None,
            )?;
            let (binding, slot, weight) = resolved
                .filter(|(b, i, _)| {
                    b.id == *binding_id
                        && doc.blend_key_table(&b.key_table_id).unwrap().samples[*i].id
                            == *sample_id
                })
                .ok_or_else(|| error("POSE_TARGET_MISMATCH", sample_id))?;
            let DeltaKeyforms::Mesh(forms) = &binding.keyforms else {
                return Err(error("INVALID_BINDING_TARGET", binding_id));
            };
            Ok((&forms[slot].positions, weight))
        }
        _ => Err(error(
            "POSE_TARGET_MISMATCH",
            "The ordinary binding controls the displayed shape",
        )),
    }
}
impl Commands<'_> {
    pub fn displace_mesh_pose(
        &mut self,
        targets: &[MeshPoseDisplacement],
        pose: &PreviewValues,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        self.run(|this| {
            control.check()?;
            let doc = this.read_document()?;
            let values = evaluation::authoring_parameter_values(&doc, pose)?;
            let mut meshes = HashSet::new();
            let mut requested = Vec::new();
            for t in targets {
                if !meshes.insert(&t.mesh) {
                    return Err(error("DUPLICATE_MESH", &t.mesh));
                }
                this.unlocked(&t.mesh)?;
                if requested
                    .len()
                    .saturating_add(t.updates.len())
                    .saturating_mul(128)
                    > limits.max_workspace_bytes
                {
                    return Err(error(
                        "AUTHORING_MEMORY_LIMIT",
                        "Too many displacement entries",
                    ));
                }
                requested.extend(
                    t.updates
                        .iter()
                        .map(|(id, delta)| ((t.mesh.clone(), *id), *delta)),
                );
            }
            let maximum = requested
                .iter()
                .map(|(_, v)| v.x.hypot(v.y))
                .fold(0., f32::max);
            let operations = evaluation::evaluated_glue_operations(&doc, &values, None)?;
            let solved = GlueInverse::with_budget(&operations, limits.max_workspace_bytes, || {
                control.check()
            })?
            .solve(&requested)?;
            let mut offset = 0;
            for target in targets {
                control.check()?;
                let id = target.mesh.as_str();
                let mesh = doc.mesh(id).ok_or_else(|| error("MISSING_MESH", id))?;
                let (stored, weight) = shape(&doc, mesh, &target.target, &values)?;
                let slots: HashMap<_, _> = mesh
                    .vertex_ids
                    .iter()
                    .enumerate()
                    .map(|(i, id)| (*id, i))
                    .collect();
                let mut local = evaluation::authoring_mesh_positions(&doc, id, &values)?;
                let parent = MeshParentSpace::new(&doc, mesh.parent(), &values)?;
                let skin_vertices = mesh.skinning.as_ref().map(|skin| skin.vertices_by_id());
                let mut bones = HashMap::new();
                if mesh.skinning.is_some() {
                    let (_, posed) = evaluation::mesh_binding_pose(&doc, id, &values)?;
                    let rig = doc
                        .prepared_rig()
                        .map_err(Clone::clone)?
                        .ok_or_else(|| error("MISSING_RIG", id))?;
                    if mesh.parent_id.is_some() {
                        let index = doc.mesh_order().iter().position(|key| key == id).unwrap();
                        rig.evaluate_mesh_geometry(index, mesh, &posed, &mut local, None)?;
                    }
                    for ((bone, bind), world) in
                        doc.bone_order().iter().zip(rig.bind_worlds()).zip(posed)
                    {
                        bones.insert(bone.as_str(), (*bind, world));
                    }
                }
                let mut updates = Vec::with_capacity(target.updates.len());
                for ((vertex, _), delta) in target.updates.iter().zip(&solved[offset..]) {
                    let &i = slots
                        .get(vertex)
                        .ok_or_else(|| error("MISSING_VERTEX", &vertex.to_string()))?;
                    if delta.x == 0. && delta.y == 0. {
                        continue;
                    }
                    if delta.x.hypot(delta.y) / weight > maximum / MIN_EDIT_GAIN as f32 + 0.001 {
                        return Err(error("WEAK_EDIT_INFLUENCE", &vertex.to_string()));
                    }
                    let change = if let Some(vertices) = &skin_vertices {
                        let v = vertices
                            .get(vertex)
                            .ok_or_else(|| error("MISSING_SKIN_VERTEX", &vertex.to_string()))?;
                        let delta = if mesh.parent_id.is_some() {
                            let p = parent.displaced_point(local[i], *delta)?;
                            Vec2::new(p.x - local[i].x, p.y - local[i].y)
                        } else {
                            *delta
                        };
                        let basis =
                            skin_edit_basis(v, mesh.skinning.as_ref().unwrap().reference, |id| {
                                bones.get(id).copied()
                            });
                        let [x, y] = basis
                            .and_then(|b| b.authoring_point([delta.x.into(), delta.y.into()]))
                            .ok_or_else(|| error("SINGULAR_SKIN_BASIS", &vertex.to_string()))?;
                        Vec2::new(
                            (x / f64::from(weight)) as f32,
                            (y / f64::from(weight)) as f32,
                        )
                    } else {
                        let p = parent.displaced_point(local[i], *delta)?;
                        Vec2::new((p.x - local[i].x) / weight, (p.y - local[i].y) / weight)
                    };
                    updates.push((
                        *vertex,
                        i,
                        Vec2::new(stored[i].x + change.x, stored[i].y + change.y),
                    ));
                }
                offset += target.updates.len();
                if updates.is_empty() {
                    continue;
                }
                match &target.target {
                    ShapeTarget::Base => this.set_vertex_positions(
                        id,
                        &updates.iter().map(|(v, _, p)| (*v, *p)).collect::<Vec<_>>(),
                    )?,
                    ShapeTarget::Ordinary {
                        binding_id,
                        samples,
                    } => {
                        let mut positions = local.to_vec();
                        for (_, i, p) in updates {
                            positions[i] = p
                        }
                        this.set_mesh_cell(
                            binding_id,
                            zipzi_contract::authoring::MeshCellEdit {
                                samples: samples.clone(),
                                value: zipzi_core::MeshCellValue::Positions { positions },
                            },
                        )?;
                    }
                    ShapeTarget::Blend {
                        binding_id,
                        sample_id,
                    } => {
                        let mut b = doc.blend_binding(binding_id).unwrap().clone();
                        let DeltaKeyforms::Mesh(forms) = &mut b.keyforms else {
                            unreachable!()
                        };
                        let f = forms
                            .iter_mut()
                            .find(|f| f.sample_id == *sample_id)
                            .unwrap();
                        for (_, i, p) in updates {
                            f.positions[i] = p;
                        }
                        this.replace_blend_binding(b)?;
                    }
                }
            }
            control.check()
        })
    }
}
