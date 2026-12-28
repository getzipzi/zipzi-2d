use super::*;
use crate::skeleton::{
    Bone, BoneDisplay, BoneRecord, BoneTree, BoneWorld, SkeletalRecords, Skeleton, SkinSettings,
};

/// Convert an imported skeleton and its owning Part into native records.
pub fn skeletal_records_from_import(
    part: PartId,
    mut skeleton: Skeleton,
) -> Result<SkeletalRecords, Status> {
    let required: BTreeSet<_> = skeleton.skin_required.iter().map(String::as_str).collect();
    let ids: BTreeSet<_> = skeleton.bones.iter().map(|bone| bone.id.as_str()).collect();
    if let Some(id) = required.difference(&ids).next() {
        return Err(Status::error(
            "INVALID_RIG",
            format!("Unknown skin bone: {id}"),
        ));
    }
    let bones = skeleton
        .bones
        .drain(..)
        .map(|bone| BoneRecord {
            part_id: Some(part.clone()),
            skin_required: required.contains(bone.id.as_str()),
            display: skeleton.bone_display.remove(&bone.id),
            bone,
        })
        .collect();
    let constraint_ids: BTreeSet<_> = skeleton.constraints.iter().map(|c| c.id.as_str()).collect();
    if skeleton
        .skin_bones
        .keys()
        .any(|id| !skeleton.skins.iter().any(|skin| skin.id == *id))
    {
        return Err(Status::error("INVALID_RIG", "Unknown skin"));
    }
    let skins = skeleton
        .skins
        .drain(..)
        .map(|skin| {
            let mut constraints = skeleton.skin_constraints.remove(&skin.id);
            if let Some(ids) = &mut constraints {
                ids.retain(|id| constraint_ids.contains(id.as_str()));
            }
            crate::skeleton::SkinRecord {
                bones: skeleton.skin_bones.remove(&skin.id),
                constraints,
                skin,
            }
        })
        .collect();
    let skin_settings = SkinSettings {
        default_skin_id: skeleton.default_skin_id,
        setup_skins: skeleton.setup_skins,
    };
    Ok(SkeletalRecords {
        bones,
        slots: skeleton.slots,
        skins,
        skeletal_constraints: skeleton.constraints,
        skin_settings: (skin_settings != SkinSettings::default()).then_some(skin_settings),
    })
}

pub(super) type BindWorldCache =
    Arc<std::sync::OnceLock<Result<HashMap<String, BoneWorld>, Status>>>;

/// Carry the old mapping from physical to skinning space across a parent change.
pub(super) fn rebase_motion_space(
    bone: &mut Bone,
    old_parent: BoneWorld,
    new_parent: BoneWorld,
) -> Result<(), Status> {
    let Some(space) = &mut bone.motion_space else {
        return Ok(());
    };
    let neutral = BoneWorld::skin_reference(space.neutral);
    let invalid = || Status::error("BONE_SETUP_NOT_PRESERVED", &bone.id);
    let [x, y] = neutral.point(
        old_parent
            .authoring_point(new_parent.origin)
            .ok_or_else(invalid)?,
    );
    let [a, b] = neutral.vector(
        old_parent
            .inverse_vector(new_parent.x_axis)
            .ok_or_else(invalid)?,
    );
    let [c, d] = neutral.vector(
        old_parent
            .inverse_vector(new_parent.y_axis)
            .ok_or_else(invalid)?,
    );
    Arc::make_mut(space).neutral = [x, y, a, b, c, d];
    BoneWorld::validate_skin_reference(space.neutral, &bone.id).map_err(|_| invalid())
}

