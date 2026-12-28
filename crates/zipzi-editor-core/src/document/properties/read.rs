use super::*;
use crate::property::{PropertyAdapter, PropertyDomain};

impl Document {
    pub(crate) fn requested_parameter(&self, p: &zipzi_core::Parameter) -> f32 {
        self.session
            .preview_values()
            .get(&p.id)
            .copied()
            .unwrap_or(p.default_value)
    }

    pub(crate) fn authoring_input_value(&self, p: &zipzi_core::Parameter) -> f32 {
        zipzi_core::evaluation::normalize_authoring_parameter(p, self.requested_parameter(p))
    }

    /// Editing a repeating control at the maximum must address its last
    /// authored sample. Only the evaluator wraps this input to the minimum.
    pub(crate) fn parameter_edit_input(&self, p: &zipzi_core::Parameter) -> f32 {
        self.requested_parameter(p).clamp(p.minimum, p.maximum)
    }

    pub(crate) fn keyform_coordinate(
        &self,
        model: &zipzi_core::state::DocumentState,
        p: &zipzi_core::Parameter,
    ) -> Result<f32> {
        use zipzi_core::function::CHARACTER_INSTANCE;
        let driven = model
            .function_applications(CHARACTER_INSTANCE)
            .any(|app| app.target.control_id() == Some(&p.id));
        if driven || self.shape_slice().contains_key(&p.id) {
            Ok(self.property_parameter_values(model)?[&p.id])
        } else {
            Ok(self.parameter_edit_input(p))
        }
    }

    /// Property targets and grid cursors use the same resolved coordinates
    /// as Modeling. The input thumb still edits the original public value.
    pub(crate) fn authoring_parameters(
        &self,
        model: &zipzi_core::state::DocumentState,
    ) -> Result<(
        zipzi_core::PreviewValues,
        Option<Arc<zipzi_core::function::ControlFrame>>,
    )> {
        let values = model
            .parameter_order()
            .iter()
            .filter_map(|id| model.parameter(id))
            .map(|p| (p.id.clone(), self.authoring_input_value(p)));
        let Some(program) = model.function_program().filter(|p| p.drives_controls()) else {
            return Ok((values.collect(), None));
        };
        let mut args = values.collect();
        let controls = program
            .apply_preview_controls(&mut args, self.session.preview.character_exclusions())?;
        args.extend(
            self.session
                .preview
                .shape_slice()
                .iter()
                .map(|(k, v)| (k.clone(), *v)),
        );
        Ok((args.into_iter().collect(), Some(Arc::new(controls))))
    }

    pub(crate) fn property_parameter_values(
        &self,
        model: &zipzi_core::state::DocumentState,
    ) -> Result<zipzi_core::PreviewValues> {
        Ok(self.authoring_parameters(model)?.0)
    }

    fn scene_property_scope(
        &self,
        model: &zipzi_core::state::DocumentState,
        id: &str,
        blend_id: &str,
    ) -> PropertyScope {
        let mut bindings = model
            .bindings_for_scene(id)
            .filter(|b| b.axes.iter().any(|a| !a.parameter_id.is_empty()))
            .peekable();
        let mut blends = model.blend_bindings_for_target(blend_id).peekable();
        if bindings.peek().is_none() && blends.peek().is_none() {
            return PropertyScope::Object;
        }
        let Ok(values) = self.property_parameter_values(model) else {
            return PropertyScope::Interpolated;
        };
        if blends
            .any(|b| !zipzi_core::evaluation::evaluate_blend_binding(model, &values, b).is_empty())
        {
            return PropertyScope::BlendShapeBaseRequired;
        }
        let mut groups = Vec::new();
        for binding in bindings {
            let slot = zipzi_core::evaluation::stored_keyform_slot(model, &values, &binding.axes);
            let samples = slot
                .and_then(|i| zipzi_core::function::GridLayout::new(&binding.axes).sample_ids(i));
            let Some(shape) = binding.track.properties() else {
                return samples.map_or(PropertyScope::Interpolated, |samples| {
                    PropertyScope::DeformerKeyform {
                        binding: binding.id.clone(),
                        samples,
                    }
                });
            };
            if !shape.ports.is_empty() {
                groups.push(crate::property::ShapeGroup {
                    binding: binding.id.clone(),
                    samples,
                    fields: shape.ports.keys().cloned().collect(),
                    shared: shape
                        .ports
                        .iter()
                        .filter_map(|(field, port)| {
                            let shared = if let Some(program) = model.function_program() {
                                program.shared_columns().contains(&shape.property(field)?)
                            } else {
                                shape.ports.values().filter(|v| *v == port).count() > 1
                            };
                            shared.then(|| field.clone())
                        })
                        .collect(),
                });
            }
        }
        if groups.is_empty() {
            PropertyScope::Object
        } else {
            PropertyScope::Shape { groups }
        }
    }

