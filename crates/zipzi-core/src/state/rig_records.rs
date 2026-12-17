use super::*;
use crate::skeleton::{
    AttachmentSequence, ControlKind, ControlShape, RigConstraint, Skeleton, Skin, SkinRecord,
    SkinSettings, Slot, SlotMember,
};
use std::collections::HashSet;

impl Content {
    pub(super) fn project_rig_records(&self, view: &mut Skeleton) {
        view.slots = self.slots.ordered().cloned().collect();
        for record in self.skins.ordered() {
            let id = &record.skin.id;
            if let Some(bones) = &record.bones {
                view.skin_bones.insert(id.clone(), bones.clone());
            }
            if let Some(constraints) = &record.constraints {
                view.skin_constraints
                    .insert(id.clone(), constraints.clone());
            }
            view.skins.push(record.skin.clone());
        }
    }

    pub(super) fn slot_member(&self, id: &str) -> Option<(&Slot, &SlotMember)> {
        self.slots.ordered().find_map(|slot| {
            slot.members
                .iter()
                .find(|member| member.target_id() == id)
                .map(|m| (slot, m))
        })
    }
}

impl DocumentState {
    pub fn skeletal_constraint(&self, id: &str) -> Option<&RigConstraint> {
        self.content.skeletal_constraints.get(id).map(|c| &**c)
    }
    pub fn skeletal_constraint_order(&self) -> &[String] {
        self.content.skeletal_constraints.order()
    }
    pub fn skin_settings(&self) -> &SkinSettings {
        &self.content.skin_settings
    }
    pub fn slot(&self, id: &str) -> Option<&Slot> {
        self.content.slots.get(id)
    }
    /// Currently displayed path attachment in the setup pose, including skin resolution.
    pub fn setup_path_member(&self, slot: &str) -> Option<&SlotMember> {
        let i = self.slot_order().iter().position(|id| id == slot)?;
        let selected = self
            .prepared_rig()
            .ok()??
            .pose_members(Default::default())
            .ok()?;
        let member = self.slot(slot)?.members.get(selected[i]?)?;
        matches!(member.control()?.kind, ControlKind::Path { .. }).then_some(member)
    }
    pub fn slot_order(&self) -> &[String] {
        self.content.slots.order()
    }
    pub fn skin(&self, id: &str) -> Option<&Skin> {
        self.skin_record(id).map(|record| &record.skin)
    }
    pub fn skin_record(&self, id: &str) -> Option<&SkinRecord> {
        self.content.skins.get(id)
    }
    pub fn skin_order(&self) -> &[String] {
        self.content.skins.order()
    }
    pub fn slot_member(&self, id: &str) -> Option<(&Slot, &SlotMember)> {
        self.content.slot_member(id)
    }
    pub fn control_shape(&self, id: &str) -> Option<&ControlShape> {
        match self.slot_member(id)?.1 {
            SlotMember::Control { shape, .. } => Some(shape),
            _ => None,
        }
    }
}

impl DocumentBuilder {
    pub fn skeletal_constraint(&self, id: &str) -> Option<&RigConstraint> {
        self.content.skeletal_constraints.get(id).map(|c| &**c)
    }

    pub(super) fn admit_drawing_records(
        &mut self,
        slots: Vec<Slot>,
        skins: Vec<SkinRecord>,
    ) -> Result<(), Status> {
        let mut targets: HashSet<_> = self
            .content
            .slots
            .ordered()
            .flat_map(|s| &s.members)
            .map(SlotMember::target_id)
            .collect();
        for slot in &slots {
            for member in &slot.members {
                if !targets.insert(member.target_id()) {
                    return Err(Status::error("DUPLICATE_SLOT_MEMBER", member.target_id()));
                }
                if let SlotMember::Control { id, shape, .. } = member {
                    validate_control_shape(id, shape)?;
                }
            }
        }
        for slot in slots {
            self.put_slot(slot);
        }
        for skin in skins {
            self.put_skin(skin);
        }
        Ok(())
    }

