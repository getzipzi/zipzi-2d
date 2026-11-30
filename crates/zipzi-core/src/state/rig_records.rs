use super::*;
use crate::skeleton::{
    Attachment, AttachmentSequence, ControlShape, RigAttachmentRecord, RigConstraint, Skeleton,
    Skin, SkinRecord, SkinSettings, Slot,
};
use std::collections::HashSet;

#[derive(Debug)]
pub(super) struct RigAttachmentProjection {
    attachments: crate::SharedVec<Attachment>,
    controls: Arc<BTreeMap<String, ControlShape>>,
    sequences: Arc<BTreeMap<String, AttachmentSequence>>,
    timeline_sources: BTreeMap<String, String>,
    regions: Vec<String>,
}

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
        let attachments = self.rig_attachment_projection.get_or_init(|| {
            let mut projected = RigAttachmentProjection {
                attachments: Default::default(),
                controls: Default::default(),
                sequences: Default::default(),
                timeline_sources: Default::default(),
                regions: Vec::new(),
            };
            for record in self.rig_attachments.ordered() {
                let id = &record.attachment.id;
                if let Some(control) = &record.control {
                    Arc::make_mut(&mut projected.controls).insert(id.clone(), control.clone());
                }
                if let Some(sequence) = &record.sequence {
                    Arc::make_mut(&mut projected.sequences).insert(id.clone(), sequence.clone());
                }
                if let Some(source) = &record.timeline_source {
                    projected
                        .timeline_sources
                        .insert(id.clone(), source.clone());
                }
                if record.region {
                    projected.regions.push(id.clone());
                }
                projected.attachments.push(record.attachment.clone());
            }
            projected
        });
        view.region_attachments.clone_from(&attachments.regions);
        view.attachments = attachments.attachments.clone();
        view.controls = attachments.controls.clone();
        view.sequences = attachments.sequences.clone();
        view.timeline_sources
            .clone_from(&attachments.timeline_sources);
    }

    pub(super) fn invalidate_rig_attachment_projection(&mut self) {
        if let Some(cache) = Arc::get_mut(&mut self.rig_attachment_projection) {
            cache.take();
        } else {
            self.rig_attachment_projection = Arc::default();
        }
        self.invalidate_rig_projection();
    }
}

impl DocumentState {
    pub fn skeletal_constraint(&self, id: &str) -> Option<&RigConstraint> {
        self.content.skeletal_constraints.get(id)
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
    pub fn rig_attachment(&self, id: &str) -> Option<&Attachment> {
        self.rig_attachment_record(id)
            .map(|record| &record.attachment)
    }
    pub fn rig_attachment_record(&self, id: &str) -> Option<&RigAttachmentRecord> {
        self.content.rig_attachments.get(id)
    }
    pub fn rig_attachment_order(&self) -> &[String] {
        self.content.rig_attachments.order()
    }
    pub fn control_attachment(&self, id: &str) -> Option<&ControlShape> {
        self.rig_attachment_record(id)?.control.as_ref()
    }
}

impl DocumentBuilder {
    pub(super) fn admit_legacy_attachments(
        &mut self,
        skeleton: &mut Skeleton,
    ) -> Result<Vec<RigAttachmentRecord>, Status> {
        let controls = Arc::make_mut(&mut skeleton.controls);
        let sequences = Arc::make_mut(&mut skeleton.sequences);
        let regions: HashSet<_> = skeleton.region_attachments.iter().collect();
        let attachments = std::mem::take(&mut skeleton.attachments)
            .into_iter()
            .map(|mut attachment| {
                let id = &attachment.id;
                let mut control = controls.remove(id);
                if let Some(shape) = &mut control {
                    admit_control_shape(id, shape, attachment.weights.take())?;
                } else if attachment.mesh_id.is_empty() {
                    return Err(Status::error("MISSING_CONTROL_ATTACHMENT", id));
                } else if let Some(weights) = attachment.weights.take() {
                    let mesh = self
                        .meshes_mut(&attachment.mesh_id)
                        .ok_or_else(|| Status::error("MISSING_MESH", &attachment.mesh_id))?;
                    let skinning = crate::skeleton::MeshSkinning::from(weights);
                    if mesh
                        .skinning
                        .as_deref()
                        .is_some_and(|existing| *existing != skinning)
                    {
                        return Err(Status::error("DUPLICATE_MESH_SKINNING", &mesh.id));
                    }
                    mesh.skinning = Some(Arc::new(skinning));
                }
                Ok(RigAttachmentRecord {
                    control,
                    sequence: sequences.remove(id),
                    timeline_source: skeleton.timeline_sources.remove(id),
                    region: regions.contains(id),
                    attachment,
                })
            })
            .collect::<Result<_, Status>>()?;
        if let Some(id) = skeleton.timeline_sources.keys().next() {
            return Err(Status::error(
                "INVALID_RIG",
                format!("Unknown linked attachment: {id}"),
            ));
        }
        Ok(attachments)
    }

