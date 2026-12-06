//! Inspector field eligibility and presentation changes during scalar previews.
use super::{Model, ObjectIndex, ObjectKind, ObjectRef};

impl ObjectIndex {
    pub(crate) fn refresh_property_preview(
        &mut self,
        model: &Model,
        object: &ObjectRef,
        draw_groups_changed: bool,
    ) -> bool {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.object_index_refresh");
        use ObjectKind as K;
        let id = &object.id;
        let refreshed = match object.kind {
            K::Mesh | K::Part | K::Deformer | K::Offscreen | K::Glue => {
                self.refresh_scene_label(model, object)
            }
            K::PhysicsGroup => self.refresh_physics_group(model, object),
            K::Parameter => model
                .parameter(id)
                .is_some_and(|p| self.set_name(object, &p.name)),
            K::Bone => model
                .bone_record(id)
                .is_some_and(|b| self.set_name(object, &b.bone.name)),
            K::Slot => model
                .slot(id)
                .is_some_and(|s| self.set_name(object, &s.name)),
            K::Motion | K::MotionGroup | K::MotionRegistration => {
                self.refresh_motion_labels(model, object)
            }
            _ => self.get(object).is_some(),
        };
        if refreshed && draw_groups_changed {
            self.refresh_draw_groups(model);
        }
        refreshed
    }
}

/// Writable authoring fields are guarded by the same descriptor policy as the inspector.
pub fn editable_property(kind: ObjectKind, field: &str) -> bool {
    crate::property_specs(kind)
        .iter()
        .any(|spec| spec.path == field && !spec.readonly)
}