    pub fn create_skeletal_constraint(&mut self, constraint: RigConstraint) -> Result<(), Status> {
        self.write(|this| {
            use crate::skeleton::ConstraintKind;
            this.check_new_id(&constraint.id)?;
            let invalid = || Status::error("INVALID_CONSTRAINT", &constraint.name);
            let bones: HashSet<_> = constraint.bones.iter().collect();
            if bones.is_empty() != matches!(constraint.kind, ConstraintKind::Slider { .. })
                || bones.len() != constraint.bones.len()
            {
                return Err(invalid());
            }
            for id in &constraint.bones {
                this.bone(id).ok_or_else(invalid)?;
                this.authoring_unlocked(id)?;
            }
            this.authoring_unlocked(&constraint.target)?;
            match &constraint.kind {
                ConstraintKind::Function { inputs, .. } => {
                    for source in inputs.values() {
                        if let crate::skeleton::SolverSource::LocalRotation { bone } = source {
                            this.bone(bone).ok_or_else(invalid)?;
                            this.authoring_unlocked(bone)?;
                        }
                    }
                }
                ConstraintKind::Slider { source, .. } => {
                    this.motion(&constraint.target).ok_or_else(invalid)?;
                    if let crate::skeleton::SliderSource::Bone { bone, .. } = source {
                        this.bone(bone).ok_or_else(invalid)?;
                        this.authoring_unlocked(bone)?;
                    }
                }
                ConstraintKind::Ik { .. } => {
                    if constraint.bones.len() > 2
                        || (constraint.bones.len() == 2
                            && this
                                .bone(&constraint.bones[1])
                                .and_then(|b| b.parent_id.as_ref())
                                != constraint.bones.first())
                    {
                        return Err(invalid());
                    }
                    let mut target = Some(this.bone(&constraint.target).ok_or_else(invalid)?);
                    while let Some(bone) = target {
                        if bones.contains(&bone.id) {
                            return Err(invalid());
                        }
                        target = bone.parent_id.as_ref().and_then(|id| this.bone(id));
                    }
                }
                ConstraintKind::Physics(_)
                    if constraint.bones.as_slice() != std::slice::from_ref(&constraint.target) =>
                {
                    return Err(invalid())
                }
                ConstraintKind::Path { .. } => {
                    this.slot(&constraint.target).ok_or_else(invalid)?;
                }
                _ => {
                    this.bone(&constraint.target).ok_or_else(invalid)?;
                }
            }
            this.put_skeletal_constraint(constraint);
            Ok(())
        })
    }

    pub fn move_skeletal_constraint(&mut self, id: &str, index: usize) -> Result<(), Status> {
        self.write(|this| {
            let mut order = this.content.skeletal_constraints.order().to_vec();
            let old = order
                .iter()
                .position(|key| key == id)
                .ok_or_else(|| Status::error("MISSING_RIG_CONSTRAINT", id))?;
            if index >= order.len() {
                return Err(Status::error("INVALID_CONSTRAINT_ORDER", id));
            }
            this.authoring_unlocked(id)?;
            if old != index {
                let moved = order.remove(old);
                order.insert(index, moved);
                this.reorder(RecordDomain::SkeletalConstraint, order)?;
            }
            Ok(())
        })
    }

