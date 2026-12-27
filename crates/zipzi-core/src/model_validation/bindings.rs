use super::*;

pub(crate) fn validate_mesh_positions(id: &str, vertices: usize, positions: &[Vec2]) -> Status {
    if positions.len() != vertices {
        return Status::error("INVALID_LENGTH", format!("{id}: positions must match mesh"));
    }
    validate_positions(positions)
}

pub(crate) fn validate_warp_shape(id: &str, target: &Transform, form: &crate::WarpShape) -> Status {
    if form.positions.len() != target.warp.points.len() {
        return Status::error("INVALID_LENGTH", id);
    }
    if let Some(controller) = &form.bezier {
        if target
            .warp_authoring
            .as_ref()
            .and_then(|settings| settings.bezier_grid)
            .is_some_and(|grid| (grid.rows, grid.columns) != (controller.rows, controller.columns))
        {
            return Status::error(
                "INVALID_WARP_BEZIER",
                "Keyform controller density differs from the Warp editing configuration",
            );
        }
    }
    validate_warp_row(form)
}

pub(crate) fn validate_warp_row(form: &crate::WarpShape) -> Status {
    if let Some(controller) = &form.bezier {
        let status = controller.validate();
        if !status.is_ok() {
            return status;
        }
    }
    let status = validate_positions(&form.positions);
    if !status.is_ok() {
        return status;
    }
    Status::ok()
}

#[cfg(test)]
thread_local! {
    static VALIDATION_COUNTS: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}
