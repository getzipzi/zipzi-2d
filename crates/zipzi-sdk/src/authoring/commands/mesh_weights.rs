use super::*;
mod prune;
mod spatial;
mod warp;
use crate::manual_mesh_transfer::UvSampler;
use spatial::{chain_weights, WeightTransfer};
use zipzi_contract::kernel_commands::{MeshBindTarget, MeshBindingEdit};
use zipzi_core::{
    document::{DeletionTolerance, ReparentContext, ReparentEdit, ReparentStrategy, SceneEdit},
    evaluation::{authoring_mesh_positions, mesh_binding_pose, EvaluationModel},
    skeleton::{weights::*, BoneWorld, MeshSkinInfluence, MeshSkinVertex, MeshSkinning},
    PreviewValues, VertexId,
};

struct Bone<'a> {
    id: &'a str,
    world: BoneWorld,
    bind: BoneWorld,
    tip: [f64; 2],
}

#[derive(Clone, Copy, PartialEq)]
enum AddBindPoints {
    All,
    PositiveWeights,
    None,
}

impl Commands<'_> {
    /// Bind stable mesh IDs to existing bones without changing drawing relations.
    pub fn bind_meshes(
        &mut self,
        meshes: Vec<String>,
        target: MeshBindTarget,
        parameter_values: PreviewValues,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        self.run(|this| {
            if meshes.is_empty() {
                return Err(Status::error("MISSING_MESH", "Select at least one mesh"));
            }
            if meshes.iter().collect::<HashSet<_>>().len() != meshes.len() {
                return Err(Status::error("DUPLICATE_SOURCE", "Select each mesh once"));
            }
            let doc = this.read_document()?;
            for (id, value) in &parameter_values {
                let parameter = doc
                    .parameter(id)
                    .ok_or_else(|| Status::error("MISSING_PARAMETER", id))?;
                if !(parameter.minimum..=parameter.maximum).contains(value) {
                    return Err(Status::error("INVALID_EDIT_PARAMETER", id));
                }
            }
            let edit = match target {
                MeshBindTarget::Rigid { bone } => {
                    doc.bone(&bone)
                        .ok_or_else(|| Status::error("INVALID_BIND_BONE", &bone))?;
                    for id in &meshes {
                        doc.mesh(id)
                            .ok_or_else(|| Status::error("MISSING_MESH", id))?;
                    }
                    return this.reparent_binding_geometry(
                        meshes,
                        bone,
                        parameter_values,
                        limits,
                        control,
                    );
                }
                MeshBindTarget::Weighted { bones } => MeshBindingEdit::Bind { bones },
                MeshBindTarget::WeightedChain {
                    bones,
                    sigma,
                    root_anchor_radius,
                } => MeshBindingEdit::BindChain {
                    bones,
                    sigma,
                    root_anchor_radius,
                },
            };
            for id in meshes {
                this.edit_mesh_binding(&id, edit.clone(), &parameter_values, limits, control)?;
            }
            Ok(())
        })
    }

    fn reparent_binding_geometry(
        &mut self,
        sources: Vec<String>,
        parent_id: String,
        mut values: PreviewValues,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        let doc = self.read_document()?;
        for id in doc.parameter_order() {
            values
                .entry(id.clone())
                .or_insert_with(|| doc.parameter(id).unwrap().default_value);
        }
        let tolerance = DeletionTolerance::default();
        let edit = ReparentEdit {
            sources,
            parent_id,
            strategy: ReparentStrategy::PreserveEditState,
            placement: None,
            tolerance: tolerance.absolute,
            relative_tolerance: tolerance.relative,
            context: Some(ReparentContext {
                parameter_values: values,
                ..Default::default()
            }),
        };
        self.edit_scene(SceneEdit::Reparent { edit }, limits, control)?;
        Ok(())
    }

    /// Reweight one bone on explicitly named vertices. Inputs are absolute
    /// fractions in [0,1]. A no-op stroke leaves a sparse layout untouched.
    pub fn adjust_mesh_weights(
        &mut self,
        mesh: &str,
        bone: &str,
        updates: &[(VertexId, f32)],
    ) -> Result<(), Status> {
        self.run(|this| {
            this.unlocked(mesh)?;
            let doc = this.read_document()?;

            doc.bone(bone)
                .ok_or_else(|| Status::error("INVALID_BIND_BONE", bone))?;
            let original = doc
                .geometry_skinning(mesh)
                .ok_or_else(|| Status::error("MISSING_SKINNING", mesh))?;
            if updates.is_empty() {
                return Ok(());
            }
            let slots: HashMap<_, _> = original
                .vertices
                .iter()
                .enumerate()
                .map(|(i, v)| (v.vertex_id, i))
                .collect();
            let mut seen = HashSet::new();
            let mut edits = Vec::new();
            for &(id, target) in updates {
                if !target.is_finite() || !(0. ..=1.).contains(&target) {
                    return Err(Status::error(
                        "INVALID_BONE_WEIGHT",
                        "Expected a finite fraction in [0,1]",
                    ));
                }
                if !seen.insert(id) {
                    return Err(Status::error("DUPLICATE_VERTEX", id.to_string()));
                }
                let &i = slots
                    .get(&id)
                    .ok_or_else(|| Status::error("MISSING_VERTEX", id.to_string()))?;
                if bone_weight(&original.vertices[i], bone) != target {
                    edits.push((i, target));
                }
            }
            if edits.is_empty() {
                return Ok(());
            }
            let mut skin = original.clone();
            if !original.references_bone(bone) {
                bind_unbound_bone(&mut skin, bone, this.builder.bone_bind_worlds()?)?;
            }
            let mut changed = false;
            for (slot, target) in edits {
                let before = bone_weight(&skin.vertices[slot], bone);
                assign_weight(&mut skin.vertices[slot], bone, target)?;
                changed |= bone_weight(&skin.vertices[slot], bone) != before;
            }
            if changed {
                this.set_geometry_weights(
                    mesh,
                    Some(skin),
                    doc.transform(mesh)
                        .and_then(|t| t.warp())
                        .map(|w| [w.rows, w.columns]),
                )?;
            }
            Ok(())
        })
    }

    /// Bind, rebind, or run Auto in the current candidate's parameter-defined
    /// modeling pose. Rigid-parent preservation belongs to the same Draft.
    pub fn edit_mesh_binding(
        &mut self,
        id: &str,
        edit: MeshBindingEdit,
        values: &PreviewValues,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        self.run(|this| {
            this.unlocked(id)?;
            let source = this.read_document()?;
            if source.transform(id).is_some() {
                return this.edit_warp_binding(id, edit, values, limits, control);
            }
            let mesh = source
                .mesh(id)
                .ok_or_else(|| Status::error("MISSING_MESH", id))?;
            control.check()?;
            let mut budget = limits.max_workspace_bytes;
            let n = mesh.vertex_ids.len();
            charge_binding(
                &mut budget,
                n.saturating_mul(72 + size_of::<MeshSkinVertex>()),
            )?;
            let first = mesh.skinning.is_none();
            if let MeshBindingEdit::Prune {
                vertices,
                max_influences,
                threshold,
                restrict_to_bones,
            } = &edit
            {
                let skin = prune::clean(
                    &source,
                    id,
                    mesh.skinning
                        .as_deref()
                        .ok_or_else(|| Status::error("MISSING_SKINNING", id))?,
                    vertices.as_deref(),
                    *max_influences,
                    *threshold,
                    restrict_to_bones.as_deref(),
                    &mut budget,
                    control,
                )?;
                if mesh.skinning.as_deref() != Some(&skin) {
                    this.set_mesh_skinning(id, Some(skin))?;
                }
                return Ok(());
            }
            let transfer = if let MeshBindingEdit::TransferWeights { source_mesh, .. } = &edit {
                if source_mesh == id {
                    return Err(Status::error(
                        "INVALID_WEIGHT_SOURCE",
                        "Choose a different source mesh",
                    ));
                }
                let other = source
                    .mesh(source_mesh)
                    .ok_or_else(|| Status::error("MISSING_MESH", source_mesh))?;
                let skin = other
                    .skinning
                    .as_deref()
                    .ok_or_else(|| Status::error("MISSING_SKINNING", source_mesh))?;
                charge_binding(
                    &mut budget,
                    other
                        .vertex_ids
                        .len()
                        .saturating_mul(72)
                        .saturating_add(other.triangles.len().saturating_mul(160)),
                )?;
                Some((other, skin))
            } else {
                None
            };
            let ids: Vec<&str> = match &edit {
                MeshBindingEdit::Bind { bones }
                | MeshBindingEdit::BindChain { bones, .. }
                | MeshBindingEdit::AutoIslands { bones, .. } => {
                    bones.iter().map(String::as_str).collect()
                }
                MeshBindingEdit::TransferWeights { .. } => {
                    let referenced = transfer.unwrap().1.referenced_bones();
                    source
                        .bone_order()
                        .iter()
                        .map(String::as_str)
                        .filter(|id| referenced.contains_key(id))
                        .collect()
                }
                _ => {
                    let skin = mesh
                        .skinning
                        .as_deref()
                        .ok_or_else(|| Status::error("MISSING_SKINNING", id))?;
                    let referenced = skin.referenced_bones();
                    source
                        .bone_order()
                        .iter()
                        .map(String::as_str)
                        .filter(|b| referenced.contains_key(b))
                        .collect()
                }
            };
            if ids.is_empty() || ids.iter().collect::<HashSet<_>>().len() != ids.len() {
                return Err(Status::error(
                    "INVALID_BIND_BONE",
                    "Expected at least one bone, without duplicates",
                ));
            }
            let auto = first
                || matches!(
                    edit,
                    MeshBindingEdit::Auto { .. } | MeshBindingEdit::AutoIslands { .. }
                );
            if transfer.is_some() {
                charge_binding(&mut budget, ids.len().saturating_mul(64))?;
            } else if matches!(edit, MeshBindingEdit::BindChain { .. }) {
                charge_binding(
                    &mut budget,
                    n.saturating_mul(ids.len())
                        .saturating_mul(12)
                        .saturating_add(mesh.triangles.len().saturating_mul(48)),
                )?;
            }
            // The first write to SharedVec copies every existing influence and bone ID,
            // including vertices outside an Auto selection.
            if let Some(skin) = &mesh.skinning {
                charge_existing_influences(skin, &mut budget, control)?;
            }
            let slots: HashMap<_, _> = mesh
                .vertex_ids
                .iter()
                .enumerate()
                .map(|(i, &v)| (v, i))
                .collect();
            let selected = match &edit {
                MeshBindingEdit::Auto {
                    vertices: Some(vertices),
                }
                | MeshBindingEdit::TransferWeights {
                    vertices: Some(vertices),
                    ..
                } => {
                    for v in vertices {
                        if !slots.contains_key(v) {
                            return Err(Status::error("MISSING_VERTEX", v.to_string()));
                        }
                    }
                    Some(vertices.iter().copied().collect::<HashSet<_>>())
                }
                _ => None,
            };
            let update = matches!(edit, MeshBindingEdit::Update);
            let packed = source
                .slot_member(id)
                .is_some_and(|(_, m)| source.member_has_animated_positions(m));
            let extend = if packed && update {
                AddBindPoints::None
            } else if matches!(edit, MeshBindingEdit::Auto { .. }) {
                AddBindPoints::PositiveWeights
            } else {
                // Explicitly chosen bones need a bind point even at zero weight:
                // subsequent painting must retain the captured modeling pose.
                AddBindPoints::All
            };
            let (displayed, worlds) = mesh_binding_pose(&source, id, values)?;
            let rig = source
                .prepared_rig()
                .map_err(Clone::clone)?
                .ok_or_else(|| Status::error("MISSING_RIG", id))?;
            let deformer = matches!(
                mesh.parent_id,
                Some(zipzi_core::SpaceParentId::Transform(_))
            );
            let reference = if deformer && (first || update) {
                Some(
                    zipzi_core::evaluation::MeshParentSpace::new(&source, mesh.parent(), values)?
                        .skin_reference(id)?,
                )
            } else {
                mesh.skinning.as_ref().and_then(|s| s.reference)
            };
            let projected;
            let points = if let Some(frame) = reference {
                let mut local = authoring_mesh_positions(&source, id, values)?;
                if !first {
                    let index = source
                        .mesh_order()
                        .iter()
                        .position(|key| key == id)
                        .unwrap();
                    rig.evaluate_mesh_geometry(index, mesh, &worlds, &mut local, None)?;
                }
                BoneWorld::skin_reference(frame).apply_points(&mut local);
                projected = local;
                &projected
            } else {
                &displayed
            };
            let poses: HashMap<_, _> = source
                .bone_order()
                .iter()
                .map(String::as_str)
                .zip(worlds.into_iter().zip(rig.bind_worlds()))
                .collect();
            let mut bones = Vec::with_capacity(ids.len());
            for bone_id in ids {
                let record = source
                    .bone_record(bone_id)
                    .ok_or_else(|| Status::error("INVALID_BIND_BONE", bone_id))?;
                let (world, bind) = poses[bone_id];
                bones.push(Bone {
                    id: bone_id,
                    world,
                    bind: *bind,
                    tip: world.point([f64::from(record.bone.length), 0.]),
                });
            }
            let weights = if let MeshBindingEdit::BindChain {
                sigma,
                root_anchor_radius,
                ..
            } = edit
            {
                if bones.windows(2).any(|pair| {
                    source.bone(pair[1].id).unwrap().parent_id.as_deref() != Some(pair[0].id)
                }) {
                    return Err(Status::error(
                        "INVALID_BIND_BONE",
                        "Choose consecutive bones ordered from parent to child",
                    ));
                }
                Some(chain_weights(
                    &bones,
                    points,
                    sigma,
                    root_anchor_radius,
                    control,
                )?)
            } else if auto && transfer.is_none() {
                let segments: Vec<_> = bones.iter().map(|b| (b.world.origin, b.tip)).collect();
                let islands = match &edit {
                    MeshBindingEdit::AutoIslands { seeds, .. } => Some(seeds.as_slice()),
                    _ => None,
                };
                charge_binding(
                    &mut budget,
                    IslandWeightPlan::topology_workspace_bytes(n, mesh.triangles.len()),
                )?;
                let plan =
                    IslandWeightPlan::new(&mesh.vertex_ids, &mesh.triangles, islands, || {
                        control.check()
                    })?;
                if first && !plan.covers_all_islands() {
                    return Err(Status::error(
                        "UNBOUND_MESH_ISLAND",
                        "Select every island for the first binding",
                    ));
                }
                charge_binding(&mut budget, plan.weight_workspace_bytes(bones.len()))?;
                Some(plan.solve(points, &segments, || control.check())?)
            } else {
                None
            };
            let transfer = transfer
                .map(|(other, skin)| -> Result<_, Status> {
                    let (points, _) = mesh_binding_pose(&source, &other.id, values)?;
                    let authored = authoring_mesh_positions(&source, &other.id, values)?;
                    Ok(WeightTransfer::new(other, skin, &points, authored))
                })
                .transpose()?;
            if first && !deformer && mesh.parent_id.is_some() {
                this.reparent_binding_geometry(
                    vec![id.to_owned()],
                    String::new(),
                    values.clone(),
                    limits,
                    control,
                )?;
            }
            let candidate = this.read_document()?;
            let mesh = candidate
                .mesh(id)
                .ok_or_else(|| Status::error("MISSING_MESH", id))?;
            let authored = authoring_mesh_positions(&candidate, id, values)?;
            let mut skin = mesh
                .skinning
                .as_deref()
                .cloned()
                .unwrap_or_else(|| MeshSkinning {
                    reference: None,
                    vertices: mesh
                        .vertex_ids
                        .iter()
                        .map(|&vertex_id| MeshSkinVertex {
                            vertex_id,
                            influences: vec![],
                        })
                        .collect(),
                });
            skin.reference = reference;
            let transfer_locals = transfer
                .as_ref()
                .is_some_and(|t| t.same_reference(reference));
            let columns: HashMap<_, _> = bones.iter().enumerate().map(|(i, b)| (b.id, i)).collect();
            let mut transferred = false;
            for v in skin.vertices.iter_mut() {
                control.check()?;
                let i = slots[&v.vertex_id];
                if weights.as_ref().is_some_and(|rows| rows[i].is_empty()) {
                    continue;
                }
                if selected
                    .as_ref()
                    .is_some_and(|ids| !ids.contains(&v.vertex_id))
                {
                    if first {
                        return Err(Status::error(
                            "OUTSIDE_WEIGHT_TRANSFER_DOMAIN",
                            "An unbound target needs a sample for every vertex",
                        ));
                    }
                    continue;
                }
                let delta = [
                    f64::from(authored[i].x) - f64::from(mesh.base_positions[i].x),
                    f64::from(authored[i].y) - f64::from(mesh.base_positions[i].y),
                ];
                let delta = reference.map_or(delta, |f| BoneWorld::skin_reference(f).vector(delta));
                let sample = if let Some(transfer) = &transfer {
                    match transfer.sample(displayed[i], delta, &bones, &columns)? {
                        Some(sample) => {
                            transferred = true;
                            Some(sample)
                        }
                        None if first || selected.is_some() => {
                            return Err(Status::error(
                                "OUTSIDE_WEIGHT_TRANSFER_DOMAIN",
                                format!(
                                    "Target vertex {} is outside the source binding",
                                    v.vertex_id
                                ),
                            ));
                        }
                        None => continue,
                    }
                } else {
                    None
                };
                record_vertex(
                    v,
                    &bones,
                    &columns,
                    points[i],
                    delta,
                    update,
                    extend,
                    sample
                        .as_ref()
                        .map(|s| s.weights.as_slice())
                        .or_else(|| weights.as_ref().map(|w| w[i].as_slice())),
                    sample
                        .as_ref()
                        .filter(|_| transfer_locals)
                        .map(|s| s.locals.as_slice()),
                    &mut budget,
                )?;
            }
            if transfer.is_some() && !transferred {
                return Err(Status::error(
                    "OUTSIDE_WEIGHT_TRANSFER_DOMAIN",
                    "No target vertices overlap the source mesh",
                ));
            }
            if mesh.skinning.as_deref() != Some(&skin) {
                this.set_mesh_skinning(id, Some(skin))?;
            }
            Ok(())
        })
    }
}

