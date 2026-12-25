//! Domain operations on an isolated candidate. Record writes own all tracking;
//! model rules borrow the candidate without constructing a legacy Document.
use super::*;
use crate::model_validation::binding_coordinates::coordinates;
use crate::model_validation::bindings::{
    validate_rotation_keyform_payload, validate_warp_keyform_payload,
};
use crate::SceneTrackEvaluation;

impl DocumentBuilder {
    /// Check the object, its organizational owners and owned binding identities.
    pub fn authoring_unlocked(&self, id: &str) -> Result<(), Status> {
        if self
            .editor_state()
            .objects
            .values()
            .any(|flags| flags.locked)
        {
            self.content.model().authoring_unlocked(id)
        } else {
            Ok(())
        }
    }

    /// Prepare a complete binding against the current candidate. Existing axes
    /// and samples retain their identities when numeric input is resubmitted.
    pub fn canonicalize_binding(&self, binding: &mut MeshBinding) -> Result<(), Status> {
        // The same table identities can be visible through more than one
        // binding. A value edit on an admitted layout allocates no new IDs.
        if self
            .base
            .binding(&binding.id)
            .is_some_and(|old| old.axes == binding.axes)
            || self
                .edited_mesh_sources
                .get(&binding.id)
                .is_some_and(|old| {
                    super::shape_functions::project_axes(&old.definition.axes, &old.call)
                        == binding.axes
                })
        {
            return self
                .content
                .model()
                .validate_admitted_binding(binding)
                .into_result();
        }
        self.content
            .model()
            .canonicalize_binding(binding)
            .into_result()
    }

    pub fn canonicalize_scene_binding(&self, binding: &mut SceneBinding) -> Result<(), Status> {
        self.content
            .model()
            .canonicalize_scene_binding(binding)
            .into_result()
    }

    pub fn set_mesh_cell(
        &mut self,
        id: &str,
        edit: zipzi_contract::authoring::MeshCellEdit,
    ) -> Result<(), Status> {
        let validation = std::mem::take(&mut self.validation);
        let mut preserve_validation = false;
        self.write(|this| {
            this.authoring_unlocked(id)?;
            if matches!(validation, CandidateValidation::NeedsValidation) {
                this.normalize_grid_source(id)?;
            }
            let mut binding = this
                .binding(id)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_BINDING", id))?;
            this.authoring_unlocked(&binding.mesh_id)?;
            let slot = crate::function::GridLayout::new(&binding.axes)
                .column_slot(&edit.samples)
                .ok_or_else(|| Status::error("INVALID_KEY_COMBINATION", id))?;
            let missing = || Status::error("MISSING_FUNCTION_OUTPUT", id);
            preserve_validation = matches!(validation, CandidateValidation::Validated(_));
            let cols = &mut binding.columns;
            match edit.value {
                MeshCellValue::Positions { positions } => {
                    let values = cols.positions.as_mut().ok_or_else(missing)?;
                    let before = values.get(slot).ok_or_else(missing)?;
                    crate::model_validation::bindings::validate_mesh_positions(
                        id,
                        before.len(),
                        &positions,
                    )
                    .into_result()?;
                    Arc::make_mut(values)[slot] = Arc::new(positions);
                }
                MeshCellValue::Scalar { channel, value } => {
                    let values = cols.components[channel as usize]
                        .as_mut()
                        .ok_or_else(missing)?;
                    let mut a = Appearance::default();
                    channel.set(&mut a, value);
                    crate::document::validate_appearance(&a, id).into_result()?;
                    *Arc::make_mut(values).get_mut(slot).ok_or_else(missing)? = value;
                }
                MeshCellValue::Order { value } => {
                    let values = cols.order.as_mut().ok_or_else(missing)?;
                    *Arc::make_mut(values).get_mut(slot).ok_or_else(missing)? = value;
                    preserve_validation = false;
                }
            }
            if !preserve_validation {
                this.canonicalize_binding(&mut binding)?;
            }
            this.replace_binding(binding)
        })?;
        if preserve_validation {
            self.validation = validation;
        }
        Ok(())
    }

    pub fn set_scene_keyform(&mut self, id: &str, mut form: SceneKeyform) -> Result<(), Status> {
        // A fresh gesture candidate starts from the admitted document. Its existing
        // sample grid and identities remain valid when only a keyform payload changes.
        let mut validation = std::mem::take(&mut self.validation);
        if matches!(&form, SceneKeyform::Bone(_))
            && matches!(validation, CandidateValidation::NeedsValidation)
            && self.is_unmodified()
        {
            validation = CandidateValidation::Validated(EvaluationReuse::Base);
        }
        let mut preserve_validation = false;
        self.write(|this| {
            this.authoring_unlocked(id)?;
            if matches!(validation, CandidateValidation::NeedsValidation) {
                this.normalize_grid_source(id)?;
            }
            let mut binding = this
                .scene_binding(id)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_BINDING", id))?;
            let (keys, samples) = match &mut form {
                SceneKeyform::Warp(f) => (&mut f.keys, &mut f.samples),
                SceneKeyform::Rotation(f) => (&mut f.keys, &mut f.samples),
                SceneKeyform::Part(f) => (&mut f.keys, &mut f.samples),
                SceneKeyform::Bone(f) => (&mut f.keys, &mut f.samples),
            };
            coordinates(&binding.axes, keys, samples)?;
            let slot = crate::function::GridLayout::new(&binding.axes).ordered_slot(samples)?;

            // Coordinates resolve to an existing slot in the admitted grid.
            // Pose payload edits leave that grid and its layout intact.
            if matches!(validation, CandidateValidation::Validated(_)) {
                let payload = match (&binding.track, &form) {
                    (SceneTrack::Warp { target_id, .. }, SceneKeyform::Warp(form)) => {
                        let target = this.transform(target_id.as_str()).unwrap();
                        Some(validate_warp_keyform_payload(id, target, form))
                    }
                    (SceneTrack::Rotation { .. }, SceneKeyform::Rotation(form)) => {
                        Some(validate_rotation_keyform_payload(id, form))
                    }
                    (SceneTrack::Bone { .. }, SceneKeyform::Bone(form)) => {
                        Some(if form.local.is_finite() {
                            Status::ok()
                        } else {
                            Status::error("INVALID_BONE_KEYFORM", id)
                        })
                    }
                    _ => None,
                };
                if let Some(status) = payload {
                    status.into_result()?;
                    preserve_validation = true;
                }
            }
            binding.track.replace(slot, form).into_result()?;
            if !preserve_validation {
                this.canonicalize_scene_binding(&mut binding)?;
            }
            this.replace_scene_binding(binding)
        })?;
        if preserve_validation {
            self.validation = validation;
        }
        Ok(())
    }
}

impl DocumentState {
    pub fn contains_id(&self, id: &str) -> bool {
        self.content.model().contains_id(id)
    }
    /// Check multiple identities against one immutable view and its lazy lookup tables.
    pub fn identity_lookup(&self) -> impl Fn(&str) -> bool + '_ {
        let model = self.content.model();
        move |id| model.contains_id(id)
    }
}
impl DocumentBuilder {
    /// Check all proposed IDs against the current draft, including earlier commands.
    pub fn identity_lookup(&self) -> impl Fn(&str) -> bool + '_ {
        let model = self.content.model();
        move |id| model.contains_id(id)
    }

    pub fn validate_motion(&self, clip: &MotionClipView) -> Status {
        self.scoped_motion_validation(clip)
            .unwrap_or_else(|| self.content.model().validate_motion(clip))
    }
}
