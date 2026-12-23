//! The same influence editor operates on fixed row-major lattice point IDs.
use super::*;
use std::sync::Arc;
use zipzi_core::{
    evaluation::{warp_binding_pose, MeshParentSpace},
    WarpSkinning,
};

impl Commands<'_> {
    pub(in crate::authoring::commands) fn check_weight_grid(
        &self,
        id: &str,
        grid: Option<[u32; 2]>,
    ) -> Result<(), Status> {
        let current = self
            .builder
            .transform(id)
            .and_then(|t| t.warp())
            .map(|w| [w.rows, w.columns]);
        if current != grid {
            return Err(Status::error("INCOMPATIBLE_WARP_LAYOUT", id));
        }
        Ok(())
    }

    /// Replace weights without changing the Warp rest lattice. None detaches the binding.
    pub fn set_geometry_weights(
        &mut self,
        id: &str,
        weights: Option<MeshSkinning>,
        warp_grid: Option<[u32; 2]>,
    ) -> Result<(), Status> {
        self.run(|this| {
            if weights.is_some() || warp_grid.is_some() {
                this.check_weight_grid(id, warp_grid)?;
            }
            if this.builder.transform(id).is_none() {
                return this.set_mesh_skinning(id, weights);
            }
            this.unlocked(id)?;
            let mut t = this.builder.transform(id).unwrap().clone();
            if t.warp().is_none() {
                return Err(Status::error("NOT_WARP", id));
            }
            if let Some(weights) = weights {
                let s = t
                    .warp_skinning
                    .as_mut()
                    .ok_or_else(|| Status::error("MISSING_SKINNING", id))?;
                Arc::make_mut(s).binding = weights;
            } else {
                t.warp_skinning = None;
            }
            this.replace_transform(t)
        })
    }

    pub fn edit_warp_binding(
        &mut self,
        id: &str,
        edit: MeshBindingEdit,
        values: &PreviewValues,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        self.run(|this| {
            this.unlocked(id)?;
            let doc = this.read_document()?;
            let mut t = doc
                .transform(id)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_TRANSFORM", id))?;
            let w = t.warp().ok_or_else(|| Status::error("NOT_WARP", id))?;
            if t.part_id.is_none()
                || matches!(t.parent_id, Some(zipzi_core::SpaceParentId::Bone(_)))
            {
                return Err(Status::error(
                    "INVALID_WARP_SKINNING",
                    "Choose a Warp in a Part with a deformer or model parent",
                ));
            }
            let old = t.warp_skinning.as_deref();
            let n = w.points.len();
            let mut budget = limits.max_workspace_bytes;
            charge_binding(&mut budget, n.saturating_mul(160))?;
            control.check()?;
            let prior = || old.ok_or_else(|| Status::error("MISSING_SKINNING", id));
            let mut selected = None;
            let names = match &edit {
                MeshBindingEdit::Bind { bones } | MeshBindingEdit::BindChain { bones, .. } => {
                    bones.clone()
                }
                MeshBindingEdit::Update | MeshBindingEdit::Auto { .. } => {
                    if let MeshBindingEdit::Auto {
                        vertices: Some(ids),
                    } = &edit
                    {
                        if ids.iter().any(|i| *i == 0 || *i as usize > n) {
                            return Err(Status::error("MISSING_VERTEX", id));
                        }
                        selected = Some(ids.iter().copied().collect::<HashSet<_>>());
                    }
                    let refs = prior()?.binding.referenced_bones();
                    doc.bone_order()
                        .iter()
                        .filter(|b| refs.contains_key(b.as_str()))
                        .cloned()
                        .collect()
                }
                MeshBindingEdit::Prune {
                    vertices,
                    max_influences,
                    threshold,
                    restrict_to_bones,
                } => {
                    let skin = prune::clean(
                        &doc,
                        id,
                        &prior()?.binding,
                        vertices.as_deref(),
                        *max_influences,
                        *threshold,
                        restrict_to_bones.as_deref(),
                        &mut budget,
                        control,
                    )?;
                    return this.set_geometry_weights(id, Some(skin), Some([w.rows, w.columns]));
                }
                _ => return Err(Status::error("UNSUPPORTED_WARP_WEIGHT_EDIT", id)),
            };
            if names.is_empty() || names.iter().collect::<HashSet<_>>().len() != names.len() {
                return Err(Status::error("INVALID_BIND_BONE", id));
            }
            charge_binding(
                &mut budget,
                n.saturating_mul(names.len()).saturating_mul(16),
            )?;
            if let Some(skin) = old {
                charge_existing_influences(&skin.binding, &mut budget, control)?;
            }
            let update = matches!(edit, MeshBindingEdit::Update);
            let pose = warp_binding_pose(&doc, id, values)?;
            let mut points = pose.skinned;
            let worlds = pose.worlds;
            let reference = if old.is_some() && !update {
                prior()?.binding.reference
            } else if t.parent_id.is_some() {
                Some(MeshParentSpace::new(&doc, t.parent(), values)?.skin_reference(id)?)
            } else {
                None
            };
            if let Some(f) = reference {
                BoneWorld::skin_reference(f).apply_points(&mut points);
            }
            let rig = doc
                .prepared_rig()
                .map_err(Clone::clone)?
                .ok_or_else(|| Status::error("MISSING_RIG", id))?;
            let mut bones = Vec::new();
            for key in &names {
                let b = doc
                    .bone(key)
                    .ok_or_else(|| Status::error("INVALID_BIND_BONE", key))?;
                let slot = rig.bone_tree().indices()[key];
                let world = worlds[slot];
                bones.push(Bone {
                    id: key,
                    world,
                    bind: rig.bind_worlds()[slot],
                    tip: world.point([b.length.into(), 0.]),
                });
            }
            let weights = if let MeshBindingEdit::BindChain {
                sigma,
                root_anchor_radius,
                ..
            } = edit
            {
                if bones
                    .windows(2)
                    .any(|p| doc.bone(p[1].id).unwrap().parent_id.as_deref() != Some(p[0].id))
                {
                    return Err(Status::error("INVALID_BIND_BONE", id));
                }
                Some(chain_weights(
                    &bones,
                    &points,
                    sigma,
                    root_anchor_radius,
                    control,
                )?)
            } else if old.is_none() || matches!(edit, MeshBindingEdit::Auto { .. }) {
                let ids = (1..=n as u32).collect::<Vec<_>>();
                let triangles = w.lattice_triangles();
                let segments = bones
                    .iter()
                    .map(|b| (b.world.origin, b.tip))
                    .collect::<Vec<_>>();
                charge_binding(
                    &mut budget,
                    IslandWeightPlan::topology_workspace_bytes(n, triangles.len()),
                )?;
                let plan = IslandWeightPlan::new(&ids, &triangles, None, || control.check())?;
                charge_binding(&mut budget, plan.weight_workspace_bytes(bones.len()))?;
                Some(plan.solve(&points, &segments, || control.check())?)
            } else {
                None
            };
            let columns = bones.iter().enumerate().map(|(i, b)| (b.id, i)).collect();
            let mut skin = old.cloned().unwrap_or_else(|| WarpSkinning {
                rows: w.rows,
                columns: w.columns,
                setup: w.points.clone(),
                binding: MeshSkinning {
                    reference,
                    vertices: (1..=n as u32)
                        .map(|vertex_id| MeshSkinVertex {
                            vertex_id,
                            influences: vec![],
                        })
                        .collect(),
                },
            });
            skin.binding.reference = reference;
            if update {
                skin.setup.clone_from(&w.points);
            }
            for (i, v) in skin.binding.vertices.iter_mut().enumerate() {
                control.check()?;
                if selected.as_ref().is_some_and(|s| !s.contains(&v.vertex_id)) {
                    continue;
                }
                let local = pose.local[i];
                let base = skin.setup[i];
                let delta = [
                    local.x as f64 - base.x as f64,
                    local.y as f64 - base.y as f64,
                ];
                let delta = reference.map_or(delta, |f| BoneWorld::skin_reference(f).vector(delta));
                record_vertex(
                    v,
                    &bones,
                    &columns,
                    points[i],
                    delta,
                    update,
                    AddBindPoints::All,
                    weights.as_ref().map(|a| a[i].as_slice()),
                    None,
                    &mut budget,
                )?;
            }
            t.warp_skinning = Some(Arc::new(skin));
            this.replace_transform(t)
        })
    }
}
