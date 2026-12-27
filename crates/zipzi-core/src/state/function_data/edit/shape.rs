//! Resolve the selected ordinary column through its binding's sample IDs.
use super::*;
use crate::function::{Column, PropertyKey as K, ShapeValue};
use crate::{SceneKeyform, SceneTrack};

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
            (SceneTrack::Properties(s), _)
                if key
                    .shape_field()
                    .and_then(|field| s.column(field))
                    .is_some() =>
            {
                GridLayout::new(&b.axes).resolve_address(samples, s.len())
            }
            (SceneTrack::Part { .. }, K::PartOrder { .. }) => {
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
        match &self.scene_binding(binding).unwrap().track {
            SceneTrack::Part { keyforms, .. } => Ok(keyforms[slot].draw_order.into()),
            SceneTrack::Properties(s) => match s.column(key.shape_field().unwrap()).unwrap() {
                Column::Coordinate { values } => Ok(values[slot]),
                Column::Scalar { values, .. } => Ok(values[slot].into()),
                Column::Reflection { values } => Ok(f64::from(values[slot])),
                _ => Err(Status::error("INVALID_PROPERTY_ADDRESS", binding)),
            },
        }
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
                let (def, port) = p.output_leaf(&root.function_id, &app.output_id)?;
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
                SceneTrack::Properties(s) => {
                    let value = match s.column(key.shape_field().unwrap()).unwrap() {
                        Column::Coordinate { .. } => ShapeValue::Coordinate { value },
                        Column::Scalar { .. } => ShapeValue::Scalar { value: v },
                        Column::Reflection { .. } => ShapeValue::Reflection { value: value != 0. },
                        _ => return Err(Status::error("INVALID_PROPERTY_VALUE", &binding)),
                    };
                    let samples = GridLayout::new(&b.axes)
                        .coordinates_at(slot)
                        .map(|(_, s)| s.id.clone())
                        .collect();
                    SceneKeyform::Property {
                        key,
                        value,
                        samples,
                    }
                }
            };
            self.set_scene_keyform(&binding, form)?;
        }
        Ok(())
    }
}
