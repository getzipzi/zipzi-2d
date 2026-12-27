use super::*;

#[cfg(test)]
#[path = "frame_payload_tests.rs"]
mod tests;

impl DocumentBuilder {
    /// A Mesh order edit changes drawing bounds while preserving the prepared
    /// geometry, hierarchy and selection grids.
    pub(super) fn prepare_mesh_draw_order_payload(
        &self,
    ) -> Result<Option<crate::evaluation::PreparedEvaluation>, Status> {
        if self.setup_touched
            || !self.touched_assets.is_empty()
            || !self.touched_parameters.is_empty()
            || !self.roots_touched.is_empty()
            || !self.scene_initializations.is_empty()
            || self.touched.len() != 1
        {
            return Ok(None);
        }
        let model = self.content.model();
        if let Some(ids) = self.touched.get(&RecordDomain::Mesh) {
            if !self.content.meshes.shares_order(&self.base.content.meshes) {
                return Ok(None);
            }
            for id in ids {
                let Some((old, new)) = self.base.mesh(id).zip(self.mesh(id)) else {
                    return Ok(None);
                };
                let mut layout = new.clone();
                layout.draw_order = old.draw_order;
                layout.appearance = old.appearance;
                if layout != *old {
                    return Ok(None);
                }
                model.validate_mesh_properties(new).into_result()?;
            }
        } else if let Some(ids) = self.touched.get(&RecordDomain::Binding) {
            if !self
                .content
                .bindings
                .shares_order(&self.base.content.bindings)
            {
                return Ok(None);
            }
            for id in ids {
                let Some((old, new)) = self.base.binding(id).zip(self.binding(id)) else {
                    return Ok(None);
                };
                if old.mesh_id != new.mesh_id
                    || old.axes != new.axes
                    || old.columns.positions != new.columns.positions
                {
                    return Ok(None);
                }
                model.validate_admitted_binding(new).into_result()?;
            }
        } else {
            return Ok(None);
        }
        let Ok(prepared) = self.base.prepared_evaluation() else {
            return Ok(None);
        };
        let mut prepared = prepared.clone();
        prepared.refresh_draw_group_bounds(&model);
        Ok(Some(prepared))
    }

    /// Labels, parameter defaults and standalone editor settings leave the
    /// evaluation layout intact. Check their own constraints before sharing it.
    pub(super) fn validate_metadata_payload(&self) -> Result<bool, Status> {
        if self.setup_touched || !self.scene_initializations.is_empty() {
            return Ok(false);
        }
        if !self.roots_touched.is_empty() {
            if self.roots_touched.len() != 1
                || !self.touched_assets.is_empty()
                || !self.touched_parameters.is_empty()
                || !self.touched.is_empty()
            {
                return Ok(false);
            }
            if self.roots_touched.contains(&RootDomain::DisplayInfo) {
                return self.validate_combined_parameter_payload();
            }
            if self.roots_touched.contains(&RootDomain::Pose) {
                let Some((old, new)) = self.base.pose().as_ref().zip(self.pose().as_ref()) else {
                    return Ok(false);
                };
                if old.id != new.id
                    || old.groups.len() != new.groups.len()
                    || !old.groups.iter().zip(&new.groups).all(|(a, b)| {
                        a.id == b.id
                            && (std::ptr::eq(&*a.entries, &*b.entries) || a.entries == b.entries)
                    })
                {
                    return Ok(false);
                }
                let status = self.content.model().validate_pose(new);
                return if status.is_ok() {
                    Ok(true)
                } else {
                    Err(status)
                };
            }
            if !self.roots_touched.contains(&RootDomain::EditorState) {
                return Ok(false);
            }
            if let Some(issue) = self
                .content
                .model()
                .editor_state_issues(self.editor_state())
                .into_iter()
                .next()
            {
                return Err(issue.status);
            }
            return Ok(true);
        }
        if !self.content.assets.shares_order(&self.base.content.assets)
            || !self
                .content
                .character_inputs
                .shares_order(&self.base.content.character_inputs)
        {
            return Ok(false);
        }
        for id in &self.touched_assets {
            let Some((old, new)) = self.base.asset(id).zip(self.asset(id)) else {
                return Ok(false);
            };
            let mut original = new.clone();
            original.name.clone_from(&old.name);
            if original != *old {
                return Ok(false);
            }
        }
        for id in &self.touched_parameters {
            let Some((old, new)) = self.base.parameter(id).zip(self.parameter(id)) else {
                return Ok(false);
            };
            let mut original = new.clone();
            original.name.clone_from(&old.name);
            original.default_value = old.default_value;
            if original != *old {
                return Ok(false);
            }
            if crate::document::validate_parameter_range(
                new.minimum,
                new.maximum,
                new.default_value,
            )
            .is_err()
            {
                return Err(Status::error(
                    "INVALID_PARAMETER",
                    format!(
                        "{}: require finite minimum < maximum and default in range",
                        new.id
                    ),
                ));
            }
        }
        for (domain, ids) in &self.touched {
            macro_rules! labels {
                ($records:ident, $get:ident) => {{
                    if !self
                        .content
                        .$records
                        .shares_order(&self.base.content.$records)
                    {
                        return Ok(false);
                    }
                    for id in ids {
                        let Some((old, new)) = self.base.$get(id).zip(self.$get(id)) else {
                            return Ok(false);
                        };
                        let mut original = new.clone();
                        original.name.clone_from(&old.name);
                        if original != *old {
                            return Ok(false);
                        }
                    }
                }};
            }
            match domain {
                RecordDomain::Mesh => labels!(meshes, mesh),
                RecordDomain::Transform => labels!(transforms, transform),
                RecordDomain::Part => labels!(parts, part),
                RecordDomain::Glue => labels!(glues, glue),
                RecordDomain::Offscreen => labels!(offscreens, offscreen),
                RecordDomain::Bone => {
                    if !self.content.bones.shares_order(&self.base.content.bones)
                        || !ids.iter().all(|id| self.bone_presentation_only(id))
                    {
                        return Ok(false);
                    }
                }
                RecordDomain::Expression => {
                    if !self
                        .content
                        .expressions
                        .shares_order(&self.base.content.expressions)
                    {
                        return Ok(false);
                    }
                    let model = self.content.model();
                    for id in ids {
                        let Some((old, new)) = self.base.expression(id).zip(self.expression(id))
                        else {
                            return Ok(false);
                        };
                        if old.id != new.id
                            || !old.shares_source_scene(new)
                            || old.extensions != new.extensions
                            || old.entries.len() != new.entries.len()
                            || !old
                                .entries
                                .iter()
                                .zip(&new.entries)
                                .all(|(a, b)| a.id == b.id && a.target == b.target)
                        {
                            return Ok(false);
                        }
                        model.validate_expression_fields(new).into_result()?;
                    }
                }
                _ => return Ok(false),
            }
        }
        Ok(true)
    }