#[cfg(test)]
pub(crate) fn count_mesh_validation() {
    VALIDATION_COUNTS.with(|counts| {
        let (mesh, scene) = counts.get();
        counts.set((mesh + 1, scene));
    });
}
#[cfg(test)]
pub(crate) fn take_validation_counts() -> (usize, usize) {
    VALIDATION_COUNTS.with(|counts| counts.replace((0, 0)))
}
impl Model<'_> {
    // Touched bindings are normalized before whole-document identity admission.
    // The admitted path still checks references and keyforms against the candidate.
    fn normalize_binding_ids(&self, owner: &str, axes: &mut [BindingAxis]) -> Result<(), Status> {
        self.normalize_owner_axes(owner, axes)?;
        self.check_binding_ids(
            owner,
            axes.iter().flat_map(|axis| {
                std::iter::once(axis.id.clone()).chain(axis.samples.iter().map(|s| s.id.clone()))
            }),
        )
    }

    pub(crate) fn canonicalize_binding(&self, binding: &mut MeshBinding) -> Status {
        self.canonicalize_binding_forms(binding, false)
    }

    pub(crate) fn validate_admitted_binding(&self, binding: &MeshBinding) -> Status {
        #[cfg(test)]
        count_mesh_validation();
        self.canonicalize_binding_forms(&mut binding.clone(), true)
    }

    fn canonicalize_binding_forms(
        &self,
        b: &mut MeshBinding,
        identities_validated: bool,
    ) -> Status {
        #[cfg(feature = "bench-instrumentation")]
        let _span = crate::benchmark::span("core.canonicalize_binding");
        if !identities_validated {
            if let Err(status) = self.normalize_binding_ids(&b.id, &mut b.axes) {
                return status;
            }
        }
        if !valid_uuid(&b.id) {
            return Status::error(
                "INVALID_ID",
                format!("{}: binding requires a canonical UUID", b.id),
            );
        }
        let mesh = match self.get_mesh(&b.mesh_id) {
            Some(m) => m,
            None => {
                return Status::error("MISSING_MESH", format!("{}.mesh_id: {}", b.id, b.mesh_id));
            }
        };
        if let Some(old) = self.binding_for_mesh(&b.mesh_id) {
            if old.id != b.id {
                return Status::error(
                    "BINDING_CONFLICT",
                    format!("{}: mesh positions already bound by {}", b.id, old.id),
                );
            }
        }
        // An undriven binding owns no duplicate of the Mesh's base shape.
        if b.axes.iter().all(|a| a.parameter_id.is_empty()) {
            return if b.columns.is_empty() {
                Status::ok()
            } else {
                Status::error("ZERO_AXIS_KEYFORMS", "Edit the target base shape instead")
            };
        }
        if b.axes.len() > 16 {
            return Status::error(
                "INVALID_BINDING",
                format!("{}: bindings support 1..16 axes", b.id),
            );
        }
        let mut total = 1usize;
        let mut seen = HashSet::new();
        for axis in b.axes.iter().filter(|a| !a.parameter_id.is_empty()) {
            let p = match self.get_parameter(&axis.parameter_id) {
                Some(p) => p,
                None => {
                    return Status::error(
                        "MISSING_PARAMETER",
                        format!("{}.axes: {}", b.id, axis.parameter_id),
                    );
                }
            };
            if !seen.insert(p.id.clone()) {
                return Status::error("DUPLICATE_AXIS", format!("{}.axes: {}", b.id, p.id));
            }
            if p.kind != ParameterKind::Normal {
                return Status::error("INVALID_PARAMETER_KIND", &p.id);
            }
            if axis.keys.is_empty() || axis.keys.len() > (i32::MAX as usize) / total {
                return Status::error(
                    "INVALID_KEYS",
                    format!("{}.axes: empty or overflowing key grid", b.id),
                );
            }
            total *= axis.keys.len();
            for (i, &k) in axis.keys.iter().enumerate() {
                if !k.is_finite()
                    || k < p.minimum
                    || k > p.maximum
                    || (i > 0 && k <= axis.keys[i - 1])
                {
                    return Status::error(
                        "INVALID_KEYS",
                        format!(
                            "{}.axes[{}]: finite, strictly increasing keys within parameter range required",
                            b.id, p.id
                        ),
                    );
                }
            }
        }
        if b.columns.lengths().any(|n| n != total) {
            return Status::error(
                "INCOMPLETE_KEYFORMS",
                format!("{}: require every Cartesian key combination", b.id),
            );
        }
        if let Some(values) = &b.columns.positions {
            for row in values.iter() {
                let status = validate_mesh_positions(&b.id, mesh.vertex_ids.len(), row);
                if !status.is_ok() {
                    return status;
                }
            }
        }
        if b.columns.components.iter().any(Option::is_some) {
            for i in 0..total {
                let status =
                    validate_appearance(&b.columns.appearance(i, Default::default()), &b.id);
                if !status.is_ok() {
                    return status;
                }
            }
        }
        if let Some(order) = &b.columns.order {
            for &z in order.iter().flatten() {
                let status = validate_draw_order(z, &b.id);
                if !status.is_ok() {
                    return status;
                }
            }
        }
        Status::ok()
    }
    pub(crate) fn canonicalize_scene_binding(&self, binding: &mut SceneBinding) -> Status {
        self.canonicalize_scene_binding_forms(binding, false)
    }

    pub(crate) fn validate_admitted_scene_binding(&self, binding: &SceneBinding) -> Status {
        #[cfg(test)]
        VALIDATION_COUNTS.with(|counts| {
            let (mesh, scene) = counts.get();
            counts.set((mesh, scene + 1));
        });
        self.canonicalize_scene_binding_forms(&mut binding.clone(), true)
    }

    fn canonicalize_scene_binding_forms(
        &self,
        b: &mut SceneBinding,
        identities_validated: bool,
    ) -> Status {
        #[cfg(feature = "bench-instrumentation")]
        let _span = crate::benchmark::span("core.canonicalize_scene_binding");
        if !identities_validated {
            if let Err(status) = self.normalize_binding_ids(&b.id, &mut b.axes) {
                return status;
            }
        }
        if !valid_uuid(&b.id) {
            return Status::error("INVALID_ID", &b.id);
        }
        let t = self.get_transform(b.target_id());
        let p = self.get_part(b.target_id());
        let is_bone = self
            .content
            .rig
            .is_some_and(|rig| rig.bone(b.target_id()).is_some());
        if t.is_none() && p.is_none() && !is_bone {
            return Status::error("MISSING_OBJECT", b.target_id());
        }
        for old in self
            .bindings_for_scene(b.target_id())
            .filter(|old| old.id != b.id)
        {
            let conflict = match (&b.track, &old.track) {
                (SceneTrack::Properties(a), SceneTrack::Properties(b)) => {
                    (a.domain && b.domain) || a.ports.keys().any(|k| b.ports.contains_key(k))
                }
                _ => true,
            };
            if conflict {
                return Status::error(
                    "BINDING_CONFLICT",
                    format!("{}: {} and {}", b.target_id(), b.id, old.id),
                );
            }
        }
        let target_matches = match &b.track {
            SceneTrack::Part { .. } => p.is_some(),
            SceneTrack::Properties(samples) => match &samples.target {
                SpaceParentId::Bone(_) => is_bone,
                SpaceParentId::Warp(_) => t.is_some(),
            },
        };
        if !target_matches {
            return Status::error("INVALID_BINDING_TARGET", &b.id);
        }
        if let SceneTrack::Properties(samples) = &b.track {
            let size = t.map(|t| (t.warp.rows, t.warp.columns));
            if let Err(e) = crate::function::validate_shape_samples(&b.id, samples, size) {
                return e;
            }
        }
        if b.axes.iter().all(|a| a.parameter_id.is_empty()) {
            return if b.track.is_empty() {
                Status::ok()
            } else {
                Status::error("ZERO_AXIS_KEYFORMS", &b.id)
            };
        }
        if b.axes.len() > 16 {
            return Status::error("INVALID_BINDING", &b.id);
        }
        let mut total = 1usize;
        let mut seen = HashSet::new();
        for a in b.axes.iter().filter(|a| !a.parameter_id.is_empty()) {
            let param = match self.get_parameter(&a.parameter_id) {
                Some(param) => param,
                None => return Status::error("MISSING_PARAMETER", &a.parameter_id),
            };
            if !seen.insert(a.parameter_id.clone()) {
                return Status::error("DUPLICATE_AXIS", &b.id);
            }
            if param.kind != ParameterKind::Normal {
                return Status::error("INVALID_PARAMETER_KIND", &param.id);
            }
            if a.keys.is_empty() || a.keys.len() > (i32::MAX as usize) / total {
                return Status::error("INVALID_KEYS", &b.id);
            }
            total *= a.keys.len();
            for (i, &k) in a.keys.iter().enumerate() {
                if !k.is_finite()
                    || k < param.minimum
                    || k > param.maximum
                    || (i > 0 && k <= a.keys[i - 1])
                {
                    return Status::error("INVALID_KEYS", &b.id);
                }
            }
        }
        if let SceneTrack::Properties(samples) = &b.track {
            use crate::function::{validate_table, GridAxis, SampleTable, Sampling};
            let table = SampleTable {
                axes: b
                    .axes
                    .iter()
                    .map(|a| GridAxis {
                        id: a.id.clone(),
                        samples: a.samples.clone(),
                        unassigned: a.parameter_id.is_empty(),
                    })
                    .collect::<Vec<_>>()
                    .into(),
                outputs: samples.outputs.clone(),
                sampling: Sampling::Ordinary,
            };
            if samples.outputs.values().any(|c| c.cells() != total) {
                return Status::error("INCOMPLETE_KEYFORMS", &b.id);
            }
            if let Err(e) = validate_table(&b.id, &table) {
                return e;
            }
            if let Some(rows) = samples.lattices() {
                for row in rows {
                    let status = validate_warp_shape(&b.id, t.unwrap(), row);
                    if !status.is_ok() {
                        return status;
                    }
                }
            }
            return Status::ok();
        }
        let SceneTrack::Part { keyforms, .. } = &b.track else {
            unreachable!()
        };
        if total != keyforms.len() {
            return Status::error("INCOMPLETE_KEYFORMS", &b.id);
        }
        for f in keyforms {
            let s = validate_draw_order(f.draw_order, &b.id);
            if !s.is_ok() {
                return s;
            }
        }
        let layout = crate::function::GridLayout::new(&b.axes);
        let mut ordered = vec![usize::MAX; total];
        let mut normalize = |source_slot: usize,
                             keys: &mut Vec<f32>,
                             samples: &mut Vec<String>|
         -> Result<(), Status> {
            crate::model_validation::binding_coordinates::coordinates(&b.axes, keys, samples)?;
            let index = layout.ordered_slot(samples)?;
            if ordered[index] != usize::MAX {
                return Err(Status::error("DUPLICATE_KEYFORM", &b.id));
            }
            ordered[index] = source_slot;
            Ok(())
        };
        let status = b
            .track
            .part_keyforms_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
            .try_for_each(|(i, f)| normalize(i, &mut f.keys, &mut f.samples));
        if let Err(s) = status {
            return s;
        }
        if let Some(os) = self.offscreen_for_part(b.target_id()) {
            if !os.part_keyform_indices.is_empty() && os.part_keyform_indices.len() != total {
                return Status::error(
                    "INVALID_LENGTH",
                    format!(
                        "{}: update offscreen mapping before changing Part keyform count",
                        os.id
                    ),
                );
            }
        }
        if let Some(previous) = self.get_scene_binding(&b.id) {
            if previous.target_id() != b.target_id() {
                if let Some(os) = self.offscreen_for_part(previous.target_id()) {
                    if !os.part_keyform_indices.is_empty() {
                        return Status::error("OBJECT_REFERENCED", &os.id);
                    }
                }
            }
        }
        let forms = b.track.part_keyforms_mut().unwrap();
        let mut old: Vec<_> = forms.drain(..).map(Some).collect();
        forms.extend(ordered.into_iter().map(|i| old[i].take().unwrap()));
        Status::ok()
    }
}