impl DocumentBuilder {
    /// Only independent bones can supply the frozen skinning palette.
    pub fn bone_bind_worlds(&self) -> Result<&HashMap<String, BoneWorld>, Status> {
        self.content
            .bones
            .cache
            .get_or_init(|| {
                let bones: Vec<_> = self
                    .content
                    .bones
                    .ordered()
                    .map(|record| record.bone.clone())
                    .collect();
                let tree = BoneTree::prepare_mixed(
                    &bones,
                    self.transform_order()
                        .iter()
                        .map(|id| self.transform(id).unwrap()),
                )?;
                let worlds = tree.evaluate(tree.setup())?;
                let mut palette = Vec::new();
                tree.skin_worlds(&worlds, tree.setup(), &mut palette);
                let worlds = if palette.is_empty() { worlds } else { palette };
                Ok(bones
                    .into_iter()
                    .zip(worlds)
                    .enumerate()
                    .filter(|(i, _)| tree.geometry().early_index(*i).is_some())
                    .map(|(_, (bone, w))| (bone.id, w))
                    .collect())
            })
            .as_ref()
            .map_err(Clone::clone)
    }
}

impl Content {
    pub(super) fn rig(&self) -> Option<&Skeleton> {
        self.shared_rig().map(Arc::as_ref)
    }

    pub(super) fn shared_rig(&self) -> Option<&Arc<Skeleton>> {
        if self.bones.order().is_empty()
            && self.skins.order().is_empty()
            && self.slots.order().is_empty()
            && self.skeletal_constraints.order().is_empty()
            && *self.skin_settings == SkinSettings::default()
        {
            return None;
        }
        Some(self.rig_projection.get_or_init(|| {
            let mut view = Skeleton {
                default_skin_id: self.skin_settings.default_skin_id.clone(),
                setup_skins: self.skin_settings.setup_skins.clone(),
                constraints: self
                    .skeletal_constraints
                    .ordered()
                    .map(|r| (**r).clone())
                    .collect(),
                ..Default::default()
            };
            for record in self.bones.ordered() {
                let id = &record.bone.id;
                view.bones.push(record.bone.clone());
                if let Some(part) = &record.part_id {
                    view.bone_parts.insert(id.clone(), part.clone());
                }
                if record.skin_required {
                    view.skin_required.push(id.clone());
                }
                if let Some(display) = &record.display {
                    view.bone_display.insert(id.clone(), display.clone());
                }
            }
            self.project_rig_records(&mut view);
            Arc::new(view)
        }))
    }

    pub(super) fn invalidate_rig_projection(&mut self) {
        if let Some(cache) = Arc::get_mut(&mut self.rig_projection) {
            cache.take();
        } else {
            self.rig_projection = Arc::default();
        }
    }
}

impl DocumentState {
    /// Static skeletal records in document order, excluding animated channels.
    pub fn skeletal_records(&self) -> SkeletalRecords {
        let skin_settings = self.skin_settings();
        SkeletalRecords {
            bones: self
                .bone_order()
                .iter()
                .map(|id| self.bone_record(id).unwrap().clone())
                .collect(),
            slots: self
                .slot_order()
                .iter()
                .map(|id| self.slot(id).unwrap().clone())
                .collect(),
            skins: self
                .skin_order()
                .iter()
                .map(|id| self.skin_record(id).unwrap().clone())
                .collect(),
            skeletal_constraints: self
                .skeletal_constraint_order()
                .iter()
                .map(|id| self.skeletal_constraint(id).unwrap().clone())
                .collect(),
            skin_settings: (*skin_settings != Default::default()).then(|| skin_settings.clone()),
        }
    }

    /// Author order, restricted to influences and solver candidates.
    /// Skip delayed bones without building a diagnostic for each filtered row.
    pub fn solver_bone_ids(&self) -> impl Iterator<Item = &String> {
        let geometry = self
            .prepared_rig()
            .ok()
            .flatten()
            .map(|r| r.bone_tree().geometry());
        self.bone_order()
            .iter()
            .enumerate()
            .filter_map(move |(slot, id)| geometry?.early_index(slot).map(|_| id))
    }

    pub fn is_solver_bone(&self, id: &str) -> bool {
        self.prepared_rig().ok().flatten().is_some_and(|rig| {
            let graph = rig.bone_tree().geometry();
            graph
                .bone_indices()
                .get(id)
                .is_some_and(|&slot| graph.early_index(slot).is_some())
        })
    }

