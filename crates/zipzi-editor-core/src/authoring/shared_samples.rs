//! Changes to mapped and shared samples always identify their real owner.
//! A review can only publish the captured edit on the same parameter slice.
use super::*;
use crate::{EditTarget, Editor, ParameterTimelineSource, SampleAction as A, SampleState as S};
use anyhow::{Result, anyhow, bail, ensure};
use zipzi_core::document::{BlendAuthoringEdit as Blend, BlendTableOperation as Table};

pub struct SamplePlan {
    pub source: ParameterTimelineSource,
    pub owner: ObjectRef,
    pub users: Vec<ObjectRef>,
    pub before: S,
    pub action: A,
    draft: EditPreview<()>,
}

impl Document {
    pub fn plan_parameter_sample(
        &self,
        source: ParameterTimelineSource,
        owner: &ObjectRef,
        action: A,
    ) -> Result<SamplePlan> {
        self.ensure_authoring_idle()?;
        ensure!(
            self.character_axis_active() && !self.has_pending_edit() && !self.linked_preview(),
            "Choose an editable parameter slice"
        );
        let view = self
            .parameter_timeline()
            .ok_or_else(|| anyhow!("Missing parameter axis"))?;
        ensure!(source == view.source(), "Parameter slice changed");
        let model = self.model();
        let users = view
            .shared
            .iter()
            .find(|r| r.owner == *owner)
            .map(|r| r.users.clone())
            .unwrap_or_default();
        self.ensure_editable(std::slice::from_ref(owner))?;
        self.ensure_editable(&users)?;
        let state = view
            .sample_state(&model, owner)
            .ok_or_else(|| anyhow!("Choose a stored sample"))?;
        let id = owner.id.clone();
        let x = view.cursor;
        let label = "Edit parameter sample";
        let draft = match (state, action) {
            (S::Glue { cell, .. }, A::Strength(value)) => {
                self.ensure_editable(&[ObjectRef::new(ObjectKind::GlueBinding, &id)])?;
                let mut g = model.glue(&id).unwrap().clone();
                g.binding.as_mut().unwrap().keyforms[cell].intensity = value;
                EditPreview::prepare(&self.session, label, None, |cmd| cmd.replace_glue(g))?
            }
            (
                S::Offscreen {
                    cell, slot, slots, ..
                },
                action,
            ) => {
                let mut os = model.offscreen(&id).unwrap().clone();
                let b = model
                    .binding_for_scene(&os.part_id)
                    .ok_or_else(|| anyhow!("Missing Part binding"))?;
                self.ensure_editable(&[ObjectRef::new(ObjectKind::SceneBinding, &b.id)])?;
                if os.part_keyform_indices.is_empty() {
                    os.part_keyform_indices.resize(b.track.len(), -1)
                }
                match action {
                    A::Map(to) => {
                        ensure!(to.is_none_or(|i| i < slots), "Missing appearance slot");
                        os.part_keyform_indices[cell] = to.map_or(-1, |i| i as i32);
                    }
                    A::MakeLocal => {
                        let appearance = slot.map_or_else(
                            || zipzi_core::OffscreenKeyform {
                                opacity: 1.,
                                ..Default::default()
                            },
                            |i| os.keyforms[i].clone(),
                        );
                        os.part_keyform_indices[cell] = slots as i32;
                        os.keyforms.push(appearance);
                    }
                    A::Opacity(value) => {
                        let i = slot
                            .ok_or_else(|| anyhow!("Choose or create an appearance slot first"))?;
                        os.keyforms[i].opacity = value;
                    }
                    _ => bail!("Choose a mapping operation"),
                }
                EditPreview::prepare(&self.session, label, None, |cmd| cmd.replace_offscreen(os))?
            }
            (S::Table { stored, base }, action) => {
                let t = model.blend_key_table(&id).unwrap();
                let key = || {
                    t.samples
                        .iter()
                        .find(|k| k.value == x)
                        .map(|k| k.id.clone())
                        .ok_or_else(|| anyhow!("Missing sample"))
                };
                let operation = match action {
                    A::Insert if !stored => Table::Insert {
                        sample: zipzi_core::BindingSample {
                            id: uuid::Uuid::new_v4().to_string(),
                            value: x,
                        },
                    },
                    A::Delete if stored && !base => Table::Delete {
                        sample_id: key()?,
                        replacement_base: None,
                    },
                    A::SetBase if stored && !base => Table::SetBase { sample_id: key()? },
                    _ => bail!("Keep the neutral sample or choose another base first"),
                };
                EditPreview::prepare(&self.session, label, None, |cmd| {
                    cmd.edit_blend_shape(
                        Blend::Table { id, operation },
                        Default::default(),
                        &Default::default(),
                    )
                    .map(|_| ())
                })?
            }
            (S::Constraint { stored, weight }, action) => {
                let mut samples = model.blend_constraint(&id).unwrap().samples.clone();
                let index = samples.partition_point(|s| s.value < x);
                match action {
                    A::Insert if !stored => samples.insert(
                        index,
                        zipzi_core::ConstraintSample {
                            id: uuid::Uuid::new_v4().to_string(),
                            value: x,
                            weight,
                        },
                    ),
                    A::Weight(w) if stored => samples[index].weight = w,
                    A::Delete if stored && samples.len() > 1 => {
                        samples.remove(index);
                    }
                    _ => bail!("Keep one weight sample"),
                }
                let edit = Blend::Constraint {
                    id,
                    parameter_id: view.context.axis.id,
                    samples,
                };
                EditPreview::prepare(&self.session, label, None, |cmd| {
                    cmd.edit_blend_shape(edit, Default::default(), &Default::default())
                        .map(|_| ())
                })?
            }
            _ => bail!("Invalid parameter sample edit"),
        };
        Ok(SamplePlan {
            source,
            owner: owner.clone(),
            action,
            before: state,
            users,
            draft,
        })
    }
}
impl Editor {
    pub fn execute_parameter_sample(
        &mut self,
        document: crate::DocumentId,
        plan: &SamplePlan,
    ) -> Result<()> {
        self.ensure_authoring_session(document, "Function")?;
        ensure!(
            self.edit_target() == EditTarget::Character,
            "Choose the parameter page"
        );
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|doc| {
                doc.ensure_authoring_idle()?;
                ensure!(
                    !doc.has_pending_edit() && doc.parameter_timeline_source() == Some(plan.source),
                    "The selection or slice changed"
                );
                doc.ensure_editable(std::slice::from_ref(&plan.owner))?;
                doc.ensure_editable(&plan.users)?;
                let receipt = doc.publish_preview(&plan.draft)?;
                Ok(doc.authoring_result(receipt).with_preview(&plan.draft))
            })
            .map(|_| ())
    }
}
