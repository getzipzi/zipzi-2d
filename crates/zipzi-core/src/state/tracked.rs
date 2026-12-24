use super::*;

// Only successful lookups count as touches. Avoid detaching a shared
// directory (or invalidating its cache) on a miss.
macro_rules! tracked_edits {
    ($($edit:ident, $field:ident, $domain:ident => $ty:ty $(, $project:expr)?;)*) => {
        impl DocumentBuilder {
            $(
                pub(super) fn $edit(&mut self, id: &str) -> Option<&mut $ty> {
                    self.content.$field.get(id)?;
                    self.touched.entry(RecordDomain::$domain).or_default().insert(id.to_owned());
                    self.content.$field.get_mut(id)$(.map($project))?
                }
            )*
        }
    };
}
tracked_edits! {
    parts_mut, parts, Part => Part;
    meshes_mut, meshes, Mesh => Mesh;
    transforms_mut, transforms, Transform => Transform;
    scene_bindings_mut, scene_bindings, SceneBinding => SceneBinding, FunctionRecord::edit;
    blend_bindings_mut, blend_bindings, BlendBinding => BlendShapeBinding, FunctionRecord::edit;
    glues_mut, glues, Glue => Glue, FunctionRecord::edit;
    offscreens_mut, offscreens, Offscreen => Offscreen, FunctionRecord::edit;
    expressions_mut, expressions, Expression => ExpressionAsset, FunctionRecord::edit;
    motions_mut, motions, Motion => MotionClipView, FunctionRecord::edit;
}

impl DocumentBuilder {
    pub(super) fn retain_assets(&mut self, keep: impl FnMut(&str, &AssetRecord) -> bool) {
        self.touched_assets.extend(self.content.assets.retain(keep));
    }
    pub(super) fn retain_parameters(&mut self, mut keep: impl FnMut(&str) -> bool) {
        let index = &mut self.content.parameter_runtime_ids;
        let removed = self.content.character_inputs.retain(|id, parameter| {
            if keep(id) {
                return true;
            }
            Arc::make_mut(index).remove(parameter.runtime_id());
            false
        });
        for id in &removed {
            self.write_function_mix(PropertyHost::Parameter(id), None);
        }
        self.touched_parameters.extend(removed);
    }

    pub(super) fn track_removals(&mut self, domain: RecordDomain, ids: Vec<String>) {
        if !ids.is_empty() {
            self.touched.entry(domain).or_default().extend(ids);
        }
    }

    pub(super) fn retain_blend_key_tables(
        &mut self,
        mut keep: impl FnMut(&str, &BlendShapeKeyTable) -> bool,
    ) {
        let removed = self
            .content
            .blend_key_tables
            .retain(|id, value| keep(id, value));
        self.track_removals(RecordDomain::BlendKeyTable, removed);
    }
    pub(super) fn retain_blend_constraints(
        &mut self,
        mut keep: impl FnMut(&str, &BlendShapeConstraint) -> bool,
    ) {
        let removed = self
            .content
            .blend_constraints
            .retain(|id, value| keep(id, value));
        self.track_removals(RecordDomain::BlendConstraint, removed);
    }
    pub(super) fn retain_expressions(
        &mut self,
        mut keep: impl FnMut(&str, &ExpressionAsset) -> bool,
    ) {
        let removed = self.content.expressions.retain(|id, value| keep(id, value));
        self.track_removals(RecordDomain::Expression, removed);
    }
    pub(super) fn retain_motions(&mut self, mut keep: impl FnMut(&str, &MotionClipView) -> bool) {
        let removed = self.content.motions.retain(|id, value| keep(id, value));
        for id in &removed {
            self.write_function_mix(PropertyHost::Motion(id), None);
        }
        self.track_removals(RecordDomain::Motion, removed);
    }
}
