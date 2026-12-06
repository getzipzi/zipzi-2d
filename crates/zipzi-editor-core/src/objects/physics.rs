//! Incremental labels for the authored physics dependency graph.
use super::{Model, ObjectIndex, ObjectKind, ObjectRef, RelationKind};

impl ObjectIndex {
    pub(crate) fn refresh_physics_asset(
        &mut self,
        model: &zipzi_core::state::DocumentState,
        before: &zipzi_core::document::PhysicsAsset,
    ) -> bool {
        let Some(after) = model.physics().as_deref() else {
            return false;
        };
        if before.id != after.id || before.data.settings.len() != after.data.settings.len() {
            return false;
        }
        let labels_changed = before.data.meta.dictionary != after.data.meta.dictionary;
        for (old, new) in before.data.settings.iter().zip(&after.data.settings) {
            let same_rig = std::sync::Arc::ptr_eq(old, new);
            if !same_rig
                && (old.id != new.id
                    || !old.entity_ids().eq(new.entity_ids())
                    || old.inputs.len() != new.inputs.len()
                    || old.outputs.len() != new.outputs.len()
                    || !old
                        .inputs
                        .iter()
                        .zip(&new.inputs)
                        .all(|(a, b)| a.source == b.source)
                    || !old
                        .outputs
                        .iter()
                        .zip(&new.outputs)
                        .all(|(a, b)| a.destination == b.destination && a.node_id == b.node_id))
            {
                return false;
            }
            if (!same_rig || labels_changed)
                && !self.refresh_physics_group(
                    model,
                    &ObjectRef::new(ObjectKind::PhysicsGroup, &new.id),
                )
            {
                return false;
            }
        }
        true
    }

    pub(super) fn refresh_physics_group(&mut self, model: &Model, object: &ObjectRef) -> bool {
        let Some(asset) = model.physics() else {
            return false;
        };
        let Ok(rig) = crate::property::physics::group(asset, object) else {
            return false;
        };
        let name = asset
            .data
            .meta
            .dictionary
            .iter()
            .find(|entry| entry.id == rig.id)
            .map_or(rig.id.as_str(), |entry| entry.name.as_str());
        if !self.set_name(object, name) {
            return false;
        }
        for input in &rig.inputs {
            let child = ObjectRef::new(ObjectKind::PhysicsInput, &input.id);
            if !self.set_name(&child, &format!("{:?} input", input.kind)) {
                return false;
            }
            let detail = format!(
                "{:?} · weight {} · reflect {}; saved configuration",
                input.kind, input.weight, input.reflect
            );
            for &edge in self.structure.outgoing.get(&child).into_iter().flatten() {
                if self.relations[edge].kind == RelationKind::PhysicsInput
                    && self.relations[edge].detail != detail
                {
                    self.relations[edge].detail = detail.clone();
                }
            }
        }
        for output in &rig.outputs {
            let child = ObjectRef::new(ObjectKind::PhysicsOutput, &output.id);
            if !self.set_name(&child, &format!("{:?} output", output.kind)) {
                return false;
            }
            let detail = format!(
                "{:?} · node {} · weight {} · scale {}; saved configuration",
                output.kind, output.node_id, output.weight, output.scale
            );
            for &edge in self.structure.outgoing.get(&child).into_iter().flatten() {
                if self.relations[edge].kind == RelationKind::PhysicsOutput
                    && self.relations[edge].detail != detail
                {
                    self.relations[edge].detail = detail.clone();
                }
            }
        }
        let mut inputs = rig.inputs.iter();
        let mut outputs = rig.outputs.iter();
        for &edge in self.structure.outgoing.get(object).into_iter().flatten() {
            let detail = match self.relations[edge].kind {
                RelationKind::PhysicsInput => {
                    let Some(input) = inputs.next() else {
                        return false;
                    };
                    format!(
                        "{:?} · weight {} · reflect {}; saved configuration",
                        input.kind, input.weight, input.reflect
                    )
                }
                RelationKind::PhysicsOutput => {
                    let Some(output) = outputs.next() else {
                        return false;
                    };
                    format!(
                        "{:?} · node {} · weight {} · scale {}; saved configuration",
                        output.kind, output.node_id, output.weight, output.scale
                    )
                }
                _ => continue,
            };
            if self.relations[edge].detail != detail {
                self.relations[edge].detail = detail;
            }
        }
        true
    }
}