    /// A surface reads an independent parameter pose, never solver output.
    pub fn surface_anchor_sources(&self, driver: &str) -> Vec<crate::SpaceParentId> {
        let (Some(rig), Ok(Some(prepared))) = (self.rig(), self.prepared_rig()) else {
            return Vec::new();
        };
        zipzi_eval::surface::Surfaces::candidates(
            driver,
            rig,
            prepared.bone_tree().geometry(),
            prepared.solver_outputs(),
            |i| self.transform(self.transform_order().get(i)?),
        )
    }

    /// Structural preflight for the parent picker. Position and pose
    /// preservation are checked by the full command for the chosen parent.
    pub fn validate_bone_parent_dependencies(
        &self,
        id: &str,
        parent: &crate::SpaceParentId,
    ) -> Result<(), Status> {
        let model = self.content.model();
        if self.bone(id).is_none() {
            return Err(Status::error("MISSING_BONE", id));
        }
        model.validate_space_parent(Some(parent)).into_result()?;
        model.validate_parent_dependencies([id], Some(parent))
    }

    pub fn restricting_warp(&self, id: &str) -> Option<&crate::Transform> {
        let graph = self.prepared_rig().ok()??.bone_tree().geometry();
        let slot = *graph.bone_indices().get(id)?;
        self.transform(self.transform_order().get(graph.nearest_warp(slot)?)?)
    }

    /// Query the same prepared topology used to admit constraints and weights.
    pub fn bone_capabilities(&self, id: &str) -> Result<crate::skeleton::BoneCapabilities, Status> {
        use crate::{skeleton::BoneCapabilities, SpaceParentId};
        use zipzi_contract::authoring::GeometrySpace;
        let missing = || Status::error("MISSING_BONE", id);
        let bone = self.bone(id).ok_or_else(missing)?;
        let graph = self
            .prepared_rig()
            .map_err(Clone::clone)?
            .ok_or_else(missing)?
            .bone_tree()
            .geometry();
        let slot = *graph.bone_indices().get(id).ok_or_else(missing)?;
        let nearest_warp = graph
            .nearest_warp(slot)
            .map(|i| self.transform_order()[i].clone());
        let eligible = nearest_warp.is_none();
        let restriction = nearest_warp.as_ref().map(|warp| {
            format!("Bone {id} is below Warp {warp}. Move it outside the Warp to use it in constraints or skinning.")
        });
        let space = match &bone.parent_id {
            Some(SpaceParentId::Warp(w)) => GeometrySpace::WarpParameter(w.clone()),
            Some(SpaceParentId::Bone(b)) => GeometrySpace::BoneLocal(b.clone()),
            None => GeometrySpace::Model,
        };
        Ok(BoneCapabilities {
            space,
            nearest_warp,
            skinning: eligible,
            solver: eligible,
            surface_anchor: bone.parent_id.is_none(),
            restriction,
        })
    }
    pub fn require_solver_bone(&self, owner: &str, id: &str) -> Result<usize, Status> {
        self.prepared_rig()
            .map_err(Clone::clone)?
            .ok_or_else(|| Status::error("MISSING_BONE", id))?
            .bone_tree()
            .geometry()
            .require_early(owner, id)
    }
    pub fn bone_order(&self) -> &[String] {
        self.content.bones.order()
    }

    pub fn bone_record(&self, id: &str) -> Option<&BoneRecord> {
        self.content.bones.get(id)
    }

    pub fn bone(&self, id: &str) -> Option<&Bone> {
        self.bone_record(id).map(|record| &record.bone)
    }
}

impl DocumentBuilder {
    pub fn bone(&self, id: &str) -> Option<&Bone> {
        self.content.bones.get(id).map(|record| &record.bone)
    }