fn charge_existing_influences(
    skin: &MeshSkinning,
    budget: &mut usize,
    control: &ConversionControl,
) -> Result<(), Status> {
    for vertex in &skin.vertices {
        control.check()?;
        charge_binding(
            budget,
            vertex
                .influences
                .len()
                .saturating_mul(size_of::<MeshSkinInfluence>()),
        )?;
        for influence in &vertex.influences {
            charge_binding(budget, influence.bind.bone_id.len())?;
        }
    }
    Ok(())
}

fn charge_binding(remaining: &mut usize, bytes: usize) -> Result<(), Status> {
    *remaining = remaining.checked_sub(bytes).ok_or_else(|| {
        Status::error(
            "AUTHORING_MEMORY_LIMIT",
            "Mesh binding exceeds conversion workspace",
        )
    })?;
    Ok(())
}

fn record_vertex(
    vertex: &mut MeshSkinVertex,
    bones: &[Bone<'_>],
    columns: &HashMap<&str, usize>,
    point: Vec2,
    delta: [f64; 2],
    update: bool,
    extend: AddBindPoints,
    weights: Option<&[f32]>,
    transferred_locals: Option<&[Option<Vec2>]>,
    budget: &mut usize,
) -> Result<(), Status> {
    let mut totals = vec![0.; bones.len()];
    let mut first = vec![None; bones.len()];
    for (i, influence) in vertex.influences.iter_mut().enumerate() {
        if let Some(&b) = columns.get(influence.bind.bone_id.as_str()) {
            first[b].get_or_insert(i);
            totals[b] += influence.bind.weight;
            if let Some(local) = transferred_locals.and_then(|locals| locals[b]) {
                influence.bind.local = local;
            } else if update {
                influence.bind.local = bind_local(&bones[b].world, &bones[b].bind, point, delta)?;
            }
        }
    }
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
    if extend != AddBindPoints::None {
        let needed = |b: usize| extend == AddBindPoints::All || weights.is_some_and(|w| w[b] > 0.);
        // Charge only genuinely absent bones. Existing zero weights and repeated
        // influences retain their IDs and do not require new storage.
        let mut count = 0;
        for (b, (slot, bone)) in first.iter().zip(bones).enumerate() {
            if slot.is_none() && needed(b) {
                charge_binding(budget, size_of::<MeshSkinInfluence>() + bone.id.len())?;
                count += 1;
            }
        }
        vertex.influences.reserve_exact(count);
        let mut next = vertex.influences.len();
        let missing = first
            .iter_mut()
            .zip(bones)
            .enumerate()
            .filter_map(|(b, (slot, bone))| {
                if slot.is_some() || !needed(b) {
                    return None;
                }
                *slot = Some(next);
                next += 1;
                // A later paint stroke can activate a bone whose sampled weight is zero.
                let local = transferred_locals
                    .and_then(|locals| locals[b])
                    .map_or_else(|| bind_local(&bone.world, &bone.bind, point, delta), Ok);
                Some(local.map(|local| (bone.id, local)))
            });
        append_bind_points(vertex, missing)?;
    }
    if let Some(weights) = weights {
        for (i, influence) in vertex.influences.iter_mut().enumerate() {
            influence.bind.weight = columns
                .get(influence.bind.bone_id.as_str())
                .map_or(0., |&b| {
                    weights[b] * proportion(influence.bind.weight, totals[b], first[b] == Some(i))
                });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AuthoringSession, ResourceStore, Snapshot};
    use serde::Deserialize;
    use zipzi_contract::kernel_commands::Command;
    use zipzi_core::state::DocumentState;

    #[derive(Deserialize)]
    struct Case {
        setup: Vec<Command>,
        packed_setup: Vec<Command>,
        paint: Command,
        mesh: String,
        bone: String,
        positions: Vec<Vec2>,
    }

    #[test]
    fn sparse_weights_are_distinct_before_and_after_update() {
        let case: Case =
            serde_json::from_str(include_str!("../../../../../fixtures/sparse-weights.json"))
                .unwrap();
        let state =
            DocumentState::new("00000000-0000-4000-8000-000000000001", Default::default()).unwrap();
        let mut session = AuthoringSession::new(Snapshot::new(state, Default::default()).unwrap());
        let resources = ResourceStore::default();
        let mut draft = session.begin_draft();
        draft
            .batch(draft.source(), |commands| {
                for command in case.setup {
                    commands.execute(
                        command,
                        &resources,
                        Default::default(),
                        &Default::default(),
                    )?;
                }
                Ok(())
            })
            .unwrap();
        session.publish(draft.prepare("fixture").unwrap()).unwrap();
        let before = session.snapshot().content_id();
        let mesh = session.snapshot().document().mesh(&case.mesh).unwrap();
        // The existing skin fits this budget exactly. Both edits need new sparse records.
        let workspace = mesh.vertex_ids.len() * (72 + size_of::<MeshSkinVertex>())
            + mesh
                .skinning
                .as_ref()
                .unwrap()
                .vertices
                .iter()
                .flat_map(|v| &v.influences)
                .map(|i| size_of::<MeshSkinInfluence>() + i.bind.bone_id.len())
                .sum::<usize>();
        for edit in [
            MeshBindingEdit::Bind {
                bones: vec![case.bone.clone()],
            },
            MeshBindingEdit::Update,
        ] {
            let mut draft = session.begin_draft();
            let error = draft
                .batch(draft.source(), |c| {
                    c.edit_mesh_binding(
                        &case.mesh,
                        edit,
                        &Default::default(),
                        ConversionLimits {
                            max_workspace_bytes: workspace,
                            ..Default::default()
                        },
                        &Default::default(),
                    )
                })
                .unwrap_err();
            assert_eq!(error.code, "AUTHORING_MEMORY_LIMIT");
            assert_eq!(session.snapshot().content_id(), before);
        }
        let mut draft = session.begin_draft();
        draft
            .batch(draft.source(), |c| {
                c.execute(
                    case.paint,
                    &resources,
                    Default::default(),
                    &Default::default(),
                )
            })
            .unwrap();
        session.publish(draft.prepare("paint").unwrap()).unwrap();
        let painted = session.snapshot().clone();
        let skin = painted
            .document()
            .mesh(&case.mesh)
            .unwrap()
            .skinning
            .as_ref()
            .unwrap();
        assert_eq!(skin.vertices[0].influences[1].id, 0);
        assert_eq!(skin.vertices[0].influences[1].bind.local, Vec2::default());
        assert_eq!(skin.vertices[1].influences[1].id, 13);
        assert_eq!(skin.vertices[1].influences[1].bind.local, Vec2::new(2., 4.));
        let check_pose = |doc: &DocumentState| {
            let (actual, _) = mesh_binding_pose(doc, &case.mesh, &Default::default()).unwrap();
            assert_eq!(actual.len(), case.positions.len());
            for (p, q) in actual.iter().zip(&case.positions) {
                assert!((p.x - q.x).hypot(p.y - q.y) < 1e-6);
            }
        };
        check_pose(painted.document());
        let mut draft = session.begin_draft();
        draft
            .batch(draft.source(), |c| {
                c.edit_mesh_binding(
                    &case.mesh,
                    MeshBindingEdit::Update,
                    &Default::default(),
                    Default::default(),
                    &Default::default(),
                )
            })
            .unwrap();
        session.publish(draft.prepare("update").unwrap()).unwrap();
        let rebound = session.snapshot();
        check_pose(rebound.document());
        assert_eq!(
            rebound
                .document()
                .mesh(&case.mesh)
                .unwrap()
                .skinning
                .as_ref()
                .unwrap()
                .vertices[0]
                .influences[1]
                .bind
                .local,
            Vec2::new(-3., 0.)
        );
        session.undo(session.version()).unwrap();
        assert_eq!(session.snapshot().content_id(), painted.content_id());
        let mut draft = session.begin_draft();
        let err = draft
            .batch(draft.source(), |c| {
                c.adjust_mesh_weights(&case.mesh, &case.bone, &[(42, 0.6), (3, 0.9)])
            })
            .unwrap_err();
        assert_eq!(err.code, "MISSING_VERTEX");
        assert_eq!(session.snapshot().content_id(), painted.content_id());
        session.undo(session.version()).unwrap();
        let mut draft = session.begin_draft();
        draft
            .batch(draft.source(), |c| {
                for cmd in case.packed_setup {
                    c.execute(cmd, &resources, Default::default(), &Default::default())?;
                }
                Ok(())
            })
            .unwrap();
        session
            .publish(draft.prepare("packed attachment").unwrap())
            .unwrap();
        let mut draft = session.begin_draft();
        draft
            .batch(draft.source(), |c| {
                c.edit_mesh_binding(
                    &case.mesh,
                    MeshBindingEdit::Update,
                    &Default::default(),
                    Default::default(),
                    &Default::default(),
                )
            })
            .unwrap();
        session
            .publish(draft.prepare("update sparse layout").unwrap())
            .unwrap();
        let before = session.snapshot().content_id();
        let mut draft = session.begin_draft();
        let failure = draft
            .batch(draft.source(), |c| {
                c.edit_mesh_binding(
                    &case.mesh,
                    MeshBindingEdit::Auto {
                        vertices: Some(vec![42]),
                    },
                    &Default::default(),
                    Default::default(),
                    &Default::default(),
                )
            })
            .and_then(|_| draft.prepare("auto").map(|_| ()))
            .unwrap_err();
        assert_eq!(failure.code, "ATTACHMENT_INFLUENCE_LAYOUT_IN_USE");
        assert_eq!(before, session.snapshot().content_id());
    }
}
