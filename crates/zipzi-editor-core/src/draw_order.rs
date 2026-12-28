//! Numeric edits address the owner of a drawing position and its current authored sample.
use crate::{
    Document, EditingContext, Editor, ObjectKind, ObjectRef, PropertyEditToken, PropertyPatch,
    PropertyScope, PropertySpec, PropertyValue, property,
};
use anyhow::{Result, ensure};
use zipzi_core::DeltaKeyforms;

pub struct DrawingPriority {
    pub object: ObjectRef,
    value: f64,
    spec: PropertySpec,
    min: f64,
    max: f64,
    patch: PropertyPatch,
}

impl Document {
    pub fn drawing_priority(&self, selection: &ObjectRef) -> Option<DrawingPriority> {
        self.ensure_editable(std::slice::from_ref(selection)).ok()?;
        let object = self.draw_order_owner(selection);
        self.ensure_editable(std::slice::from_ref(&object)).ok()?;
        let model = self.skeletal_document();
        let spec = match object.kind {
            ObjectKind::Mesh => property::mesh::DRAW_ORDER,
            ObjectKind::Slot => property::SLOT_DRAW_ORDER,
            ObjectKind::Part
                if self
                    .object_index()
                    .get(&ObjectRef::new(ObjectKind::DrawOrderGroup, &object.id))
                    .is_some() =>
            {
                property::part::DRAW_ORDER
            }
            _ => return None,
        };
        let scope = if spec.keyframed {
            self.property_scope(&object)
        } else {
            PropertyScope::Object
        };
        if self.character_axis_active()
            && (self.linked_preview() || matches!(scope, PropertyScope::Object))
        {
            return None;
        }
        if !scope.shape_editable() {
            return None;
        }
        let (mut min, mut max) = (spec.min.max(i32::MIN as f64), spec.max.min(i32::MAX as f64));
        let values = std::cell::LazyCell::new(|| self.property_parameter_values(&model));
        for binding in model
            .blend_bindings_for_target(&object.id)
            .filter(|b| !self.in_setup() && model.blend_binding_active(b))
        {
            min = min.max(0.);
            max = max.min(1000.);
            let order_sample = |i: usize| match &binding.keyforms {
                DeltaKeyforms::Mesh(f) => f[i].draw_order.unwrap_or(0.),
                DeltaKeyforms::Part(f) => f[i].draw_order,
                _ => 0.,
            };
            if zipzi_core::evaluation::evaluate_blend_binding(
                &model,
                values.as_ref().ok()?,
                binding,
            )
            .iter()
            .any(|&(i, weight)| weight != 0. && order_sample(i) != 0.)
            {
                return None;
            }
        }
        let expected = match object.kind {
            ObjectKind::Mesh => {
                let base = model.mesh(&object.id)?.draw_order;
                let form = property::mesh::keyform(&model, &object.id, &scope).ok()?;
                PropertyValue::OptionalFloat(form.map_or(base, |(b, i)| b.columns.draw_order(i)))
            }
            ObjectKind::Slot => {
                PropertyValue::Integer(i64::from(model.slot(&object.id)?.draw_order))
            }
            ObjectKind::Part => {
                let base = model.part(&object.id)?.draw_order;
                let form = property::part::order_keyform(&model, &object.id, &scope).ok()?;
                PropertyValue::Float(form.map_or(base, |(_, form)| form.draw_order))
            }
            _ => return None,
        };
        let value = expected.number().or_else(|| {
            let mesh = model.mesh(&object.id)?;
            mesh.draw_order.map(f64::from).or_else(|| {
                model
                    .mesh_order()
                    .iter()
                    .position(|id| id == &object.id)
                    .map(|i| i as f64)
            })
        })?;
        if !(min..=max).contains(&value) {
            return None;
        }
        Some(DrawingPriority {
            object,
            value,
            spec,
            min,
            max,
            patch: PropertyPatch {
                scope,
                expected: [(spec.key, expected)].into(),
                changes: Default::default(),
            },
        })
    }
}

impl DrawingPriority {
    pub fn patch(&self, value: f64) -> Result<PropertyPatch> {
        ensure!(
            value.is_finite() && (self.min..=self.max).contains(&value),
            "Drawing priority is out of range"
        );
        let value = match self.object.kind {
            ObjectKind::Slot => PropertyValue::Integer(value as i64),
            ObjectKind::Mesh => PropertyValue::OptionalFloat(Some(value as f32)),
            ObjectKind::Part => PropertyValue::Float(value as f32),
            _ => unreachable!(),
        };
        let mut patch = self.patch.clone();
        patch.changes.insert(self.spec.key, value);
        Ok(patch)
    }

    pub(crate) fn next(&self, step: i32) -> Option<f64> {
        let next = self.value + f64::from(step);
        if !(self.min..=self.max).contains(&next) {
            return None;
        }
        let next = if self.object.kind == ObjectKind::Slot {
            next
        } else {
            f64::from(next as f32)
        };
        (next != self.value).then_some(next)
    }
}

pub struct DrawOrderNudge {
    pub token: PropertyEditToken,
    target: DrawingPriority,
}
impl DrawOrderNudge {
    pub fn displayed_value(&self) -> (crate::PropertyKey, PropertyValue) {
        (
            self.target.spec.key,
            self.target.patch.changes[&self.target.spec.key].clone(),
        )
    }
    pub fn advance(&mut self, editor: &mut Editor, step: i32) -> Result<bool> {
        ensure!(
            editor.property_edit_owned(&self.token),
            "Drawing priority target changed"
        );
        let Some(next) = self.target.next(step) else {
            return Ok(false);
        };
        let patch = self.target.patch(next)?;
        editor.update_property_edit(&self.token, &patch)?;
        self.target.patch = patch;
        self.target.value = next;
        Ok(true)
    }
}
impl Editor {
    pub fn selected_drawing_priority(&self) -> Option<DrawingPriority> {
        if self.editing_context() != Some(EditingContext::Modeling)
            || self.is_busy()
            || self.exiting()
            || self.manual_active()
            || self.gesture_active()
        {
            return None;
        }
        let doc = self.document()?;
        if doc.has_pending_edit() {
            return None;
        }
        let [selected] = doc.context().selections.as_slice() else {
            return None;
        };
        doc.drawing_priority(selected)
    }
    pub fn begin_draw_order_nudge(&mut self, step: i32) -> Result<Option<DrawOrderNudge>> {
        let Some(mut target) = self.selected_drawing_priority() else {
            return Ok(None);
        };
        let Some(next) = target.next(step) else {
            return Ok(None);
        };
        let patch = target.patch(next)?;
        let token = self.begin_property_edit(
            self.editing_context_token().unwrap(),
            target.object.clone(),
            &patch,
        )?;
        if let Err(error) = self.update_property_edit(&token, &patch) {
            self.cancel_property_edit(&token);
            return Err(error);
        }
        target.patch = patch;
        target.value = next;
        Ok(Some(DrawOrderNudge { token, target }))
    }
}
