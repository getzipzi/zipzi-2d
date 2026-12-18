use super::*;
use crate::model_validation::conversion::{
    ordinary::GridFragment,
    range::{map_value, GridOwner},
};
use crate::BindingAxisEditing;

impl DocumentBuilder {
    fn binding_metadata_ids(&self) -> Vec<String> {
        let flags = &self.editor_state().objects;
        if flags.is_empty() {
            return Vec::new();
        }
        self.content
            .model()
            .binding_identities()
            .iter()
            .filter(|identity| flags.contains_key(&identity.id))
            .map(|i| i.id.clone())
            .collect()
    }
    fn clean_conversion_metadata(&mut self, before: Vec<String>) {
        let removed = {
            let model = self.content.model();
            before
                .into_iter()
                .filter(|id| !model.contains_id(id))
                .collect::<Vec<_>>()
        };
        self.clear_owned_editor_objects(&removed);
    }
    /// Compute and install a complete grid change inside this candidate.
    /// A report is descriptive; it is never a separately applicable mutation plan.
    pub fn edit_binding_grid(
        &mut self,
        edit: BindingGridEdit,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<ConversionOutcome, Status> {
        self.write(|this| {
            if let BindingGridEdit::Edit { owner, .. } = &edit {
                control.check()?;
                this.normalize_grid_source(owner)?;
            }
            let changes = this
                .content
                .model()
                .plan_binding_grid_with_control(edit, limits, control)?;
            let outcome = this.install_grid_changes(changes)?;
            control.check()?;
            Ok(outcome)
        })
    }
    pub fn edit_blend_shape(
        &mut self,
        edit: BlendAuthoringEdit,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<ConversionOutcome, Status> {
        self.write(|this| {
            let changes = this
                .content
                .model()
                .plan_blend_authoring_with_control(edit, limits, control)?;
            let outcome = this.install_blend_changes(changes)?;
            control.check()?;
            Ok(outcome)
        })
    }
    pub fn edit_parameter_range(
        &mut self,
        edit: ParameterRangeEdit,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<ConversionOutcome, Status> {
        self.write(|this| {
            let plan = this
                .content
                .model()
                .plan_parameter_range_with_control(edit, limits, control)?;
            let (minimum, maximum) = (plan.parameter.minimum, plan.parameter.maximum);
            let map = |v: &mut f32| {
                *v = map_value(*v, plan.old_min, plan.old_max, minimum, maximum);
            };
            this.replace_parameter(plan.parameter)?;
            for a in plan.axes {
                match a.owner {
                    GridOwner::Mesh => {
                        let mut b = this.binding(&a.id).unwrap().clone();
                        let dimension = b.axes[..a.axis]
                            .iter()
                            .filter(|a| !a.parameter_id.is_empty())
                            .count();
                        b.axes[a.axis].set_values(a.keys);
                        for f in &mut b.keyforms {
                            map(&mut f.keys[dimension]);
                        }
                        this.replace_binding(b)?;
                    }
                    GridOwner::Scene => {
                        let mut b = this.scene_binding(&a.id).unwrap().clone();
                        let dimension = b.axes[..a.axis]
                            .iter()
                            .filter(|a| !a.parameter_id.is_empty())
                            .count();
                        b.axes[a.axis].set_values(a.keys);
                        match &mut b.track {
                            crate::SceneTrack::Warp { keyforms, .. } => {
                                for f in keyforms {
                                    map(&mut f.keys[dimension]);
                                }
                            }
                            crate::SceneTrack::Rotation { keyforms, .. } => {
                                for f in keyforms {
                                    map(&mut f.keys[dimension]);
                                }
                            }
                            crate::SceneTrack::Part { keyforms, .. } => {
                                for f in keyforms {
                                    map(&mut f.keys[dimension]);
                                }
                            }
                            crate::SceneTrack::Bone { keyforms, .. } => {
                                for f in keyforms {
                                    map(&mut f.keys[dimension]);
                                }
                            }
                        }
                        this.replace_scene_binding(b)?;
                    }
                    GridOwner::Glue => {
                        let mut g = this.glue(&a.id).unwrap().clone();
                        g.binding.as_mut().unwrap().axes[a.axis].set_values(a.keys);
                        this.replace_glue(g)?;
                    }
                }
            }
            for (id, keys) in plan.tables {
                let mut t = this.blend_key_table(&id).unwrap().clone();
                t.keys = keys.clone();
                for (s, value) in t.samples.iter_mut().zip(keys) {
                    s.value = value;
                }
                this.replace_blend_key_table(t)?;
            }
            for (id, keys) in plan.constraints {
                let mut c = this.blend_constraint(&id).unwrap().clone();
                c.keys = keys.clone();
                for (s, value) in c.samples.iter_mut().zip(keys) {
                    s.value = value;
                }
                this.replace_blend_constraint(c)?;
            }
            control.check()?;
            Ok(ConversionOutcome {
                report: plan.report,
                work: plan.cost,
            })
        })
    }
}

impl DocumentBuilder {
    pub(super) fn install_grid_changes(
        &mut self,
        changes: crate::model_validation::conversion::ordinary::GridChanges,
    ) -> Result<ConversionOutcome, Status> {
        let mut before = self.binding_metadata_ids();
        match changes.fragment {
            GridFragment::Delete { id, scene } => {
                before.push(id.clone());
                if scene {
                    self.remove_scene_binding(&id)?;
                } else {
                    self.remove_binding(&id)?;
                }
            }
            GridFragment::Mesh {
                source,
                base,
                create,
            } => {
                let id = source.application.id.clone();
                if create {
                    self.check_new_id(&id)?;
                }
                self.touched
                    .entry(RecordDomain::Binding)
                    .or_default()
                    .insert(id.clone());
                self.content.bindings.insert(
                    id,
                    FunctionRecord::Published {
                        source: Arc::new(source),
                        view: Default::default(),
                    },
                );
                if let Some(base) = base {
                    self.replace_mesh(base)?;
                }
            }
            GridFragment::Scene {
                binding,
                transform,
                part,
                bone,
                offscreen,
                create,
            } => {
                if create {
                    self.create_scene_binding(binding)?;
                } else {
                    self.replace_scene_binding(binding)?;
                }
                if let Some(v) = transform {
                    self.replace_transform(v)?;
                }
                if let Some(v) = part {
                    self.replace_part(v)?;
                }
                if let Some(v) = bone {
                    self.replace_bone(v, None)?;
                }
                if let Some(v) = offscreen {
                    self.replace_offscreen(v)?;
                }
            }
            GridFragment::Glue(g) => self.replace_glue(g)?,
        }
        self.clean_conversion_metadata(before);
        Ok(ConversionOutcome {
            report: changes.report,
            work: changes.cost,
        })
    }
    pub(super) fn install_blend_changes(
        &mut self,
        changes: crate::model_validation::conversion::blend::BlendChanges,
    ) -> Result<ConversionOutcome, Status> {
        let before = self.binding_metadata_ids();
        let w = changes.writes;
        self.put_blend_key_tables(w.tables)?;
        self.put_blend_constraints(w.constraints)?;
        self.put_blend_bindings(w.bindings)?;
        self.put_meshes(w.meshes)?;
        self.put_bindings(w.mesh_bindings)?;
        self.put_transforms(w.transforms)?;
        self.put_scene_bindings(w.scene_bindings)?;
        self.put_parts(w.parts)?;
        self.put_glues(w.glues)?;
        self.put_offscreens(w.offscreens)?;
        self.clean_conversion_metadata(before);
        Ok(ConversionOutcome {
            report: changes.report,
            work: changes.cost,
        })
    }
}