    pub(crate) fn sampled_bone_values(
        &self,
        model: &zipzi_core::state::DocumentState,
        object: &ObjectRef,
    ) -> Result<PropertyValues> {
        let (values, controls) = self.authoring_parameters(model)?;
        let pose = zipzi_core::evaluation::sample_preview_bone_base(
            model,
            |id| values.get(id).copied(),
            controls.as_deref(),
            self.session.preview.character_exclusions(),
            None,
        )?;
        let index = model
            .bone_order()
            .iter()
            .position(|id| id == &object.id)
            .ok_or_else(|| anyhow!("Bone no longer exists"))?;
        let mut values = crate::property::bone::values(
            model,
            &object.id,
            &self.property_scope_in(model, object),
            Some(pose[index]),
        )?;
        Self::read_display_color(model, object, &mut values);
        Ok(values)
    }

    /// Committed values remain stable while an inspector candidate is displayed.
    pub fn property_values(&self, object: &ObjectRef) -> Result<PropertyValues> {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.property_values");
        let model = self.session.document();
        let scope = self.property_scope_in(&model, object);
        if object.kind == ObjectKind::Bone
            && (scope == PropertyScope::Interpolated
                || scope.groups().iter().any(|g| g.samples.is_none())
                || (self.character_axis_active() && scope == PropertyScope::Object))
        {
            return self.sampled_bone_values(&model, object);
        }
        let mut values = PropertyAdapter::for_kind(object.kind).read(&model, object, &scope)?;
        Self::read_display_color(&model, object, &mut values);
        if object.kind == ObjectKind::Deformer && scope.groups().iter().any(|g| g.samples.is_none())
        {
            use crate::property::{PropertyValue as V, deformer as d};
            let a = zipzi_core::evaluation::authoring_warp_appearance(
                &model,
                &object.id,
                &self.property_parameter_values(&model)?,
            )?;
            values.insert(d::OPACITY.key, V::Float(a.opacity));
            values.insert(d::MULTIPLY.key, V::Color(a.multiply));
            values.insert(d::SCREEN.key, V::Color(a.screen));
        }
        if object.kind == ObjectKind::Glue
            && matches!(
                scope,
                PropertyScope::Interpolated | PropertyScope::UnavailableGlueBlendShape { .. }
            )
        {
            // Read-only preview positions have no stored authoring target. Show
            // their evaluated strength instead of the unrelated base field.
            let glue = model.glue(&object.id).unwrap();
            values.insert(
                crate::property::glue::INTENSITY.key,
                crate::PropertyValue::Float(zipzi_core::evaluation::evaluated_glue_intensity(
                    &*model,
                    &self.property_parameter_values(&model)?,
                    glue,
                )),
            );
        }
        Ok(values)
    }

    pub fn property_scope(&self, object: &ObjectRef) -> PropertyScope {
        let model = self.session.document();
        self.property_scope_in(&model, object)
    }

    fn property_scope_in(
        &self,
        model: &zipzi_core::state::DocumentState,
        object: &ObjectRef,
    ) -> PropertyScope {
        PropertyAdapter::for_kind(object.kind).scope(self, model, object)
    }