    /// Apply a validated spatial conversion without rewriting presentation or ownership.
    pub(super) fn update_spatial_bone(&mut self, bone: Bone) -> Result<(), Status> {
        let record = self
            .content
            .bones
            .get(&bone.id)
            .ok_or_else(|| Status::error("MISSING_BONE", &bone.id))?
            .clone();
        self.put_bone_record(BoneRecord { bone, ..record });
        Ok(())
    }
    pub(super) fn put_bone_record(&mut self, record: BoneRecord) {
        let id = record.bone.id.clone();
        if self.content.bones.get(&id) != Some(&record) {
            self.touched
                .entry(RecordDomain::Bone)
                .or_default()
                .insert(id.clone());
            self.content.bones.insert(id, record);
            self.content.invalidate_rig_projection();
        }
    }

    pub(super) fn remove_bone_records(&mut self, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        self.touched
            .entry(RecordDomain::Bone)
            .or_default()
            .extend(ids.iter().cloned());
        self.content.bones.remove_many(ids);
        self.content.invalidate_rig_projection();
    }

    /// Admit an imported skeleton into native storage.
    pub fn admit_imported_skeleton(
        &mut self,
        part: PartId,
        skeleton: Skeleton,
    ) -> Result<(), Status> {
        self.write(|this| {
            if this.part(part.as_str()).is_none() {
                return Err(Status::error("MISSING_PART", part.as_str()));
            }
            this.admit_skeletal_records(skeletal_records_from_import(part, skeleton)?)
        })
    }

    pub fn admit_skeletal_records(&mut self, records: SkeletalRecords) -> Result<(), Status> {
        self.write(|this| {
            // Validate the whole batch before inserting any records. In particular,
            // a placeholder ID is reserved regardless of its slot's position.
            let model = this.content.model();
            let mut seen = std::collections::HashSet::new();
            let ids = records
                .bones
                .iter()
                .map(|r| &r.bone.id)
                .chain(records.slots.iter().flat_map(|slot| {
                    std::iter::once(&slot.id).chain(slot.placeholders.iter().map(|p| &p.id))
                }))
                .chain(records.skins.iter().map(|r| &r.skin.id))
                .chain(
                    records
                        .slots
                        .iter()
                        .flat_map(|s| &s.members)
                        .filter_map(|m| match m {
                            crate::skeleton::SlotMember::Control { id, .. } => Some(id),
                            _ => None,
                        }),
                )
                .chain(records.skeletal_constraints.iter().map(|c| &c.id));
            for id in ids {
                if !valid_uuid(id) {
                    return Err(Status::error("INVALID_ID", id));
                }
                if model.base_identity_set().contains(id) || !seen.insert(id.as_str()) {
                    return Err(Status::error("DUPLICATE_ID", id));
                }
            }
            for record in records.bones {
                let id = &record.bone.id;
                if let Some(display) = &record.display {
                    validate_bone_display(id, display)?;
                }
                this.put_bone_record(record);
            }
            this.admit_drawing_records(records.slots, records.skins)?;
            for constraint in records.skeletal_constraints {
                this.put_skeletal_constraint(constraint);
            }
            if let Some(settings) = records.skin_settings {
                this.content.skin_settings = Arc::new(settings);
                this.roots_touched.insert(RootDomain::SkinSettings);
                this.content.invalidate_rig_projection();
            }
            Ok(())
        })
    }

    pub fn create_bone(&mut self, part: Option<PartId>, bone: Bone) -> Result<(), Status> {
        self.write(|this| {
            if let Some(part) = &part {
                this.authoring_unlocked(part.as_str())?;
                if this.part(part.as_str()).is_none() {
                    return Err(Status::error("MISSING_PART", part.as_str()));
                }
            }
            this.check_new_id(&bone.id)?;
            if let Some(parent) = &bone.parent_id {
                this.content
                    .model()
                    .validate_space_parent(Some(parent))
                    .into_result()?;
                this.authoring_unlocked(parent.as_str())?;
            }
            this.scene_initializations.insert(bone.id.clone());
            this.put_bone_record(BoneRecord {
                bone,
                part_id: part,
                display: None,
                skin_required: false,
            });
            Ok(())
        })
    }