    pub(super) fn admit_drawing_records(
        &mut self,
        slots: Vec<Slot>,
        skins: Vec<SkinRecord>,
        attachments: Vec<RigAttachmentRecord>,
    ) -> Result<(), Status> {
        for slot in slots {
            self.put_slot(slot);
        }
        for skin in skins {
            self.put_skin(skin);
        }
        for record in attachments {
            let attachment = &record.attachment;
            if attachment.weights.is_some()
                || (attachment.mesh_id.is_empty() != record.control.is_some())
            {
                return Err(Status::error("INVALID_RIG_ATTACHMENT", &attachment.id));
            }
            if let Some(shape) = &record.control {
                validate_control_shape(&attachment.id, shape)?;
            }
            self.put_rig_attachment(record);
        }
        Ok(())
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
        if self.content.skeletal_constraints.get(&id) != Some(&constraint) {
            self.content
                .skeletal_constraints
                .insert(id.clone(), constraint);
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
    pub fn rig_attachment(&self, id: &str) -> Option<&Attachment> {
        self.content
            .rig_attachments
            .get(id)
            .map(|record| &record.attachment)
    }

    pub fn create_slot(&mut self, slot: Slot) -> Result<(), Status> {
        self.write(|this| {
            this.check_new_id(&slot.id)?;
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

    pub fn replace_slot(&mut self, slot: Slot) -> Result<(), Status> {
        self.write(|this| {
            let old = this
                .slot(&slot.id)
                .ok_or_else(|| Status::error("MISSING_RIG_SLOT", &slot.id))?;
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
            if this
                .content
                .rig_attachments
                .ordered()
                .any(|a| a.attachment.slot_id == id)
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

    fn put_slot(&mut self, slot: Slot) {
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

    fn put_skin(&mut self, record: SkinRecord) {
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

    pub fn create_rig_attachment(
        &mut self,
        mut attachment: Attachment,
        mut control: Option<ControlShape>,
    ) -> Result<(), Status> {
        self.write(|this| {
            this.check_new_id(&attachment.id)?;
            this.authoring_unlocked(&attachment.slot_id)?;
            if !attachment.mesh_id.is_empty() {
                this.authoring_unlocked(&attachment.mesh_id)?;
                if control.is_some() || attachment.weights.is_some() {
                    return Err(Status::error("INVALID_RIG_ATTACHMENT", &attachment.id));
                }
            } else if let Some(shape) = &mut control {
                admit_control_shape(&attachment.id, shape, attachment.weights.take())?;
                validate_control_shape(&attachment.id, shape)?;
            } else {
                return Err(Status::error("INVALID_RIG_ATTACHMENT", &attachment.id));
            }
            this.put_rig_attachment(RigAttachmentRecord {
                region: false,
                attachment,
                control,
                sequence: None,
                timeline_source: None,
            });
            Ok(())
        })
    }

    pub fn move_rig_attachment(&mut self, id: &str, slot: &str) -> Result<(), Status> {
        self.write(|this| {
            use crate::evaluation::EvaluationModel;
            let mut record = this
                .content
                .rig_attachments
                .get(id)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_RIG_ATTACHMENT", id))?;
            if record.attachment.slot_id == slot {
                return Ok(());
            }
            let model = this.content.model();
            let rig = model.rig().expect("attachment has a skeleton");
            if !rig.can_transfer_attachment(
                &record.attachment,
                model.attachment_has_animated_positions(rig, &record.attachment),
            ) {
                return Err(Status::error(
                    "MESH_ALREADY_OWNED_BY_SLOT",
                    &record.attachment.mesh_id,
                ));
            }
            for id in [
                id,
                &record.attachment.slot_id,
                slot,
                &record.attachment.mesh_id,
            ] {
                this.authoring_unlocked(id)?;
            }
            record.attachment.slot_id = slot.into();
            this.put_rig_attachment(record);
            Ok(())
        })
    }

    pub fn update_control_attachment(
        &mut self,
        id: &str,
        mut shape: ControlShape,
        weights: Option<Vec<crate::skeleton::WeightedVertex>>,
    ) -> Result<(), Status> {
        self.write(|this| {
            use crate::evaluation::EvaluationModel;
            let mut record = this
                .content
                .rig_attachments
                .get(id)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_RIG_ATTACHMENT", id))?;
            this.authoring_unlocked(id)?;
            this.authoring_unlocked(&record.attachment.slot_id)?;
            let previous = record
                .control
                .as_ref()
                .ok_or_else(|| Status::error("MISSING_CONTROL_ATTACHMENT", id))?;
            if shape.vertex_ids.is_empty() && shape.vertices.len() == previous.vertices.len() {
                shape.vertex_ids.clone_from(&previous.vertex_ids);
            }
            admit_control_shape(id, &mut shape, weights)?;
            let model = this.content.model();
            let rig = model.rig().expect("admitted skeleton");
            if model.attachment_has_animated_positions(rig, &record.attachment)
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
            record.control = Some(shape);
            this.put_rig_attachment(record);
            Ok(())
        })
    }

    pub fn remove_control_attachment(&mut self, id: &str) -> Result<(), Status> {
        self.remove_unused_rig_attachment(id, true)
    }

    pub fn remove_mesh_attachment(&mut self, id: &str) -> Result<(), Status> {
        self.remove_unused_rig_attachment(id, false)
    }

    fn remove_unused_rig_attachment(&mut self, id: &str, control: bool) -> Result<(), Status> {
        self.write(|this| {
            use crate::evaluation::EvaluationModel;
            let record = this
                .content
                .rig_attachments
                .get(id)
                .filter(|record| record.control.is_some() == control)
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
            this.authoring_unlocked(&record.attachment.slot_id)?;
            if !record.attachment.mesh_id.is_empty() {
                this.authoring_unlocked(&record.attachment.mesh_id)?;
            }
            let model = this.content.model();
            let rig = model.rig().expect("admitted skeleton");
            if model.rig_attachment_is_referenced(rig, id) {
                let code = if record.control.is_some() {
                    "CONTROL_ATTACHMENT_IN_USE"
                } else {
                    "MESH_ATTACHMENT_IN_USE"
                };
                return Err(Status::error(code, id));
            }
            this.remove_rig_attachment_records(&[id.into()]);
            Ok(())
        })
    }

    pub(super) fn remove_rig_attachment_records(&mut self, ids: &[String]) {
        self.content.rig_attachments.remove_many(ids);
        self.touched
            .entry(RecordDomain::RigAttachment)
            .or_default()
            .extend(ids.iter().cloned());
        self.clear_owned_editor_objects(ids);
        self.content.invalidate_rig_attachment_projection();
    }

    /// Replace frame data and image references while retaining the attachment identity.
    pub fn replace_attachment_sequence(
        &mut self,
        id: &str,
        sequence: AttachmentSequence,
    ) -> Result<(), Status> {
        self.write(|this| {
            let mut record = this
                .content
                .rig_attachments
                .get(id)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_RIG_ATTACHMENT", id))?;
            record.sequence = Some(sequence);
            this.put_rig_attachment(record);
            Ok(())
        })
    }

    fn put_rig_attachment(&mut self, record: RigAttachmentRecord) {
        let id = record.attachment.id.clone();
        if self.content.rig_attachments.get(&id) != Some(&record) {
            self.touched
                .entry(RecordDomain::RigAttachment)
                .or_default()
                .insert(id.clone());
            self.content.rig_attachments.insert(id, record);
            self.content.invalidate_rig_attachment_projection();
        }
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
        ControlKind::BoundingBox => shape.vertices.len() >= 3,
        ControlKind::Path { .. } => true, // Path segments are validated by the constraint compiler.
    };
    if valid {
        Ok(())
    } else {
        Err(Status::error("INVALID_CONTROL_ATTACHMENT", id))
    }
}
