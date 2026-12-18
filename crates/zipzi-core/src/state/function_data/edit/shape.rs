//! Scalar access to ordinary compound keyforms. Both directions use the
//! same target and layout checks, including the original f64 rotation origin.
use super::*;
use crate::function::{PropertyKey as K, RotationChannel as R};
use crate::{SceneKeyform, SceneTrack, SceneTrackEvaluation};

impl DocumentState {
    fn shape_slot(
        &self,
        binding: &str,
        key: &K,
        samples: &BTreeMap<String, String>,
    ) -> Result<usize, Status> {
        let invalid = || Status::error("INVALID_PROPERTY_ADDRESS", binding);
        if let K::GlueIntensity { glue } = key {
            let b = self
                .glue(glue)
                .filter(|_| glue == binding)
                .and_then(|g| g.binding.as_ref())
                .ok_or_else(invalid)?;
            return GridLayout::new(&b.axes).resolve_address(samples, b.keyforms.len());
        }
        let b = self
            .scene_binding(binding)
            .filter(|b| Some(b.target_id()) == key.object())
            .ok_or_else(invalid)?;
        match (&b.track, key) {
            (SceneTrack::Rotation { .. }, K::Rotation { .. } | K::DeformerAppearance { .. })
            | (SceneTrack::Warp { .. }, K::DeformerAppearance { .. })
            | (SceneTrack::Part { .. }, K::PartOrder { .. }) => {
                GridLayout::new(&b.axes).resolve_address(samples, b.track.len())
            }
            _ => Err(invalid()),
        }
    }

    pub fn shape_scalar(
        &self,
        binding: &str,
        key: &K,
        samples: &BTreeMap<String, String>,
    ) -> Result<f64, Status> {
        let slot = self.shape_slot(binding, key, samples)?;
        if let K::GlueIntensity { glue } = key {
            return Ok(
                self.glue(glue).unwrap().binding.as_ref().unwrap().keyforms[slot]
                    .intensity
                    .into(),
            );
        }
        let form = self.scene_binding(binding).unwrap().track.sample(slot);
        Ok(match key {
            K::PartOrder { .. } => form.draw_order.into(),
            K::DeformerAppearance { channel, .. } => channel.get(form.appearance).into(),
            K::Rotation { channel, .. } => match channel {
                R::OriginX => form.rotation.origin.x,
                R::OriginY => form.rotation.origin.y,
                R::Angle => form.rotation.angle.into(),
                R::Scale => form.rotation.scale.into(),
                R::ReflectX => u8::from(form.rotation.reflect_x).into(),
                R::ReflectY => u8::from(form.rotation.reflect_y).into(),
            },
            _ => unreachable!(),
        })
    }
}

impl DocumentBuilder {
    pub(super) fn edit_shape_fields(
        &mut self,
        edits: Vec<FunctionEdit>,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        if edits.is_empty() {
            return Ok(());
        }
        let state = self.preview()?;
        let mut writes = HashMap::new();
        for edit in edits {
            control.check()?;
            let FunctionEdit::SetShapeScalar {
                binding,
                key,
                samples,
                value,
            } = edit
            else {
                unreachable!()
            };
            let slot = state.shape_slot(&binding, &key, &samples)?;
            self.authoring_unlocked(&binding)?;
            self.authoring_unlocked(key.object().unwrap())?;
            if let Some(p) = state.function_program() {
                let root = &p.instances()[CHARACTER_INSTANCE];
                let app = root
                    .applications
                    .iter()
                    .find(|a| a.id == binding)
                    .ok_or_else(|| Status::error("MISSING_APPLICATION", &binding))?;
                let (_, def, port) = p.output_source(&root.function_id, &app.output_id)?;
                if !p
                    .output_readers()
                    .private_to(def, port, CHARACTER_INSTANCE, &binding)
                {
                    return Err(Status::error("SHARED_FUNCTION_SOURCE", &binding));
                }
            }
            if writes
                .insert((binding.clone(), slot, key.clone()), value)
                .is_some_and(|v| v != value)
            {
                return Err(Status::error("CONFLICTING_FUNCTION_EDIT", &binding));
            }
            if !value.is_finite() || key.is_reflection() && !matches!(value, 0. | 1.) {
                return Err(Status::error("INVALID_PROPERTY_VALUE", &binding));
            }
            let v = value as f32;
            if let K::GlueIntensity { glue } = &key {
                let mut g = self.glue(glue).unwrap().clone();
                g.binding.as_mut().unwrap().keyforms[slot].intensity = v;
                self.replace_glue(g)?;
                continue;
            }
            let b = self.scene_binding(&binding).unwrap();
            let form = match &b.track {
                SceneTrack::Part { keyforms, .. } => {
                    let mut f = keyforms[slot].clone();
                    f.draw_order = v;
                    SceneKeyform::Part(f)
                }
                SceneTrack::Warp { keyforms, .. } => {
                    let mut f = keyforms[slot].clone();
                    let K::DeformerAppearance { channel, .. } = key else {
                        unreachable!()
                    };
                    channel.set(&mut f.appearance, v);
                    SceneKeyform::Warp(f)
                }
                SceneTrack::Rotation { keyforms, .. } => {
                    let mut f = keyforms[slot].clone();
                    match key {
                        K::DeformerAppearance { channel, .. } => channel.set(&mut f.appearance, v),
                        K::Rotation { channel, .. } => match channel {
                            R::OriginX => f.rotation.origin.x = value,
                            R::OriginY => f.rotation.origin.y = value,
                            R::Scale => f.rotation.scale = v,
                            R::Angle => f.rotation.angle = v,
                            R::ReflectX => f.rotation.reflect_x = value == 1.,
                            R::ReflectY => f.rotation.reflect_y = value == 1.,
                        },
                        _ => unreachable!(),
                    }
                    SceneKeyform::Rotation(f)
                }
                _ => unreachable!(),
            };
            self.set_scene_keyform(&binding, form)?;
        }
        Ok(())
    }
}