    /// Edit local setup and, when supplied, appearance without changing the parent.
    pub fn replace_bone(&mut self, bone: Bone, display: Option<BoneDisplay>) -> Result<(), Status> {
        self.write(|this| {
            let old = this
                .content
                .bones
                .get(&bone.id)
                .ok_or_else(|| Status::error("MISSING_BONE", &bone.id))?;
            this.authoring_unlocked(&bone.id)?;
            if old.bone.parent_id != bone.parent_id {
                return Err(Status::error("BONE_PARENT_CHANGED", &bone.id));
            }
            if !bone.valid_setup() {
                return Err(Status::error("INVALID_BONE_SETUP", &bone.id));
            }
            let display = match display {
                Some(display) => {
                    validate_bone_display(&bone.id, &display)?;
                    (display != BoneDisplay::default()).then_some(display)
                }
                None => old.display.clone(),
            };
            let rgb = |display: Option<&BoneDisplay>| {
                display
                    .and_then(|display| display.color)
                    .unwrap_or(BoneDisplay::DEFAULT_RGBA)
                    >> 8
            };
            // Preserve the legacy color write when an existing caller supplies a new RGB.
            // Changes to opacity or icon settings keep the project's explicit hue.
            let replace_color = rgb(old.display.as_ref()) != rgb(display.as_ref());
            let id = bone.id.clone();
            this.put_bone_record(BoneRecord {
                bone,
                display,
                part_id: old.part_id.clone(),
                skin_required: old.skin_required,
            });
            if replace_color && this.editor_state().get(&id).display_color.is_some() {
                let objects = &mut this.editor_state_mut().objects;
                let state = objects.get_mut(&id).expect("explicit editor color");
                state.display_color = None;
                if *state == Default::default() {
                    objects.remove(&id);
                }
            }
            Ok(())
        })
    }

    /// Preserve the edited shape for a mixed chain, or the bind pose of a native rig.
    pub fn reparent_bone(
        &mut self,
        id: &str,
        parent: Option<crate::SpaceParentId>,
        parameter_values: crate::evaluation::PreviewValues,
    ) -> Result<(), Status> {
        self.write(|this| {
            let record = this
                .content
                .bones
                .get(id)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_BONE", id))?;
            this.authoring_unlocked(id)?;
            if record.bone.parent_id == parent {
                return Ok(());
            }
            if let Some(parent) = &parent {
                this.content
                    .model()
                    .validate_space_parent(Some(parent))
                    .into_result()?;
                this.authoring_unlocked(parent.as_str())?;
            }
            let baseline = this.preview()?;
            this.reparent_from_pose(&baseline, record, parent, parameter_values)
        })
    }