    fn mesh_property_scope(
        &self,
        model: &zipzi_core::state::DocumentState,
        object: &ObjectRef,
    ) -> PropertyScope {
        let Some(binding) = model
            .binding_for_mesh(&object.id)
            .filter(|b| b.axes.iter().any(|a| !a.parameter_id.is_empty()))
        else {
            return PropertyScope::Object;
        };
        let Ok(values) = self.property_parameter_values(model) else {
            return PropertyScope::Interpolated;
        };
        zipzi_core::evaluation::stored_keyform_slot(model, &values, &binding.axes).map_or(
            PropertyScope::Interpolated,
            |slot| PropertyScope::MeshCell {
                binding: binding.id.clone(),
                samples: zipzi_core::function::GridLayout::new(&binding.axes)
                    .sample_ids(slot)
                    .unwrap(),
            },
        )
    }

    pub(crate) fn property_values_in(
        model: &zipzi_core::state::DocumentState,
        object: &ObjectRef,
        scope: &PropertyScope,
    ) -> Result<PropertyValues> {
        let mut values = PropertyAdapter::for_kind(object.kind).read(model, object, scope)?;
        Self::read_display_color(model, object, &mut values);
        Ok(values)
    }

    fn read_display_color(
        model: &zipzi_core::state::DocumentState,
        object: &ObjectRef,
        values: &mut PropertyValues,
    ) {
        if let Some(spec) = display_color::spec(object.kind) {
            let value = display_color::read(model, object.kind, &object.id);
            values.insert(spec.key, crate::PropertyValue::DisplayColor(value));
        }
    }

    pub fn has_mapped_offscreen(&self, id: &str) -> bool {
        let model = self.session.document();
        model.offscreen_for_part(id).is_some()
            && model
                .part_binding(id)
                .is_some_and(|b| b.axes.iter().any(|a| !a.parameter_id.is_empty()))
    }

    pub fn draw_order_owner(&self, object: &ObjectRef) -> ObjectRef {
        if object.kind == ObjectKind::DrawOrderGroup {
            return ObjectRef::new(ObjectKind::Part, &object.id);
        }
        if object.kind == ObjectKind::Offscreen
            && let Some(os) = self.session.document().offscreen(&object.id)
        {
            return ObjectRef::new(ObjectKind::Part, &os.part_id);
        }
        if object.kind == ObjectKind::Mesh
            && let Some(attachment) = self.session.document().slot_for_mesh(&object.id)
        {
            return ObjectRef::new(ObjectKind::Slot, &attachment.id);
        }
        object.clone()
    }
}

impl PropertyAdapter {
    fn scope(
        &self,
        document: &Document,
        model: &zipzi_core::state::DocumentState,
        object: &ObjectRef,
    ) -> PropertyScope {
        let id = &object.id;
        if document.in_setup() && !matches!(self.domain, PropertyDomain::Resource) {
            return PropertyScope::Object;
        }
        match self.domain {
            PropertyDomain::Resource => PropertyScope::Resource {
                revision: document.model_generation(),
            },
            PropertyDomain::Glue => document
                .property_parameter_values(model)
                .map_or(PropertyScope::Interpolated, |values| {
                    crate::property::glue::scope(document, model, object, &values)
                }),
            PropertyDomain::Part => {
                let Some(os) = model.offscreen_for_part(id) else {
                    return document.scene_property_scope(model, id, id);
                };
                match document.scene_property_scope(model, id, &os.id) {
                    PropertyScope::DeformerKeyform { binding, samples } => {
                        PropertyScope::OffscreenKeyform { binding, samples }
                    }
                    scope => scope,
                }
            }
            PropertyDomain::Bone => document.scene_property_scope(model, id, id),
            PropertyDomain::Deformer => document.scene_property_scope(model, id, id),
            PropertyDomain::Mesh => document.mesh_property_scope(model, object),
            PropertyDomain::Constraint
            | PropertyDomain::PhysicsGroup
            | PropertyDomain::Placeholder
            | PropertyDomain::ControlShape
            | PropertyDomain::Object => PropertyScope::Object,
        }
    }
}
