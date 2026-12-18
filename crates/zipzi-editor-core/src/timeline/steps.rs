//! Sparse choices share row selection and diamonds with shape tables.
//! They hold the last entered value and never interpolate or extend other axes.
use super::TimelineChannelId;
use crate::{Document, GridRow, ObjectKind as K, ObjectRef, ParameterGridKind as Kind};
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_core::{
    BindingAxis, BindingSample,
    function::{
        CHARACTER_INSTANCE as ROOT, Call, FunctionDef, FunctionEdit, StepTarget as T, StepTrack,
        StepValue as V, Target, TimelineTarget,
    },
    state::DocumentState,
};

pub(super) fn object(property: &T) -> ObjectRef {
    ObjectRef::new(
        match property {
            T::Attachment { .. } | T::SlotOrder { .. } => K::Slot,
            T::Sequence { .. } | T::MeshOrder { .. } => K::Mesh,
        },
        property.object(),
    )
}
pub(crate) fn step_label(model: &DocumentState, property: &T) -> Option<String> {
    let (name, field) = match property {
        T::Attachment { slot } => (&model.slot(slot)?.name, "Attachment"),
        T::SlotOrder { slot } => (&model.slot(slot)?.name, "Draw Order"),
        T::MeshOrder { mesh } => (&model.mesh(mesh)?.name, "Draw Order"),
        T::Sequence { mesh } => (&model.mesh(mesh)?.name, "Sequence"),
    };
    Some(format!("{name} · {field}"))
}
pub(super) fn setup(model: &DocumentState, property: &T) -> Option<V> {
    Some(match property {
        T::Attachment { slot } => V::Attachment {
            placeholder_id: model.slot(slot)?.setup_placeholder_id.clone(),
        },
        T::SlotOrder { slot } => V::Order {
            value: model.slot(slot)?.draw_order,
        },
        T::MeshOrder { mesh } => V::Order {
            value: model.mesh(mesh)?.draw_order.unwrap_or_default().round() as i32,
        },
        T::Sequence { mesh } => V::Sequence {
            frame: model.mesh_sequence(mesh)?.setup,
        },
    })
}

impl Document {
    pub fn parameter_step_candidates(&self) -> Vec<(String, TimelineChannelId)> {
        if self.linked_preview() {
            return vec![];
        }
        let model = self.model();
        let occupied = model
            .function_applications(ROOT)
            .filter_map(|a| match &a.target {
                Target::Steps { property } => Some(property.clone()),
                Target::Timeline {
                    channel: TimelineTarget::Attachment { slot },
                } => Some(T::Attachment { slot: slot.clone() }),
                Target::Timeline {
                    channel: TimelineTarget::Sequence { attachment },
                } => Some(T::Sequence {
                    mesh: attachment.clone(),
                }),
                _ => None,
            })
            .collect::<std::collections::HashSet<_>>();
        let mut rows = vec![];
        let mut add = |p: T| {
            if !occupied.contains(&p)
                && self.ensure_editable(&[object(&p)]).is_ok()
                && let Some(name) = step_label(&model, &p)
            {
                rows.push((
                    name,
                    TimelineChannelId::Property(StateProperty::Selection { member: p }),
                ));
            }
        };
        for id in model.slot_order() {
            add(T::Attachment { slot: id.clone() });
            add(T::SlotOrder { slot: id.clone() });
        }
        for id in model.mesh_order() {
            if model.slot_for_mesh(id).is_none() {
                add(T::MeshOrder { mesh: id.clone() });
            }
            if model
                .sequence_source(id)
                .is_ok_and(|(source, _)| source == id)
            {
                add(T::Sequence { mesh: id.clone() });
            }
        }
        rows
    }
}

pub(super) fn row(
    model: &DocumentState,
    property: &T,
    id: &str,
    call: &Call,
    parameter: &str,
    local: bool,
) -> Option<GridRow> {
    if call.arguments.get(StepTrack::INPUT)?.input()? != parameter {
        return None;
    }
    let FunctionDef::Steps(track) = model.function_definition(&call.function_id)? else {
        return None;
    };
    Some(GridRow {
        members: vec![],
        target: object(property),
        label: step_label(model, property)?,
        binding: id.into(),
        kind: Kind::Steps,
        extracted: !local,
        call: call.id.clone(),
        definition: call.function_id.clone(),
        output: StepTrack::OUTPUT.into(),
        axes: vec![BindingAxis {
            id: StepTrack::INPUT.into(),
            parameter_id: parameter.into(),
            samples: track
                .keys
                .iter()
                .map(|k| BindingSample {
                    id: k.id.clone(),
                    value: k.coordinate,
                })
                .collect(),
            keys: track.keys.iter().map(|k| k.coordinate).collect(),
        }],
        horizontal: 0,
        size: track.keys.len(),
    })
}
impl GridRow {
    pub fn step_edit(&self, model: &DocumentState, x: f32) -> Option<(FunctionEdit, bool)> {
        if self.kind != Kind::Steps || self.extracted {
            return None;
        }
        let FunctionDef::Steps(track) = model.function_definition(&self.definition)? else {
            return None;
        };
        let app = model
            .function_applications(ROOT)
            .find(|a| a.id == self.binding)?;
        let Target::Steps { property } = &app.target else {
            return None;
        };
        let key = track.sample(x);
        let value = key
            .map(|k| k.value.clone())
            .or_else(|| setup(model, property))?;
        Some((
            FunctionEdit::SetStep {
                id: self.binding.clone(),
                axis: self.axes[0].parameter_id.clone(),
                coordinate: x,
                property: property.clone(),
                value,
            },
            key.is_some(),
        ))
    }
}