    /// The source pose stays frozen while a Part migration transfers related records.
    pub(super) fn reparent_from_pose(
        &mut self,
        baseline: &DocumentState,
        mut record: BoneRecord,
        parent: Option<crate::SpaceParentId>,
        mut parameter_values: crate::evaluation::PreviewValues,
    ) -> Result<(), Status> {
        let original_id = record.bone.id.clone();
        let id = original_id.as_str();
        let rig = baseline.rig().expect("ordered bone");
        let prepared = baseline
            .prepared_rig()
            .map_err(Clone::clone)?
            .expect("bone rig");
        let tree = prepared.bone_tree();
        let index = rig
            .bones
            .iter()
            .position(|bone| bone.id == id)
            .expect("ordered bone");
        use zipzi_eval::GeometryNode;
        let mut subtree = std::collections::HashSet::from([GeometryNode::Bone(index)]);
        for &node in tree.geometry().order() {
            if tree
                .geometry()
                .parent(node)
                .is_some_and(|p| subtree.contains(&p))
            {
                let child = match node {
                    GeometryNode::Bone(i) => &rig.bones[i].id,
                    GeometryNode::Warp(i) => &baseline.transform_order()[i],
                };
                self.authoring_unlocked(child)?;
                subtree.insert(node);
            }
        }
        let node = parent
            .as_ref()
            .map(|p| tree.geometry().resolve(id, p.into()))
            .transpose()?;
        if node.is_some_and(|p| subtree.contains(&p)) {
            return Err(Status::error("BONE_CYCLE", id));
        }
        // The old sibling rank only applies under the previous parent.
        for projection in [
            crate::document::HierarchyProjection::Bone,
            crate::document::HierarchyProjection::Deformer,
        ] {
            if self
                .hierarchy_order()
                .ranks(projection)
                .iter()
                .any(|row| row == id)
            {
                self.hierarchy_order_mut()
                    .ranks_mut(projection)
                    .retain(|row| row != id);
            }
        }

        // Native skeletons can carry bind-space data and Spine motion-space
        // corrections. Sampled columns and Warp ancestors need the actual
        // captured edit pose instead, including the entire moved subtree.
        let model = baseline.content.model();
        let uses_shapes = |mut at: Option<GeometryNode<usize>>| {
            while let Some(n) = at {
                let GeometryNode::Bone(i) = n else {
                    return true;
                };
                let b = &rig.bones[i];
                if b.inherit == crate::skeleton::Inherit::Direction
                    || model.bindings_for_scene(&b.id).next().is_some()
                    || !model.blend_bindings_for_target(&b.id).is_empty()
                {
                    return true;
                }
                at = tree.geometry().parent(n);
            }
            false
        };
        if uses_shapes(Some(GeometryNode::Bone(index))) || uses_shapes(node) {
            use crate::document::{
                DeletionTolerance, ReparentContext, ReparentEdit, ReparentStrategy,
            };
            for key in baseline.parameter_order() {
                parameter_values
                    .entry(key.clone())
                    .or_insert_with(|| baseline.parameter(key).unwrap().default_value);
            }
            let tolerance = DeletionTolerance::default();
            let edit = ReparentEdit {
                sources: vec![id.to_owned()],
                parent_id: parent
                    .as_ref()
                    .map_or_else(String::new, |p| p.as_str().to_owned()),
                placement: None,
                strategy: ReparentStrategy::PreserveEditState,
                context: Some(ReparentContext {
                    parameter_values,
                    parameter_domain: Vec::new(),
                    edit_time_seconds: 0.,
                }),
                tolerance: tolerance.absolute,
                relative_tolerance: tolerance.relative,
            };
            let plan =
                model.plan_reparent_with_control(edit, Default::default(), &Default::default())?;
            self.install_scene_delta(plan.delta)?;
            return self.preview().map(|_| ());
        }
        let bind = tree.evaluate(tree.setup())?;
        let new_parent = match node {
            Some(GeometryNode::Bone(i)) if tree.geometry().early_index(i).is_some() => {
                Some(bind[i])
            }
            None => None,
            _ => return Err(Status::error("BONE_SETUP_NOT_PRESERVED", id)),
        };
        let cannot_preserve = || Status::error("BONE_SETUP_NOT_PRESERVED", id);
        record.bone.setup = bind[index]
            .setup_under(new_parent, record.bone.inherit, record.bone.setup)
            .ok_or_else(cannot_preserve)?;
        if record.bone.motion_space.is_some() {
            rebase_motion_space(
                &mut record.bone,
                bind[tree.parent(index).ok_or_else(cannot_preserve)?],
                new_parent.ok_or_else(cannot_preserve)?,
            )?;
        }
        record.bone.parent_id = parent;
        self.put_bone_record(record);
        let candidate = self.preview()?;
        let candidate = candidate
            .prepared_rig()
            .map_err(Clone::clone)?
            .expect("bone rig");
        let candidate_bind = candidate
            .bone_tree()
            .evaluate(candidate.bone_tree().setup())?;
        let matches = |old: &[crate::skeleton::BoneWorld], new: &[crate::skeleton::BoneWorld]| {
            old.iter()
                .zip(new)
                .all(|(&old, &new)| new.matches_authoring_pose(old))
        };
        if !matches(&bind, &candidate_bind)
            || !matches(prepared.skin_bind(), candidate.skin_bind())
            || !matches(prepared.setup_worlds(), candidate.setup_worlds())
        {
            return Err(cannot_preserve());
        }
        if tree.has_motion_spaces() {
            let before = prepared.pose_with_paths(Default::default())?;
            let after = candidate.pose_with_paths(Default::default())?;
            if !matches(&before.skin_worlds, &after.skin_worlds) {
                return Err(cannot_preserve());
            }
        }
        Ok(())
    }