    pub fn remove_skeletal_constraint(
        &mut self,
        id: &str,
        remove_references: bool,
    ) -> Result<(), Status> {
        self.write(|this| {
            let record = this
                .content
                .skeletal_constraints
                .get(id)
                .ok_or_else(|| Status::error("MISSING_RIG_CONSTRAINT", id))?;
            for object in record.bones.iter().chain([&record.target, &record.id]) {
                this.authoring_unlocked(object)?;
            }
            let memberships: Vec<_> = this
                .content
                .skins
                .ordered()
                .filter(|skin| skin.constraints.iter().flatten().any(|c| c == id))
                .map(|s| s.skin.id.clone())
                .collect();
            let motions: Vec<_> = this
                .motion_order()
                .iter()
                .filter(|m| {
                    this.motion(m)
                        .is_some_and(|clip| clip.all_tracks().any(|t| t.targets_constraint(id)))
                })
                .cloned()
                .collect();
            if !remove_references && (!memberships.is_empty() || !motions.is_empty()) {
                return Err(Status::error("CONSTRAINT_IN_USE", id));
            }
            for key in memberships {
                let skin = this.content.skins.get(&key).unwrap();
                let constraints = skin
                    .constraints
                    .iter()
                    .flatten()
                    .filter(|c| *c != id)
                    .cloned()
                    .collect();
                this.set_skin_activation(
                    &key,
                    skin.bones.clone().unwrap_or_default(),
                    constraints,
                )?;
            }
            for key in motions {
                let mut clip = this.motion(&key).unwrap().clone();
                this.authoring_unlocked(&key)?;
                let mut removed = HashSet::new();
                for track in clip
                    .all_tracks()
                    .filter(|track| track.targets_constraint(id))
                {
                    this.authoring_unlocked(track.id())?;
                    for key in track.keys() {
                        this.authoring_unlocked(key.id)?;
                    }
                    removed.insert(track.id().to_owned());
                }
                clip.track_order.retain(|track| !removed.contains(track));
                let channels = Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels);
                channels.scalars.retain(|t| !removed.contains(&t.id));
                channels.physics_resets.remove(id);
                this.replace_authored_motion(clip)?;
            }
            this.content.skeletal_constraints.remove(id);
            this.touched
                .entry(RecordDomain::SkeletalConstraint)
                .or_default()
                .insert(id.into());
            this.clear_owned_editor_objects(&[id.into()]);
            this.content.invalidate_rig_projection();
            Ok(())
        })
    }

    pub fn replace_skeletal_constraint(&mut self, constraint: RigConstraint) -> Result<(), Status> {
        self.write(|this| {
            let previous = this
                .content
                .skeletal_constraints
                .get(&constraint.id)
                .ok_or_else(|| Status::error("MISSING_RIG_CONSTRAINT", &constraint.id))?;
            this.authoring_unlocked(&constraint.id)?;
            for id in previous
                .bones
                .iter()
                .chain(&constraint.bones)
                .chain([&previous.target, &constraint.target])
            {
                this.authoring_unlocked(id)?;
            }
            this.put_skeletal_constraint(constraint);
            Ok(())
        })
    }

    pub(super) fn put_skeletal_constraint(&mut self, constraint: RigConstraint) {
        let id = constraint.id.clone();
        if self.skeletal_constraint(&id) != Some(&constraint) {
            self.content
                .skeletal_constraints
                .insert(id.clone(), constraint.into());
            self.touched
                .entry(RecordDomain::SkeletalConstraint)
                .or_default()
                .insert(id);
            self.content.invalidate_rig_projection();
        }
    }

    pub fn slot(&self, id: &str) -> Option<&Slot> {
        self.content.slots.get(id)
    }
    pub fn skin(&self, id: &str) -> Option<&Skin> {
        self.content.skins.get(id).map(|record| &record.skin)
    }
    pub fn slot_member(&self, id: &str) -> Option<(&Slot, &SlotMember)> {
        self.content.slot_member(id)
    }

    pub fn create_slot(&mut self, slot: Slot) -> Result<(), Status> {
        self.write(|this| {
            this.check_new_id(&slot.id)?;
            if !slot.members.is_empty() {
                return Err(Status::error("USE_SLOT_MEMBER_EDIT", &slot.id));
            }
            if this.bone(&slot.bone_id).is_none() {
                return Err(Status::error("MISSING_BONE", &slot.bone_id));
            }
            this.authoring_unlocked(&slot.bone_id)?;
            for placeholder in &slot.placeholders {
                this.check_new_id(&placeholder.id)?;
            }
            this.put_slot(slot);
            Ok(())
        })
    }

    pub(super) fn prepare_slot_setup_payload(
        &self,
        ids: &std::collections::BTreeSet<String>,
    ) -> Result<Option<crate::evaluation::PreparedEvaluation>, Status> {
        if !self.content.slots.shares_order(&self.base.content.slots) {
            return Ok(None);
        }
        let mut order_changed = false;
        let mut edits = Vec::with_capacity(ids.len());
        for id in ids {
            let Some((old, new)) = self.base.slot(id).zip(self.slot(id)) else {
                return Ok(None);
            };
            if old.id != new.id
                || old.name != new.name
                || old.bone_id != new.bone_id
                || old.placeholders != new.placeholders
                || old.members != new.members
                || old.legacy_attachment_ties != new.legacy_attachment_ties
            {
                return Ok(None);
            }
            order_changed |= old.draw_order != new.draw_order;
            edits.push(new);
        }
        let Ok(base) = self.base.prepared_evaluation() else {
            return Ok(None);
        };
        let Some(rig) = &base.rig else {
            return Ok(None);
        };
        let mut prepared = base.with_rig(rig.with_slot_setup(edits)?);
        if order_changed {
            prepared.refresh_draw_group_bounds(&self.content.model());
        }
        Ok(Some(prepared))
    }

    pub fn replace_slot(&mut self, slot: Slot) -> Result<(), Status> {
        self.write(|this| {
            let old = this
                .slot(&slot.id)
                .ok_or_else(|| Status::error("MISSING_RIG_SLOT", &slot.id))?;
            if old.members != slot.members {
                return Err(Status::error("USE_SLOT_MEMBER_EDIT", &slot.id));
            }
            if old == &slot {
                return Ok(());
            }
            this.authoring_unlocked(&slot.id)?;
            if old.bone_id != slot.bone_id {
                this.authoring_unlocked(&slot.bone_id)?;
            }
            for placeholder in &slot.placeholders {
                match old
                    .placeholders
                    .iter()
                    .find(|previous| previous.id == placeholder.id)
                {
                    Some(previous) if previous != placeholder => {
                        this.authoring_unlocked(&placeholder.id)?
                    }
                    Some(_) => (),
                    None => this.check_new_id(&placeholder.id)?,
                }
            }
            let removed: Vec<_> = old
                .placeholders
                .iter()
                .filter(|previous| !slot.placeholders.iter().any(|next| next.id == previous.id))
                .map(|p| p.id.clone())
                .collect();
            for id in &removed {
                this.authoring_unlocked(id)?;
            }
            this.clear_owned_editor_objects(&removed);
            this.put_slot(slot);
            Ok(())
        })
    }

    pub fn move_slot(&mut self, id: &str, index: usize) -> Result<(), Status> {
        self.write(|this| {
            this.authoring_unlocked(id)?;
            let mut order = this.content.slots.order().to_vec();
            order.sort_by_key(|key| this.slot(key).unwrap().draw_order);
            let old = order
                .iter()
                .position(|slot| slot == id)
                .ok_or_else(|| Status::error("MISSING_RIG_SLOT", id))?;
            if index >= order.len() {
                return Err(Status::error("INVALID_DRAW_ORDER", id));
            }
            if old != index {
                let mut priorities: Vec<_> = order
                    .iter()
                    .map(|key| this.slot(key).unwrap().draw_order)
                    .collect();
                for i in 1..priorities.len() {
                    if priorities[i] <= priorities[i - 1] {
                        priorities[i] = priorities[i - 1]
                            .checked_add(1)
                            .ok_or_else(|| Status::error("INVALID_DRAW_ORDER", id))?;
                    }
                }
                // Keep storage order compatible with indexed Slot APIs.
                order.remove(old);
                order.insert(index, id.to_owned());
                for (key, value) in order.iter().zip(priorities) {
                    let mut slot = this.slot(key).unwrap().clone();
                    if slot.draw_order != value {
                        this.authoring_unlocked(key)?;
                        slot.draw_order = value;
                        this.put_slot(slot);
                    }
                }
                this.content.slots.set_order(order)?;
                this.content.invalidate_rig_projection();
                this.touched
                    .entry(RecordDomain::Slot)
                    .or_default()
                    .insert(id.into());
                this.content.invalidate_rig_projection();
            }
            Ok(())
        })
    }

    pub fn remove_slot(&mut self, id: &str) -> Result<(), Status> {
        self.write(|this| {
            use crate::evaluation::EvaluationModel;
            this.authoring_unlocked(id)?;
            let slot = this
                .slot(id)
                .ok_or_else(|| Status::error("MISSING_RIG_SLOT", id))?;
            let model = this.content.model();
            let rig = model.rig().expect("admitted skeleton");
            if !slot.members.is_empty()
                || rig
                    .skins
                    .iter()
                    .flat_map(|skin| &skin.entries)
                    .any(|entry| entry.slot_id == id)
                || rig.constraints.iter().any(|constraint| {
                    matches!(
                        constraint.kind,
                        crate::skeleton::ConstraintKind::Path { .. }
                    ) && constraint.target == id
                })
                || rig.members().filter_map(|member| member.control()).any(|shape| {
                    matches!(&shape.kind, ControlKind::Clipping { end_slot: Some(end), .. } if end == id)
                })
                || model.skeletal_motions().any(|motion| {
                    motion
                        .channels
                        .attachments
                        .iter()
                        .any(|track| track.slot == id)
                        || motion
                            .channels
                            .scalars
                            .iter()
                            .any(|track| track.target == id)
                })
            {
                return Err(Status::error("SLOT_IN_USE", id));
            }
            let mut removed = vec![id.into()];
            for p in &slot.placeholders {
                this.authoring_unlocked(&p.id)?;
                removed.push(p.id.clone());
            }
            this.remove_slot_draw_keys(id)?;
            this.content.slots.remove(id);
            this.touched
                .entry(RecordDomain::Slot)
                .or_default()
                .insert(id.into());
            this.clear_owned_editor_objects(&removed);
            this.content.invalidate_rig_projection();
            Ok(())
        })
    }

    pub(super) fn put_slot(&mut self, slot: Slot) {
        self.touched
            .entry(RecordDomain::Slot)
            .or_default()
            .insert(slot.id.clone());
        self.content.slots.insert(slot.id.clone(), slot);
        self.content.invalidate_rig_projection();
    }

    pub fn create_skin(&mut self, skin: Skin) -> Result<(), Status> {
        self.write(|this| {
            this.check_new_id(&skin.id)?;
            if this.content.skins.order().is_empty() {
                Arc::make_mut(&mut this.content.skin_settings).default_skin_id =
                    Some(skin.id.clone());
                this.roots_touched.insert(RootDomain::SkinSettings);
            }
            this.put_skin(SkinRecord {
                skin,
                bones: None,
                constraints: None,
            });
            Ok(())
        })
    }

    pub fn replace_skin(&mut self, skin: Skin) -> Result<(), Status> {
        self.write(|this| {
            let mut record = this
                .content
                .skins
                .get(&skin.id)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_RIG_SKIN", &skin.id))?;
            if record.skin == skin {
                return Ok(());
            }
            this.authoring_unlocked(&skin.id)?;
            record.skin = skin;
            this.put_skin(record);
            Ok(())
        })
    }

    pub fn set_skin_activation(
        &mut self,
        id: &str,
        bones: Vec<String>,
        constraints: Vec<String>,
    ) -> Result<(), Status> {
        self.write(|this| {
            this.authoring_unlocked(id)?;
            let mut record = this
                .content
                .skins
                .get(id)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_RIG_SKIN", id))?;
            if let Some(id) = constraints
                .iter()
                .find(|id| this.content.skeletal_constraints.get(id).is_none())
            {
                return Err(Status::error("MISSING_RIG_CONSTRAINT", id));
            }
            this.check_skin_activation_locks(&record, &bones, &constraints)?;
            record.bones = (!bones.is_empty()).then_some(bones);
            record.constraints = (!constraints.is_empty()).then_some(constraints);
            this.put_skin(record);
            Ok(())
        })
    }

    fn check_skin_activation_locks(
        &self,
        previous: &SkinRecord,
        bones: &[String],
        constraints: &[String],
    ) -> Result<(), Status> {
        if !self
            .editor_state()
            .objects
            .values()
            .any(|flags| flags.locked)
        {
            return Ok(());
        }
        fn changed_members<'a>(before: Option<&'a [String]>, after: &'a [String]) -> Vec<&'a str> {
            let before: BTreeSet<_> = before
                .unwrap_or_default()
                .iter()
                .map(String::as_str)
                .collect();
            let after = after.iter().map(String::as_str).collect();
            before.symmetric_difference(&after).copied().collect()
        }
        let changed_bones = changed_members(previous.bones.as_deref(), bones);
        let changed_constraints = changed_members(previous.constraints.as_deref(), constraints);
        let constraint_targets = changed_constraints
            .into_iter()
            .filter_map(|id| self.content.skeletal_constraints.get(id))
            .flat_map(|c| c.bones.iter().chain([&c.target]).map(String::as_str));
        let parts: BTreeSet<_> = changed_bones
            .into_iter()
            .chain(constraint_targets)
            .filter_map(|id| {
                // Path constraints target a Slot. Other targets are Bones.
                let bone = self.slot(id).map_or(id, |slot| slot.bone_id.as_str());
                self.content
                    .bones
                    .get(bone)
                    .map(|record| record.part_id.as_str())
            })
            .collect();
        let model = self.content.model();
        for part in parts {
            model.authoring_unlocked(part)?;
        }
        Ok(())
    }

    pub(super) fn put_skin(&mut self, record: SkinRecord) {
        let id = record.skin.id.clone();
        if self.content.skins.get(&id) != Some(&record) {
            self.touched
                .entry(RecordDomain::Skin)
                .or_default()
                .insert(id.clone());
            self.content.skins.insert(id, record);
            self.content.invalidate_rig_projection();
        }
    }

    pub fn set_default_skin(&mut self, skin: Option<String>) -> Result<(), Status> {
        self.write(|this| {
            if let Some(id) = &skin {
                if this.skin(id).is_none() {
                    return Err(Status::error("MISSING_RIG_SKIN", id));
                }
            }
            let rig = Arc::make_mut(&mut this.content.skin_settings);
            if rig.default_skin_id != skin {
                rig.default_skin_id = skin;
                this.roots_touched.insert(RootDomain::SkinSettings);
                this.content.invalidate_rig_projection();
            }
            Ok(())
        })
    }

    pub fn remove_skin(&mut self, id: &str) -> Result<(), Status> {
        self.write(|this| {
            this.authoring_unlocked(id)?;
            if this.skin(id).is_none() {
                return Err(Status::error("MISSING_RIG_SKIN", id));
            }
            let rig = &this.content.skin_settings;
            if rig.default_skin_id.as_deref() == Some(id)
                || rig.setup_skins.iter().any(|skin| skin == id)
            {
                return Err(Status::error("SKIN_IN_USE", id));
            }
            this.content.skins.remove(id);
            this.touched
                .entry(RecordDomain::Skin)
                .or_default()
                .insert(id.into());
            this.clear_owned_editor_objects(&[id.into()]);
            this.content.invalidate_rig_projection();
            Ok(())
        })
    }

    pub fn set_setup_skins(&mut self, skins: Vec<String>) -> Result<(), Status> {
        self.write(|this| {
            for id in &skins {
                if this.skin(id).is_none() {
                    return Err(Status::error("MISSING_RIG_SKIN", id));
                }
            }
            let rig = Arc::make_mut(&mut this.content.skin_settings);
            if rig.setup_skins != skins {
                rig.setup_skins = skins;
                this.roots_touched.insert(RootDomain::SkinSettings);
                this.content.invalidate_rig_projection();
            }
            Ok(())
        })
    }

    pub fn add_mesh_member(&mut self, slot: &str, mesh: &str) -> Result<(), Status> {
        self.write(|this| {
            if this.content.slot_member(mesh).is_some() {
                return Err(Status::error("MESH_ALREADY_OWNED_BY_SLOT", mesh));
            }
            this.authoring_unlocked(slot)?;
            this.authoring_unlocked(mesh)?;
            let name = this
                .mesh(mesh)
                .ok_or_else(|| Status::error("MISSING_MESH", mesh))?
                .name
                .clone();
            this.put_member(
                slot,
                SlotMember::Mesh {
                    mesh_id: mesh.into(),
                    name,
                    region: false,
                    sequence: None,
                    timeline_source: None,
                },
            )
        })
    }

    pub fn create_control_shape(
        &mut self,
        slot: &str,
        id: String,
        name: String,
        mut shape: ControlShape,
        weights: Option<Vec<crate::skeleton::WeightedVertex>>,
    ) -> Result<(), Status> {
        self.write(|this| {
            this.check_new_id(&id)?;
            this.authoring_unlocked(slot)?;
            admit_control_shape(&id, &mut shape, weights)?;
            validate_control_shape(&id, &shape)?;
            this.put_member(slot, SlotMember::Control { id, name, shape })
        })
    }

    pub fn move_mesh_to_slot(&mut self, id: &str, slot: &str) -> Result<(), Status> {
        self.write(|this| {
            use crate::evaluation::EvaluationModel;
            let (owner, member) = this
                .content
                .slot_member(id)
                .ok_or_else(|| Status::error("MISSING_RIG_ATTACHMENT", id))?;
            if member.mesh_id().is_none() {
                return Err(Status::error("MISSING_MESH", id));
            }
            if owner.id == slot {
                return Ok(());
            }
            let model = this.content.model();
            let rig = model.rig().expect("slot member has a skeleton");
            if !rig.can_transfer_member(member, model.member_has_animated_positions(member)) {
                return Err(Status::error("MESH_ALREADY_OWNED_BY_SLOT", id));
            }
            for id in [id, &owner.id, slot] {
                this.authoring_unlocked(id)?;
            }
            let member = member.clone();
            this.remove_slot_members(&[id.into()]);
            this.put_member(slot, member)
        })
    }

    pub fn update_control_shape(
        &mut self,
        id: &str,
        mut shape: ControlShape,
        weights: Option<Vec<crate::skeleton::WeightedVertex>>,
    ) -> Result<(), Status> {
        self.write(|this| {
            use crate::evaluation::EvaluationModel;
            let (slot, member) = this
                .content
                .slot_member(id)
                .ok_or_else(|| Status::error("MISSING_CONTROL_ATTACHMENT", id))?;
            let SlotMember::Control {
                name,
                shape: previous,
                ..
            } = member
            else {
                return Err(Status::error("MISSING_CONTROL_ATTACHMENT", id));
            };
            this.authoring_unlocked(id)?;
            this.authoring_unlocked(&slot.id)?;
            if shape.vertex_ids.is_empty() && shape.vertices.len() == previous.vertices.len() {
                shape.vertex_ids.clone_from(&previous.vertex_ids);
            }
            admit_control_shape(id, &mut shape, weights)?;
            let model = this.content.model();
            if model.member_has_animated_positions(member)
                && (previous.vertex_ids != shape.vertex_ids
                    || previous
                        .skinning
                        .as_ref()
                        .map(crate::skeleton::MeshSkinning::packed_layout)
                        != shape
                            .skinning
                            .as_ref()
                            .map(crate::skeleton::MeshSkinning::packed_layout))
            {
                return Err(Status::error("ATTACHMENT_INFLUENCE_LAYOUT_IN_USE", id));
            }
            validate_control_shape(id, &shape)?;
            let slot = slot.id.clone();
            let member = SlotMember::Control {
                id: id.into(),
                name: name.clone(),
                shape,
            };
            this.put_member(&slot, member)
        })
    }

    pub fn remove_control_shape(&mut self, id: &str) -> Result<(), Status> {
        self.remove_unused_slot_member(id, true)
    }

    pub fn release_mesh_from_slot(&mut self, id: &str) -> Result<(), Status> {
        self.remove_unused_slot_member(id, false)
    }

    fn remove_unused_slot_member(&mut self, id: &str, control: bool) -> Result<(), Status> {
        self.write(|this| {
            use crate::evaluation::EvaluationModel;
            let (slot, _) = this
                .content
                .slot_member(id)
                .filter(|(_, member)| matches!(member, SlotMember::Control { .. }) == control)
                .ok_or_else(|| {
                    Status::error(
                        if control {
                            "MISSING_CONTROL_ATTACHMENT"
                        } else {
                            "MISSING_MESH_ATTACHMENT"
                        },
                        id,
                    )
                })?;
            this.authoring_unlocked(id)?;
            this.authoring_unlocked(&slot.id)?;
            let model = this.content.model();
            let rig = model.rig().expect("admitted skeleton");
            if model.slot_member_is_referenced(rig, id) {
                let code = if control {
                    "CONTROL_ATTACHMENT_IN_USE"
                } else {
                    "MESH_ATTACHMENT_IN_USE"
                };
                return Err(Status::error(code, id));
            }
            this.remove_slot_members(&[id.into()]);
            Ok(())
        })
    }

    pub(super) fn remove_slot_members(&mut self, ids: &[String]) {
        let removed: HashSet<_> = ids.iter().map(String::as_str).collect();
        let slots: Vec<_> = self
            .content
            .slots
            .ordered()
            .filter(|s| s.members.iter().any(|m| removed.contains(m.target_id())))
            .cloned()
            .collect();
        let mut controls = Vec::new();
        for mut slot in slots {
            slot.members.retain(|member| {
                let keep = !removed.contains(member.target_id());
                if !keep && matches!(member, SlotMember::Control { .. }) {
                    controls.push(member.target_id().to_owned());
                }
                keep
            });
            self.put_slot(slot);
        }
        self.clear_owned_editor_objects(&controls);
    }

    /// Replace the sequence frames for a Mesh in a Slot.
    pub fn replace_member_sequence(
        &mut self,
        id: &str,
        sequence: AttachmentSequence,
    ) -> Result<(), Status> {
        self.set_member_sequence(id, Some(sequence))
    }

    pub(super) fn set_member_sequence(
        &mut self,
        id: &str,
        sequence: Option<AttachmentSequence>,
    ) -> Result<(), Status> {
        self.write(|this| {
            let (slot, member) = this
                .content
                .slot_member(id)
                .ok_or_else(|| Status::error("MISSING_MESH_ATTACHMENT", id))?;
            let mut member = member.clone();
            let SlotMember::Mesh {
                sequence: current, ..
            } = &mut member
            else {
                return Err(Status::error("MISSING_MESH_ATTACHMENT", id));
            };
            *current = sequence;
            let slot = slot.id.clone();
            this.put_member(&slot, member)
        })
    }

    fn put_member(&mut self, slot: &str, member: SlotMember) -> Result<(), Status> {
        let mut slot = self
            .slot(slot)
            .cloned()
            .ok_or_else(|| Status::error("MISSING_RIG_SLOT", slot))?;
        match slot
            .members
            .iter_mut()
            .find(|m| m.target_id() == member.target_id())
        {
            Some(previous) if previous == &member => return Ok(()),
            Some(previous) => *previous = member,
            None => slot.members.push(member),
        }
        self.put_slot(slot);
        Ok(())
    }
}

