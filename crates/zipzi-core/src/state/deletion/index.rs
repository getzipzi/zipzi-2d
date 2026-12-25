//! Shared typed source relations. Ownership is traversed forward; dependencies
//! are traversed backward. Scope graphs remain separate from dependency edges.
use super::*;
use crate::BindingAxis;
use zipzi_contract::authoring::ObjectKind;
mod business;
#[derive(Debug, Default)]
pub(crate) struct DeletionIndex {
    pub objects: BTreeSet<DeletionObject>,
    pub folders: BTreeMap<String, Vec<DeletionObject>>,
    pub organization: BTreeMap<String, Vec<DeletionObject>>,
    pub deformation: BTreeMap<String, Vec<DeletionObject>>,
    pub owned: BTreeMap<DeletionObject, Vec<DeletionObject>>,
    pub incoming: BTreeMap<DeletionObject, Vec<DeletionRelation>>,
}
pub(super) struct IndexBuilder {
    pub(super) index: DeletionIndex,
    limit: usize,
    bytes: usize,
}
impl IndexBuilder {
    pub(super) fn new(limit: usize) -> Self {
        // One root allowance for each of the six trees. Other nodes have at
        // least five keys, so charge() can amortize their eleven slots.
        let roots = 6
            * (11 * std::mem::size_of::<(DeletionObject, Vec<DeletionRelation>)>()
                + 12 * std::mem::size_of::<usize>()
                + 64);
        Self {
            index: DeletionIndex::default(),
            limit,
            bytes: roots,
        }
    }
    pub(super) fn finish(
        self,
        control: &ConversionControl,
    ) -> Result<(DeletionIndex, usize), Status> {
        self.checkpoint(control)?;
        Ok((self.index, self.bytes))
    }
    fn checkpoint(&self, control: &ConversionControl) -> Result<(), Status> {
        control.checkpoint()?;
        if self.bytes > self.limit {
            return Err(Status::error(
                "AUTHORING_MEMORY_LIMIT",
                format!("{} deletion index bytes exceed {}", self.bytes, self.limit),
            ));
        }
        Ok(())
    }
    fn charge<K, V>(&mut self, strings: usize) {
        // Non-root B-tree nodes have at least five occupied keys. Three slots
        // and three pointers per insertion cover their eleven slots and twelve
        // edges. Root spare slots are charged separately.
        self.bytes = self.bytes.saturating_add(
            3 * std::mem::size_of::<(K, V)>() + 3 * std::mem::size_of::<usize>() + 8 + strings,
        );
    }
    fn strings(key: &DeletionObject) -> usize {
        key.id.capacity() + key.owner_id.as_ref().map_or(0, String::capacity)
    }
    fn record(&mut self, key: DeletionObject) {
        let strings = Self::strings(&key);
        if self.index.objects.insert(key) {
            self.charge::<DeletionObject, ()>(strings);
        }
    }
    fn group(
        &mut self,
        select: fn(&mut DeletionIndex) -> &mut BTreeMap<String, Vec<DeletionObject>>,
        owner: String,
        child: DeletionObject,
    ) {
        if !select(&mut self.index).contains_key(&owner) {
            self.charge::<String, Vec<DeletionObject>>(
                owner.capacity() + 4 * std::mem::size_of::<DeletionObject>(),
            );
        }
        self.bytes = self
            .bytes
            .saturating_add(Self::strings(&child) + 2 * std::mem::size_of::<DeletionObject>());
        select(&mut self.index)
            .entry(owner)
            .or_default()
            .push(child);
    }

