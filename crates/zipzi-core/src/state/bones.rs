use super::*;
use crate::skeleton::{Bone, BoneDisplay, BoneRecord, Rig};

impl Content {
    /// Compatibility projection for the codec and consumers that need a complete rig.
    pub(super) fn rig(&self) -> Option<&Rig> {
        let rig = self.rig.as_deref()?;
        Some(self.rig_projection.get_or_init(|| {
            let mut view = rig.clone();
            for id in self.bones.order() {
                let record = self.bones.get(id).expect("ordered bone record");
                view.bones.push(record.bone.clone());
                if let Some(display) = &record.display {
                    view.bone_display.insert(id.clone(), display.clone());
                }
            }
            self.project_rig_records(&mut view);
            view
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

    fn put_bone_record(&mut self, record: BoneRecord) {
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
        if self.content.bones.order().is_empty() {
            self.content.rig = None;
            self.roots_touched.insert(RootDomain::Rig);
            self.content.invalidate_rig_attachment_projection();
        } else {
            self.content.invalidate_rig_projection();
        }
    }

    /// Install imported skeletal data, splitting its bones into native records.
    pub fn set_rig(&mut self, value: Option<Rig>) -> Result<(), Status> {
        self.set_rig_with_diagnostics(value, &mut |_, _| {})
    }

    pub(super) fn set_rig_with_diagnostics(
        &mut self,
        value: Option<Rig>,
        report: &mut dyn FnMut(&str, Status),
    ) -> Result<(), Status> {
        self.write(|this| {
            let mut order = Vec::new();
            let mut ids = BTreeSet::new();
            let mut remainder = value;
            if let Some(rig) = &mut remainder {
                for attachment in &mut rig.attachments {
                    if attachment.mesh_id.is_empty() {
                        continue;
                    }
                    if let Some(weights) = attachment.weights.take() {
                        let mesh = this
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
                }
                for (id, display) in &rig.bone_display {
                    validate_bone_display(id, display)?;
                }
                this.admit_legacy_skeletal_motions(std::mem::take(&mut rig.clips), report)?;
                for bone in std::mem::take(&mut rig.bones) {
                    if !ids.insert(bone.id.clone()) {
                        return Err(Status::error("DUPLICATE_ID", &bone.id));
                    }
                    order.push(bone.id.clone());
                    let display = rig.bone_display.remove(&bone.id);
                    this.put_bone_record(BoneRecord { bone, display });
                }
            }
            this.admit_rig_records(remainder.as_mut())?;
            let removed: Vec<_> = this
                .content
                .bones
                .order()
                .iter()
                .filter(|id| !ids.contains(*id))
                .cloned()
                .collect();
            this.remove_bone_records(&removed);
            this.clear_owned_editor_objects(&removed);
            if this.content.bones.order() != order {
                this.touched
                    .entry(RecordDomain::Bone)
                    .or_default()
                    .extend(order.iter().cloned());
                this.content.bones.set_order(order)?;
                this.content.invalidate_rig_projection();
            }
            if this.content.rig.as_deref() != remainder.as_ref() {
                this.roots_touched.insert(RootDomain::Rig);
                this.content.rig = remainder.map(Arc::new);
                this.content.invalidate_rig_projection();
            }
            Ok(())
        })
    }

    pub fn create_bone(&mut self, part: PartId, bone: Bone) -> Result<(), Status> {
        self.write(|this| {
            this.authoring_unlocked(part.as_str())?;
            if this.part(part.as_str()).is_none() {
                return Err(Status::error("MISSING_PART", part.as_str()));
            }
            this.check_new_id(&bone.id)?;
            match &this.content.rig {
                Some(rig) if rig.part_id != part => {
                    return Err(Status::error("RIG_PART_MISMATCH", part.as_str()));
                }
                Some(_) => {}
                None => {
                    let rig = Rig::new(uuid::Uuid::new_v4().to_string(), part, Vec::new());
                    this.content.rig = Some(Arc::new(rig));
                    this.content.invalidate_rig_attachment_projection();
                    this.roots_touched.insert(RootDomain::Rig);
                }
            }
            // Old files could contain appearance entries without a matching bone.
            let display = this.content.rig.as_mut().and_then(|rig| {
                if rig.bone_display.contains_key(&bone.id) {
                    this.roots_touched.insert(RootDomain::Rig);
                    Arc::make_mut(rig).bone_display.remove(&bone.id)
                } else {
                    None
                }
            });
            this.put_bone_record(BoneRecord { bone, display });
            Ok(())
        })
    }

    /// Edit local setup and, when supplied, appearance without changing the parent.
    pub fn replace_bone(&mut self, bone: Bone, display: Option<BoneDisplay>) -> Result<(), Status> {
        self.write(|this| {
            let rig = this
                .content
                .rig
                .as_ref()
                .ok_or_else(|| Status::error("MISSING_RIG", &bone.id))?;
            this.authoring_unlocked(rig.part_id.as_str())?;
            if this.editor_state().get(&bone.id).locked {
                return Err(Status::error("OBJECT_LOCKED", &bone.id));
            }
            let old = this
                .content
                .bones
                .get(&bone.id)
                .ok_or_else(|| Status::error("MISSING_BONE", &bone.id))?;
            if old.bone.parent_id != bone.parent_id {
                return Err(Status::error("BONE_PARENT_CHANGED", &bone.id));
            }
            if !bone.setup.is_finite() || !bone.length.is_finite() {
                return Err(Status::error("INVALID_BONE_SETUP", &bone.id));
            }
            let display = match display {
                Some(display) => {
                    validate_bone_display(&bone.id, &display)?;
                    (display != BoneDisplay::default()).then_some(display)
                }
                None => old.display.clone(),
            };
            this.put_bone_record(BoneRecord { bone, display });
            Ok(())
        })
    }

    pub(super) fn bone_presentation_only(&self, id: &str) -> bool {
        self.base
            .bone(id)
            .zip(self.bone(id))
            .is_some_and(|(old, new)| {
                old.setup == new.setup
                    && old.length == new.length
                    && old.inherit == new.inherit
                    && old.parent_id == new.parent_id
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