fn admit_control_shape(
    id: &str,
    shape: &mut ControlShape,
    weights: Option<Vec<crate::skeleton::WeightedVertex>>,
) -> Result<(), Status> {
    if shape.vertex_ids.is_empty() {
        shape.vertex_ids = (1..=shape.vertices.len() as u32).collect();
    }
    if shape.vertex_ids.len() != shape.vertices.len()
        || shape.vertex_ids.iter().collect::<HashSet<_>>().len() != shape.vertex_ids.len()
    {
        return Err(Status::error("INVALID_CONTROL_VERTEX_IDS", id));
    }
    if let Some(weights) = weights {
        if shape.skinning.is_some() {
            return Err(Status::error("DUPLICATE_CONTROL_SKINNING", id));
        }
        shape.skinning = Some(weights.into());
    }
    Ok(())
}

fn validate_control_shape(id: &str, shape: &ControlShape) -> Result<(), Status> {
    use crate::skeleton::ControlKind;
    let valid = match shape.kind {
        ControlKind::Point { rotation } => shape.vertices.len() == 1 && rotation.is_finite(),
        ControlKind::BoundingBox | ControlKind::Clipping { .. } => shape.vertices.len() >= 3,
        ControlKind::Path { .. } => true, // Path segments are validated by the constraint compiler.
    };
    if valid {
        Ok(())
    } else {
        Err(Status::error("INVALID_CONTROL_ATTACHMENT", id))
    }
}
