//! Domain operations on an isolated candidate. Record writes own all tracking;
//! model rules borrow the candidate without constructing a legacy Document.
use super::*;
use crate::model_validation::binding_coordinates::coordinates;
use crate::model_validation::bindings::validate_warp_shape;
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
            || self.edited_tables.get(&binding.id).is_some_and(|old| {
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
        if matches!(&form, SceneKeyform::Property { .. })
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
            this.authoring_unlocked(binding.target_id())?;
            let layout = crate::function::GridLayout::new(&binding.axes);
            match (&mut binding.track, &mut form) {
                (SceneTrack::Part { keyforms, .. }, SceneKeyform::Part(key)) => {
                    coordinates(&binding.axes, &mut key.keys, &mut key.samples)?;
                    let slot = layout
                        .sample_slot(&key.samples, keyforms)
                        .ok_or_else(|| Status::error("INVALID_KEY_COMBINATION", id))?;
                    keyforms[slot] = std::mem::take(key);
                }
                (
                    SceneTrack::Properties(s),
                    SceneKeyform::Property {
                        samples,
                        key: _,
                        value,
                    },
                ) => {
                    let slot = layout.ordered_slot(samples)?;
                    if let crate::ShapeValue::Lattice { shape } = value {
                        let t = this
                            .transform(s.target.as_str())
                            .ok_or_else(|| Status::error("INVALID_BINDING_TARGET", id))?;
                        validate_warp_shape(id, t, shape).into_result()?;
                    }
                    let size = this
                        .transform(s.target.as_str())
                        .map(|t| (t.warp.rows, t.warp.columns));
                    let SceneKeyform::Property { value, key, .. } = form else {
                        unreachable!()
                    };
                    // Validate the address, type and value on the detached candidate
                    // before reporting a conflict with another reader.
                    s.set(slot, &key, value)?;
                    // A property write is never implicit confirmation to update a
                    // second property (in particular the other uniform scale axis).
                    if let Some(port) = key.shape_field().and_then(|field| s.ports.get(field)) {
                        if s.ports.values().filter(|p| *p == port).count() > 1 {
                            return Err(Status::error("SHARED_FUNCTION_SOURCE", id));
                        }
                    }
                    crate::function::validate_shape_samples(id, s, size)?;
                    preserve_validation = matches!(validation, CandidateValidation::Validated(_));
                }
                _ => return Err(Status::error("INVALID_KEYFORM_TYPE", id)),
            }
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