    /// Check only touched records when all changes are to frame payloads. These
    /// fields leave identities, dependencies, sample grids, static geometry and
    /// drawing order bounds unchanged. Other edits use whole-graph validation.
    pub(super) fn validate_frame_payload(&self) -> Result<bool, Status> {
        if self.setup_touched
            || !self.touched_assets.is_empty()
            || !self.touched_parameters.is_empty()
            || !self.scene_initializations.is_empty()
        {
            return Ok(false);
        }
        if !self.roots_touched.is_empty() {
            if self.roots_touched.len() != 1
                || !self.roots_touched.contains(&RootDomain::Physics)
                || !self.touched.is_empty()
            {
                return Ok(false);
            }
            let Some((old, new)) = self.base.physics().as_ref().zip(self.physics().as_ref()) else {
                return Ok(false);
            };
            // Identities remain admitted in the base graph. Validate changed
            // rigs against those same parameter references and retain unchanged
            // rig Arcs without revalidating the scene's geometry and bindings.
            if old.id != new.id || old.identity_roles() != new.identity_roles() {
                return Ok(false);
            }
            let status = self.base.content.model().validate_physics(new, true);
            return if status.is_ok() {
                Ok(true)
            } else {
                Err(status)
            };
        }
        let model = self.content.model();
        for (domain, ids) in &self.touched {
            let unchanged_order = match domain {
                RecordDomain::Mesh => self.content.meshes.shares_order(&self.base.content.meshes),
                RecordDomain::Transform => self
                    .content
                    .transforms
                    .shares_order(&self.base.content.transforms),
                RecordDomain::Binding => self
                    .content
                    .bindings
                    .shares_order(&self.base.content.bindings),
                RecordDomain::SceneBinding => self
                    .content
                    .scene_bindings
                    .shares_order(&self.base.content.scene_bindings),
                _ => false,
            };
            if !unchanged_order {
                return Ok(false);
            }
            for id in ids {
                let status = match domain {
                    RecordDomain::Mesh => {
                        let Some((old, new)) = self.base.mesh(id).zip(self.mesh(id)) else {
                            return Ok(false);
                        };
                        let mut layout = new.clone();
                        layout.base_positions.clone_from(&old.base_positions);
                        layout.runtime_id.clone_from(&old.runtime_id);
                        layout.appearance = old.appearance;
                        layout.enabled = old.enabled;
                        layout.blend_mode = old.blend_mode;
                        layout.raw_blend_mode = old.raw_blend_mode;
                        layout.double_sided = old.double_sided;
                        layout.inverted_mask = old.inverted_mask;
                        layout.skinning.clone_from(&old.skinning);
                        if layout != *old || !same_mesh_skinning_layout(old, new) {
                            return Ok(false);
                        }
                        let status = model.validate_mesh_frame(new);
                        if status.is_ok() && !mesh_bind_positions_finite(old, new) {
                            return Err(Status::error(
                                "INVALID_SKINNING",
                                format!("{id}: Invalid bind coordinates or weight"),
                            ));
                        }
                        status
                    }
                    RecordDomain::Transform => {
                        let Some((old, new)) = self.base.transform(id).zip(self.transform(id))
                        else {
                            return Ok(false);
                        };
                        let shape = |t: &Transform| (t.warp.rows, t.warp.columns, t.warp.quad);
                        if shape(old) != shape(new) {
                            return Ok(false);
                        }
                        let mut layout = new.clone();
                        layout.warp.clone_from(&old.warp);
                        // Core reads weights from the current snapshot. The prepared
                        // plan only fixes the influence slots and their bone indices.
                        match (&old.warp_skinning, &new.warp_skinning) {
                            (Some(a), Some(b))
                                if Arc::ptr_eq(a, b)
                                    || (a.setup == b.setup
                                        && same_binding_layout(&a.binding, &b.binding)) =>
                            {
                                layout.warp_skinning.clone_from(&old.warp_skinning);
                            }
                            (None, None) => {}
                            _ => return Ok(false),
                        }
                        layout.appearance = old.appearance;
                        if layout != *old {
                            return Ok(false);
                        }
                        model.validate_transform(new)
                    }
                    RecordDomain::Binding => {
                        let Some((old, new)) = self.base.binding(id).zip(self.binding(id)) else {
                            return Ok(false);
                        };
                        if old.id != new.id
                            || old.mesh_id != new.mesh_id
                            || old.axes != new.axes
                            || old.columns.order != new.columns.order
                        {
                            return Ok(false);
                        }
                        model.validate_admitted_binding(new)
                    }
                    RecordDomain::SceneBinding => {
                        let Some((old, new)) =
                            self.base.scene_binding(id).zip(self.scene_binding(id))
                        else {
                            return Ok(false);
                        };
                        if old.id != new.id
                            || old.axes != new.axes
                            || !same_scene_track_layout(&old.track, &new.track)
                        {
                            return Ok(false);
                        }
                        model.validate_admitted_scene_binding(new)
                    }
                    _ => return Ok(false),
                };
                if !status.is_ok() {
                    return Err(status);
                }
            }
        }
        Ok(true)
    }
}