    /// A setup edit keeps the admitted identities and all inputs to skinning,
    /// constraint compilation and clip validation. The pose itself is solved anew.
    pub(super) fn prepare_rig_setup_payload(
        &self,
    ) -> Result<Option<crate::evaluation::PreparedEvaluation>, Status> {
        if self.setup_touched
            || !self.touched_assets.is_empty()
            || !self.touched_parameters.is_empty()
            || !self.roots_touched.is_empty()
            || !self.scene_initializations.is_empty()
            || self.touched.len() != 1
        {
            return Ok(None);
        }
        if let Some(ids) = self.touched.get(&RecordDomain::Slot) {
            return self.prepare_slot_setup_payload(ids);
        }
        if !self.content.bones.shares_order(&self.base.content.bones) {
            return Ok(None);
        }
        let Some(ids) = self.touched.get(&RecordDomain::Bone) else {
            return Ok(None);
        };
        if !ids.iter().all(|id| {
            self.base
                .bone_record(id)
                .zip(self.content.bones.get(id))
                .is_some_and(|(old, new)| {
                    old.part_id == new.part_id
                        && old.skin_required == new.skin_required
                        && old.display == new.display
                        && old.bone.name == new.bone.name
                        && same_rig_configuration(&old.bone, &new.bone)
                })
        }) {
            return Ok(None);
        }
        let Ok(prepared) = self.base.prepared_evaluation() else {
            return Ok(None);
        };
        let Some(rig) = &prepared.rig else {
            return Ok(None);
        };
        let edits = self
            .content
            .bones
            .order()
            .iter()
            .enumerate()
            .filter(|(_, id)| ids.contains(*id))
            .map(|(slot, _)| slot);
        let skeleton = self.content.shared_rig().expect("checked bone records");
        Ok(Some(
            prepared.with_rig(rig.with_setup_edits(skeleton, edits)?),
        ))
    }

    pub(super) fn bone_presentation_only(&self, id: &str) -> bool {
        self.base
            .bone_record(id)
            .zip(self.content.bones.get(id))
            .is_some_and(|(old, new)| {
                old.part_id == new.part_id
                    && old.skin_required == new.skin_required
                    && old.bone.setup == new.bone.setup
                    && old.bone.length == new.bone.length
                    && same_rig_configuration(&old.bone, &new.bone)
            })
    }
}

fn validate_bone_display(id: &str, display: &BoneDisplay) -> Result<(), Status> {
    if display.icon_size.is_finite() && display.icon_rotation.is_finite() {
        Ok(())
    } else {
        Err(Status::error("INVALID_BONE_DISPLAY", id))
    }
}

/// Excludes the setup payload, length and display name. Changes to any of
/// these configuration fields require preparing the rig again.
fn same_rig_configuration(a: &Bone, b: &Bone) -> bool {
    a.id == b.id
        && a.runtime_id == b.runtime_id
        && a.original_shape == b.original_shape
        && a.base_angle == b.base_angle
        && a.scale_unit == b.scale_unit
        && a.enabled == b.enabled
        && a.part_visibility == b.part_visibility
        && a.surface_anchor == b.surface_anchor
        && a.motion_space == b.motion_space
        && a.inherit == b.inherit
        && a.parent_id == b.parent_id
}
