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

    pub fn set_mesh_keyform(&mut self, id: &str, mut form: MeshKeyform) -> Result<(), Status> {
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
            coordinates(&binding.axes, &mut form.keys, &mut form.samples)?;
            let slot =
                crate::function::GridLayout::new(&binding.axes).ordered_slot(&form.samples)?;
            let existing = binding
                .keyforms
                .get_mut(slot)
                .filter(|f| f.samples == form.samples)
                .ok_or_else(|| Status::error("INVALID_KEY_COMBINATION", id))?;
            // A validated candidate already proves all identities, references,
            // grids and untouched forms. Position/appearance edits cannot change
            // those facts or the prepared layout. Any intervening ordinary write
            // clears that proof, and draw-order edits require full admission.
            preserve_validation = matches!(validation, CandidateValidation::Validated(_))
                && existing.keys == form.keys
                && existing.draw_order == form.draw_order;
            if preserve_validation {
                crate::model_validation::bindings::validate_mesh_keyform_payload(
                    id,
                    existing.positions.len(),
                    &form,
                )
                .into_result()?;
            }
            *existing = form;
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
    pub fn validate_motion(&self, clip: &MotionClip) -> Status {
        self.scoped_motion_validation(clip)
            .unwrap_or_else(|| self.content.model().validate_motion(clip))
    }
}
