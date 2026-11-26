use super::*;
use crate::skeleton::{
    Attachment, AttachmentSequence, ControlShape, Rig, RigAttachmentRecord, Skin, SkinRecord, Slot,
};
use std::collections::HashSet;

#[derive(Debug)]
pub(super) struct RigAttachmentProjection {
    attachments: crate::SharedVec<Attachment>,
    controls: Arc<BTreeMap<String, ControlShape>>,
    sequences: Arc<BTreeMap<String, AttachmentSequence>>,
    timeline_sources: BTreeMap<String, String>,
}

impl Content {
    pub(super) fn project_rig_records(&self, view: &mut Rig) {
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
                controls: view.controls.clone(),
                sequences: view.sequences.clone(),
                timeline_sources: view.timeline_sources.clone(),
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
                projected.attachments.push(record.attachment.clone());
            }
            projected
        });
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
    /// Admission path for imports, including legacy native documents.
    pub(super) fn admit_rig_records(&mut self, rig: Option<&mut Rig>) -> Result<(), Status> {
        let mut slots = Vec::new();
        let mut skins = Vec::new();
        let mut attachments = Vec::new();
        if let Some(rig) = rig {
            slots = std::mem::take(&mut rig.slots)
                .into_iter()
                .map(|slot| (slot.id.clone(), slot))
                .collect();
            skins = std::mem::take(&mut rig.skins)
                .into_iter()
                .map(|skin| {
                    let id = skin.id.clone();
                    let record = SkinRecord {
                        bones: rig.skin_bones.remove(&id),
                        constraints: rig.skin_constraints.remove(&id),
                        skin,
                    };
                    (id, record)
                })
                .collect();
            let controls = Arc::make_mut(&mut rig.controls);
            let sequences = Arc::make_mut(&mut rig.sequences);
            attachments = std::mem::take(&mut rig.attachments)
                .into_iter()
                .map(|mut attachment| {
                    let id = attachment.id.clone();
                    let mut control = controls.remove(&id);
                    if let Some(shape) = &mut control {
                        admit_control_shape(&id, shape, attachment.weights.take())?;
                    } else if attachment.mesh_id.is_empty() {
                        return Err(Status::error("MISSING_CONTROL_ATTACHMENT", &id));
                    }
                    let record = RigAttachmentRecord {
                        control,
                        sequence: sequences.remove(&id),
                        timeline_source: rig.timeline_sources.remove(&id),
                        attachment,
                    };
                    Ok((id, record))
                })
                .collect::<Result<_, _>>()?;
        }

        // Placeholder identities belong to their Slot, even though the wire
        // represents them inline. Retain editor flags for surviving identities.
        let remaining: HashSet<_> = slots
            .iter()
            .flat_map(|(id, slot)| {
                std::iter::once(id.as_str()).chain(slot.placeholders.iter().map(|p| p.id.as_str()))
            })
            .chain(skins.iter().map(|(id, _)| id.as_str()))
            .chain(attachments.iter().map(|(id, _)| id.as_str()))
            .collect();
        let removed: Vec<_> = self
            .content
            .slots
            .ordered()
            .flat_map(|slot| {
                std::iter::once(slot.id.as_str())
                    .chain(slot.placeholders.iter().map(|p| p.id.as_str()))
            })
            .chain(self.content.skins.order().iter().map(String::as_str))
            .chain(
                self.content
                    .rig_attachments
                    .order()
                    .iter()
                    .map(String::as_str),
            )
            .filter(|id| !remaining.contains(id))
            .map(str::to_owned)
            .collect();
        self.clear_owned_editor_objects(&removed);
        self.content
            .slots
            .replace_all(slots, self.touched.entry(RecordDomain::Slot).or_default())?;
        self.content
            .skins
            .replace_all(skins, self.touched.entry(RecordDomain::Skin).or_default())?;
        self.content.rig_attachments.replace_all(
            attachments,
            self.touched.entry(RecordDomain::RigAttachment).or_default(),
        )?;
        self.content.invalidate_rig_attachment_projection();
        Ok(())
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

    fn rig_unlocked(&self) -> Result<(), Status> {
        let rig = self
            .content
            .rig
            .as_deref()
            .ok_or_else(|| Status::error("MISSING_RIG", "Create a bone first"))?;
        self.authoring_unlocked(&rig.id)?;
        self.authoring_unlocked(rig.part_id.as_str())
    }

    pub fn create_slot(&mut self, slot: Slot) -> Result<(), Status> {
        self.write(|this| {
            this.rig_unlocked()?;
            this.check_new_id(&slot.id)?;
            if this.bone(&slot.bone_id).is_none() {
                return Err(Status::error("MISSING_BONE", &slot.bone_id));
            }
            this.authoring_unlocked(&slot.bone_id)?;
            for placeholder in &slot.placeholders {
                this.check_new_id(&placeholder.id)?;
            }
            this.extend_skeletal_draw_order(&slot.id)?;
            this.put_slot(slot);
            Ok(())
        })
    }

    pub fn replace_slot(&mut self, slot: Slot) -> Result<(), Status> {
        self.write(|this| {
            this.rig_unlocked()?;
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
            this.rig_unlocked()?;
            this.authoring_unlocked(id)?;
            let mut order = this.content.slots.order().to_vec();
            let old = order
                .iter()
                .position(|slot| slot == id)
                .ok_or_else(|| Status::error("MISSING_RIG_SLOT", id))?;
            if index >= order.len() {
                return Err(Status::error("INVALID_DRAW_ORDER", id));
            }
            if old != index {
                // Other slots retain their relative order.
                order.remove(old);
                order.insert(index, id.to_owned());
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
            this.rig_unlocked()?;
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
            this.update_skeletal_draw_order(|slots| slots.retain(|slot| slot != id))?;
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
            this.rig_unlocked()?;
            this.check_new_id(&skin.id)?;
            if this.content.skins.order().is_empty() {
                let rig = Arc::make_mut(this.content.rig.as_mut().expect("admitted skeleton"));
                rig.default_skin_id = Some(skin.id.clone());
                this.roots_touched.insert(RootDomain::Rig);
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
            this.rig_unlocked()?;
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
            this.rig_unlocked()?;
            this.authoring_unlocked(id)?;
            let mut record = this
                .content
                .skins
                .get(id)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_RIG_SKIN", id))?;
            let rig = this.content.rig.as_deref().expect("admitted skeleton");
            if let Some(id) = constraints
                .iter()
                .find(|id| !rig.constraints.iter().any(|c| c.id == **id))
            {
                return Err(Status::error("MISSING_RIG_CONSTRAINT", id));
            }
            record.bones = (!bones.is_empty()).then_some(bones);
            record.constraints = (!constraints.is_empty()).then_some(constraints);
            this.put_skin(record);
            Ok(())
        })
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
            this.rig_unlocked()?;
            if let Some(id) = &skin {
                if this.skin(id).is_none() {
                    return Err(Status::error("MISSING_RIG_SKIN", id));
                }
            }
            let rig = Arc::make_mut(this.content.rig.as_mut().expect("admitted skeleton"));
            if rig.default_skin_id != skin {
                rig.default_skin_id = skin;
                this.roots_touched.insert(RootDomain::Rig);
                this.content.invalidate_rig_projection();
            }
            Ok(())
        })
    }

    pub fn remove_skin(&mut self, id: &str) -> Result<(), Status> {
        self.write(|this| {
            this.rig_unlocked()?;
            this.authoring_unlocked(id)?;
            if this.skin(id).is_none() {
                return Err(Status::error("MISSING_RIG_SKIN", id));
            }
            let rig = this.content.rig.as_deref().expect("admitted skeleton");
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
            this.rig_unlocked()?;
            for id in &skins {
                if this.skin(id).is_none() {
                    return Err(Status::error("MISSING_RIG_SKIN", id));
                }
            }
            let rig = Arc::make_mut(this.content.rig.as_mut().expect("admitted skeleton"));
            if rig.setup_skins != skins {
                rig.setup_skins = skins;
                this.roots_touched.insert(RootDomain::Rig);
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
            this.rig_unlocked()?;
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
            this.rig_unlocked()?;
            let model = this.content.model();
            let rig = model.rig().expect("admitted skeleton");
            let mut record = this
                .content
                .rig_attachments
                .get(id)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_RIG_ATTACHMENT", id))?;
            if record.attachment.slot_id == slot {
                return Ok(());
            }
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
            this.rig_unlocked()?;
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
            this.rig_unlocked()?;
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
            if rig.region_attachments.iter().any(|region| region == id) {
                Arc::make_mut(this.content.rig.as_mut().expect("admitted skeleton"))
                    .region_attachments
                    .retain(|region| region != id);
                this.roots_touched.insert(RootDomain::Rig);
            }
            this.content.rig_attachments.remove(id);
            this.touched
                .entry(RecordDomain::RigAttachment)
                .or_default()
                .insert(id.into());
            this.clear_owned_editor_objects(&[id.into()]);
            this.content.invalidate_rig_attachment_projection();
            Ok(())
        })
    }

    pub(super) fn replace_attachment_sequence(
        &mut self,
        id: &str,
        sequence: AttachmentSequence,
    ) -> Result<(), Status> {
        let mut record = self
            .content
            .rig_attachments
            .get(id)
            .cloned()
            .ok_or_else(|| Status::error("MISSING_RIG_ATTACHMENT", id))?;
        record.sequence = Some(sequence);
        self.put_rig_attachment(record);
        Ok(())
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