fn same_mesh_skinning_layout(old: &Mesh, new: &Mesh) -> bool {
    match (&old.skinning, &new.skinning) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b) || same_binding_layout(a, b),
        _ => false,
    }
}

fn same_binding_layout(
    a: &crate::skeleton::MeshSkinning,
    b: &crate::skeleton::MeshSkinning,
) -> bool {
    a.reference == b.reference
        && a.vertices.len() == b.vertices.len()
        && a.vertices.iter().zip(&b.vertices).all(|(a, b)| {
            a.vertex_id == b.vertex_id
                && a.influences.len() == b.influences.len()
                && a.influences.iter().zip(&b.influences).all(|(a, b)| {
                    a.id == b.id
                        && a.bind.bone_id == b.bind.bone_id
                        // The prepared table may retain positive bone dependencies.
                        && b.bind.weight.is_finite()
                        && b.bind.weight >= 0.
                        && (a.bind.weight > 0.) == (b.bind.weight > 0.)
                })
        })
}

fn mesh_bind_positions_finite(old: &Mesh, new: &Mesh) -> bool {
    new.skinning.as_ref().is_none_or(|new| {
        old.skinning
            .as_ref()
            .is_some_and(|old| Arc::ptr_eq(old, new))
            || new
                .vertices
                .iter()
                .flat_map(|v| &v.influences)
                .all(|i| i.bind.local.x.is_finite() && i.bind.local.y.is_finite())
    })
}

fn same_scene_track_layout(old: &SceneTrack, new: &SceneTrack) -> bool {
    if old.target_id() != new.target_id() || old.len() != new.len() {
        return false;
    }
    match (old, new) {
        (SceneTrack::Properties(a), SceneTrack::Properties(b)) => {
            a.target == b.target
                && a.domain == b.domain
                && a.ports == b.ports
                && a.outputs.len() == b.outputs.len()
                && a.outputs.iter().all(|(port, x)| {
                    b.outputs.get(port).is_some_and(|y| {
                        use crate::function::Column::*;
                        x.cells() == y.cells()
                            && match (x, y) {
                                (Scalar { unit: a, .. }, Scalar { unit: b, .. }) => a == b,
                                (
                                    WarpPoints {
                                        rows: r,
                                        columns: c,
                                        ..
                                    },
                                    WarpPoints {
                                        rows: y,
                                        columns: x,
                                        ..
                                    },
                                ) => (r, c) == (y, x),
                                (Reflection { .. }, Reflection { .. })
                                | (Coordinate { .. }, Coordinate { .. }) => true,
                                _ => false,
                            }
                    })
                })
        }
        _ => false,
    }
}