    fn own(&mut self, owner: DeletionObject, child: DeletionObject) {
        self.record(owner.clone());
        self.record(child.clone());
        if !self.index.owned.contains_key(&owner) {
            self.charge::<DeletionObject, Vec<DeletionObject>>(
                Self::strings(&owner) + 4 * std::mem::size_of::<DeletionObject>(),
            );
        }
        self.bytes = self
            .bytes
            .saturating_add(Self::strings(&child) + 2 * std::mem::size_of::<DeletionObject>());
        self.index.owned.entry(owner).or_default().push(child);
    }
    fn edge(&mut self, owner: DeletionObject, field: DeletionField, target: DeletionObject) {
        self.record(owner.clone());
        self.record(target.clone());
        if !self.index.incoming.contains_key(&target) {
            self.charge::<DeletionObject, Vec<DeletionRelation>>(
                Self::strings(&target) + 4 * std::mem::size_of::<DeletionRelation>(),
            );
        }
        self.bytes = self.bytes.saturating_add(
            Self::strings(&owner)
                + Self::strings(&target)
                + 2 * std::mem::size_of::<DeletionRelation>(),
        );
        self.index
            .incoming
            .entry(target.clone())
            .or_default()
            .push(DeletionRelation {
                owner,
                field,
                target,
            });
    }
    fn axes(
        &mut self,
        owner: DeletionObject,
        axes: &[BindingAxis],
        control: &ConversionControl,
    ) -> Result<(), Status> {
        for axis in axes {
            self.checkpoint(control)?;
            let key = object(DeletionKind::Axis, &axis.id);
            self.own(owner.clone(), key.clone());
            if !axis.parameter_id.is_empty() {
                self.edge(
                    key.clone(),
                    DeletionField::ParameterAxis,
                    object(DeletionKind::Parameter, &axis.parameter_id),
                );
            }
            for sample in &axis.samples {
                self.checkpoint(control)?;
                self.own(key.clone(), object(DeletionKind::Sample, &sample.id));
            }
        }
        Ok(())
    }
    fn track(
        &mut self,
        track: &MotionTrack,
        expression: Option<&str>,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        let identity = |kind, id: &str| DeletionObject {
            kind,
            id: id.into(),
            owner_id: expression.map(str::to_owned),
        };
        let owner = identity(
            if expression.is_some() {
                DeletionKind::ExpressionTrack
            } else {
                DeletionKind::MotionTrack
            },
            &track.id,
        );
        use crate::function::PropertyKey as P;
        if let MotionTrackTarget::Property { key } = &track.target {
            let target = match key {
                P::Rotation { deformer, .. }
                | P::DeformerAppearance { deformer, .. }
                | P::WarpPoints { deformer } => Some((
                    DeletionField::MotionDeformer,
                    DeletionKind::Deformer,
                    deformer,
                )),
                P::GlueIntensity { glue } => {
                    Some((DeletionField::MotionGlue, DeletionKind::Glue, glue))
                }
                P::PartOrder { part } => {
                    Some((DeletionField::MotionPart, DeletionKind::Part, part))
                }
                _ => None,
            };
            if let Some((field, kind, id)) = target {
                self.edge(owner.clone(), field, object(kind, id));
            }
        }
        if let MotionTrackTarget::Property {
            key: crate::function::PropertyKey::MeshAppearance { mesh: mesh_id, .. },
        } = &track.target
        {
            self.edge(
                owner.clone(),
                DeletionField::MotionMesh,
                object(DeletionKind::Mesh, mesh_id),
            );
        }
        if let MotionTrackTarget::Property {
            key: crate::function::PropertyKey::PartOpacity { part: part_id },
        } = &track.target
        {
            self.edge(
                owner.clone(),
                if expression.is_some() {
                    DeletionField::ExpressionSourcePart
                } else {
                    DeletionField::MotionPart
                },
                object(DeletionKind::Part, part_id),
            );
        }
        if let MotionTrackTarget::Property {
            key:
                crate::function::PropertyKey::Parameter {
                    parameter: parameter_id,
                },
        } = &track.target
        {
            self.edge(
                owner.clone(),
                if expression.is_some() {
                    DeletionField::ExpressionSourceParameter
                } else {
                    DeletionField::MotionParameter
                },
                object(DeletionKind::Parameter, parameter_id),
            );
        }
        for key in track.keys() {
            self.checkpoint(control)?;
            self.own(
                owner.clone(),
                identity(
                    if expression.is_some() {
                        DeletionKind::ExpressionKey
                    } else {
                        DeletionKind::MotionKey
                    },
                    &key.id,
                ),
            );
        }
        Ok(())
    }
    pub(super) fn visit(
        &mut self,
        d: &Model<'_>,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        let index = self;
        for id in d.scene_organization_order() {
            index.checkpoint(control)?;
            let Some(key) = d.deletion_scene_object(&id) else {
                continue;
            };
            index.record(key.clone());
            if let Some(parent) = d.scene_organization_owner(&id) {
                index.group(|i| &mut i.organization, parent.into(), key.clone());
            }
            if let Some(parent) = d.scene_deformer_parent(&id) {
                index.group(|i| &mut i.deformation, parent.into(), key);
            }
        }
        if let Some(rig) = d.content.rig {
            for bone in &rig.bones {
                index.checkpoint(control)?;
                index.record(object(DeletionKind::Bone, &bone.id));
            }
            for skin in &rig.skins {
                for (entry, mapping) in skin.entries.iter().enumerate() {
                    index.checkpoint(control)?;
                    let kind = if d.get_mesh(&mapping.target_id).is_some() {
                        DeletionKind::Mesh
                    } else {
                        DeletionKind::ControlShape
                    };
                    index.edge(
                        object(DeletionKind::Skin, &skin.id),
                        DeletionField::SkinMapping { entry },
                        object(kind, &mapping.target_id),
                    );
                }
            }
        }
        for id in d.binding_order() {
            index.checkpoint(control)?;
            let b = d.get_binding(id).unwrap();
            let owner = object(DeletionKind::MeshBinding, id);
            index.own(object(DeletionKind::Mesh, &b.mesh_id), owner.clone());
            index.axes(owner, &b.axes, control)?;
        }
        for id in d.scene_binding_order() {
            index.checkpoint(control)?;
            let b = d.get_scene_binding(id).unwrap();
            let owner = object(DeletionKind::SceneBinding, id);
            index.own(d.deletion_scene_binding_target(b), owner.clone());
            index.axes(owner, &b.axes, control)?;
        }
        for id in d.blend_binding_order() {
            index.checkpoint(control)?;
            let b = d.get_blend_binding(id).unwrap();
            index.own(
                d.deletion_scene_object(&b.target_id).unwrap(),
                object(DeletionKind::BlendBinding, id),
            );
        }
        for id in d.glue_order() {
            index.checkpoint(control)?;
            let g = d.get_glue(id).unwrap();
            let owner = object(DeletionKind::Glue, id);
            for (endpoint, field) in [
                (&g.mesh_a_id, DeletionField::GlueMeshA),
                (&g.mesh_b_id, DeletionField::GlueMeshB),
            ] {
                if let Some(mesh) = endpoint.resolved_id() {
                    index.edge(owner.clone(), field, object(DeletionKind::Mesh, mesh));
                }
            }
            for pair in &g.pairs {
                index.checkpoint(control)?;
                index.own(owner.clone(), object(DeletionKind::GluePair, &pair.id));
            }
            if let Some(b) = &g.binding {
                let binding = object(DeletionKind::GlueBinding, id);
                index.own(owner, binding.clone());
                index.axes(binding, &b.axes, control)?;
            }
        }
        // Check cancellation and budget even for owners with empty mask lists.
        for owner in d.mask_owners() {
            index.checkpoint(control)?;
            for reference in owner.references() {
                index.checkpoint(control)?;
                let slot = reference.position;
                let (kind, field) = match reference.owner_kind {
                    ObjectKind::Mesh => (DeletionKind::Mesh, DeletionField::MeshMask { slot }),
                    ObjectKind::Offscreen => (
                        DeletionKind::Offscreen,
                        DeletionField::OffscreenMask { slot },
                    ),
                    _ => unreachable!("mask owner without a deletion field"),
                };
                index.edge(
                    object(kind, reference.owner_id),
                    field,
                    object(DeletionKind::Mesh, reference.mask_id),
                );
            }
        }
        for area in d.model3_settings().hit_areas.iter().flatten() {
            index.checkpoint(control)?;
            index.record(object(DeletionKind::HitArea, &area.id));
            if let Some(mesh) = area.mesh.object_id() {
                index.edge(
                    object(DeletionKind::HitArea, &area.id),
                    DeletionField::HitAreaMesh,
                    object(DeletionKind::Mesh, mesh),
                );
            }
        }
        for g in d.draw_order_groups().into_iter().flatten() {
            index.checkpoint(control)?;
            let owner = object(
                DeletionKind::DrawingGroup,
                if g.owner.is_empty() { d.id() } else { &g.owner },
            );
            if !g.owner.is_empty() {
                index.own(object(DeletionKind::Part, &g.owner), owner.clone());
            }
            for (slot, id) in g.items.iter().enumerate() {
                index.checkpoint(control)?;
                if let Some(target) = d.deletion_scene_object(id) {
                    index.edge(owner.clone(), DeletionField::DrawingItem { slot }, target);
                }
            }
        }
        if let Some(pose) = d.pose() {
            index.record(object(DeletionKind::Pose, &pose.id));
            for group in &pose.groups {
                index.checkpoint(control)?;
                let key = object(DeletionKind::PoseGroup, &group.id);
                index.own(object(DeletionKind::Pose, &pose.id), key.clone());
                for entry in &group.entries {
                    index.checkpoint(control)?;
                    index.own(key.clone(), object(DeletionKind::PoseEntry, &entry.id));
                }
            }
            for entry in pose.groups.iter().flat_map(|g| &g.entries) {
                index.checkpoint(control)?;
                let owner = object(DeletionKind::PoseEntry, &entry.id);
                if let PosePartRef::Resolved { part_id } = &entry.part {
                    index.edge(
                        owner.clone(),
                        DeletionField::PosePart,
                        object(DeletionKind::Part, part_id),
                    );
                }
                for link in entry.links.iter().flatten() {
                    index.checkpoint(control)?;
                    let child = object(DeletionKind::PoseLink, &link.id);
                    index.own(owner.clone(), child.clone());
                    if let PosePartRef::Resolved { part_id } = &link.target {
                        index.edge(
                            child,
                            DeletionField::PoseLinkPart,
                            object(DeletionKind::Part, part_id),
                        );
                    }
                }
            }
        }
        index.business(d, control)?;
        for (slot, entry) in d.display_info().parts.iter().flatten().enumerate() {
            index.checkpoint(control)?;
            if let CdiPartEntry::Resolved { part_id, .. } = entry {
                index.edge(
                    object(DeletionKind::DisplayInfo, d.id()),
                    DeletionField::CdiPart { slot },
                    object(DeletionKind::Part, part_id),
                );
            }
        }
        Ok(())
    }
}
impl Model<'_> {
    pub(crate) fn indexed_deletion_dependencies(
        &self,
        index: &DeletionIndex,
        request: &DeletionRequest,
        removed: &mut BTreeMap<DeletionObject, DeletionReason>,
        report: &mut DeletionReport,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        let mut pending: Vec<_> = removed.keys().cloned().collect();
        let mut seen = BTreeSet::new();
        while let Some(key) = pending.pop() {
            control.checkpoint()?;
            if !seen.insert(key.clone()) {
                continue;
            }
            for child in index.owned.get(&key).into_iter().flatten() {
                if !removed.contains_key(child) {
                    pending.push(child.clone());
                }
                add_owned(removed, report, key.clone(), child.clone());
            }
            for relation in index.incoming.get(&key).into_iter().flatten() {
                match relation.field {
                    DeletionField::GlueMeshA
                    | DeletionField::GlueMeshB
                    | DeletionField::HitAreaMesh
                    | DeletionField::PosePart
                    | DeletionField::PoseLinkPart
                    | DeletionField::MotionMesh
                    | DeletionField::MotionDeformer
                    | DeletionField::MotionGlue
                    | DeletionField::MotionPart
                    | DeletionField::ExpressionSourcePart
                    | DeletionField::ParameterAxis
                    | DeletionField::BlendTableParameter
                    | DeletionField::BlendConstraintParameter
                    | DeletionField::BlendTable
                    | DeletionField::MotionParameter
                    | DeletionField::ExpressionParameter
                    | DeletionField::ExpressionSourceParameter
                    | DeletionField::PhysicsParameter
                    | DeletionField::ModelParameter
                    | DeletionField::CdiCombinedParameter
                    | DeletionField::MotionClip => {
                        if !removed.contains_key(&relation.owner) {
                            removed.insert(relation.owner.clone(), DeletionReason::Dependency);
                            pending.push(relation.owner.clone());
                        }
                        report.relations.push(relation.clone());
                    }
                    DeletionField::PhysicsNode
                        if !request
                            .physics_node_replacements
                            .contains_key(&relation.target.id) =>
                    {
                        if !removed.contains_key(&relation.owner) {
                            removed.insert(relation.owner.clone(), DeletionReason::Dependency);
                            pending.push(relation.owner.clone());
                        }
                        report.relations.push(relation.clone());
                    }
                    _ => report.rewritten.push(relation.clone()),
                }
            }
        }
        report.rewritten.retain(|r| !removed.contains_key(&r.owner));
        let masks: BTreeSet<_> = report
            .rewritten
            .iter()
            .filter(|r| matches!(r.field, DeletionField::MeshMask { .. }))
            .map(|r| r.owner.id.clone())
            .collect();
        for id in masks {
            let m = self.get_mesh(&id).unwrap();
            let targets = m.mask_targets();
            if m.inverted_mask
                && !targets.is_empty()
                && targets
                    .iter()
                    .all(|mask| removed.contains_key(&object(DeletionKind::Mesh, mask)))
            {
                report.rewritten.push(DeletionRelation {
                    owner: object(DeletionKind::Mesh, &id),
                    field: DeletionField::MeshInvertedMask,
                    target: object(DeletionKind::Mesh, &targets[0]),
                });
            }
        }
        let part_records: BTreeSet<_> = report
            .relations
            .iter()
            .filter(|r| r.target.kind == DeletionKind::Part)
            .map(|r| r.owner.clone())
            .collect();
        for key in removed.iter().filter(|(k, reason)| {
            **reason != DeletionReason::Owned
                && part_records.contains(*k)
                && matches!(
                    k.kind,
                    DeletionKind::PoseEntry
                        | DeletionKind::PoseLink
                        | DeletionKind::MotionTrack
                        | DeletionKind::ExpressionTrack
                )
        }) {
            report
                .effects
                .push(DeletionEffect::PartAnimationRemoved(key.0.clone()));
        }
        // Traversal order is independent of the explicit root order.
        report
            .rewritten
            .sort_by(|a, b| (&a.owner, &a.target).cmp(&(&b.owner, &b.target)));
        Ok(())
    }
}
