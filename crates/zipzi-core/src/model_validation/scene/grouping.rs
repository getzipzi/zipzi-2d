//! Insert a neutral parent without changing the selected roots' evaluated shape.
use super::super::organization::SceneWorkspace;
use super::*;
use crate::{skeleton::Inherit, DeltaKeyforms, PreciseVec2, WarpBezier};
use std::sync::Arc;

#[derive(Clone, Copy)]
struct Coordinates([f64; 4]);
impl Coordinates {
    fn point(self, p: Vec2) -> Vec2 {
        let [x, y, w, h] = self.0;
        Vec2::new(((p.x as f64 - x) / w) as f32, ((p.y as f64 - y) / h) as f32)
    }
    fn delta(self, p: Vec2) -> Vec2 {
        Vec2::new(
            (p.x as f64 / self.0[2]) as f32,
            (p.y as f64 / self.0[3]) as f32,
        )
    }
    fn points(self, points: &mut [Vec2]) {
        for p in points {
            *p = self.point(*p);
        }
    }
    fn bezier(self, bezier: &mut Option<WarpBezier>) {
        if let Some(bezier) = bezier {
            for node in &mut bezier.nodes {
                node.position = self.point(node.position);
                self.points(&mut node.handles);
            }
        }
    }
}

impl Model<'_> {
    /// Creation and selection parenting share one isolated domain conversion.
    /// An existing Warp is passed through at its exact lattice resolution.
    pub fn plan_deformer_group(
        &self,
        create: SceneEdit,
        sources: Vec<String>,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<SceneChanges, Status> {
        control.checkpoint()?;
        let selected: HashSet<_> = sources.iter().cloned().collect();
        let frame_bytes = self.mesh_order().iter().fold(0usize, |bytes, id| {
            bytes.saturating_add(
                self.get_mesh(id)
                    .unwrap()
                    .base_positions
                    .len()
                    .saturating_mul(8 * std::mem::size_of::<Vec2>()),
            )
        });
        let cost = limits.check_conversion(
            sources.len(),
            crate::state::scene_payload(self, &selected).saturating_add(frame_bytes),
        )?;
        let SceneEdit::Create {
            id,
            name,
            object,
            part_id,
            before,
            ..
        } = create
        else {
            return Err(Status::error(
                "EXPECTED_DEFORMER_CREATION",
                "Create a Warp or Bone",
            ));
        };
        let (warp, requested_origin) = match object {
            SceneCreate::Warp { .. } => (true, None),
            SceneCreate::Bone { origin } => (false, origin),
            _ => return Err(Status::error("EXPECTED_DEFORMER_CREATION", &id)),
        };
        let selected: HashSet<_> = sources.iter().cloned().collect();
        if selected.is_empty() || selected.len() != sources.len() {
            return Err(Status::error(
                "INVALID_DEFORMER_SELECTION",
                "Select each source once",
            ));
        }
        for source in &sources {
            if self.scene_deformer_parent(source).is_none() {
                return Err(Status::error("EXPECTED_DEFORMATION_MEMBERS", source));
            }
        }
        let mut seen = HashSet::new();
        let roots: Vec<_> = self
            .hierarchy_order()
            .deformation
            .iter()
            .chain(self.transform_order())
            .chain(self.spatial_bone_ids())
            .chain(self.mesh_order())
            .filter(|source| selected.contains(*source) && seen.insert((*source).clone()))
            .filter(|source| {
                let mut parent = self.scene_deformer_parent(source).unwrap_or("");
                while !parent.is_empty() {
                    if selected.contains(parent) {
                        return false;
                    }
                    parent = self.scene_deformer_parent(parent).unwrap_or("");
                }
                true
            })
            .cloned()
            .collect();
        let parent = self
            .scene_deformer_parent(&roots[0])
            .unwrap_or("")
            .to_owned();
        if roots
            .iter()
            .any(|source| self.scene_deformer_parent(source) != Some(parent.as_str()))
        {
            return Err(Status::error(
                "DEFORMER_GROUP_DIFFERENT_PARENTS",
                "Selected roots must share a deformation parent",
            ));
        }
        let old_warp = self.get_transform(&parent).map(|t| &t.warp);
        // Keep signed direction inheritance intact when inserting a node in
        // a direction chain. Reflection is local and would not propagate.
        let direction = self
            .content
            .bones
            .get(&parent)
            .is_some_and(|r| r.bone.inherit == Inherit::Direction);
        if !warp && direction && self.mirrored_for_group(&parent) {
            return Err(Status::error("BONE_GROUP_REFLECTION_UNPROVEN", &parent));
        }
        let bone_coordinates = if !warp && old_warp.is_some() {
            Some(
                self.bone_group_coordinates(&parent)
                    .ok_or_else(|| Status::error("BONE_GROUP_UNDER_WARP_UNPROVEN", &parent))?,
            )
        } else {
            None
        };
        let mut bounds: Option<[f64; 4]> = None;
        let mut add = |p: Vec2| {
            let (x, y) = (p.x as f64, p.y as f64);
            bounds = Some(bounds.map_or([x, y, x, y], |[a, b, c, d]| {
                [a.min(x), b.min(y), c.max(x), d.max(y)]
            }));
        };
        for source in &roots {
            control.checkpoint()?;
            if let Some(mesh) = self.get_mesh(source) {
                for p in &mesh.base_positions {
                    add(*p);
                }
                if let Some(binding) = self.binding_for_mesh(source) {
                    for points in binding.columns.position_rows() {
                        for p in points {
                            add(*p);
                        }
                    }
                }
            } else if let Some(transform) = self.get_transform(source) {
                for p in &transform.warp.points {
                    add(*p);
                }
            } else if let Some(record) = self.content.bones.get(source) {
                let p = record.bone.setup;
                add(Vec2::new(p.x as f32, p.y as f32));
            }
        }
        let bounds = bounds.unwrap_or([0., 0., 1., 1.]);
        let extent = (bounds[2] - bounds[0]).max(bounds[3] - bounds[1]).max(1.);
        let padding = extent * 0.05;
        let bounds = [
            bounds[0] - padding,
            bounds[1] - padding,
            bounds[2] + padding,
            bounds[3] + padding,
        ];
        let mut coordinates = (warp && old_warp.is_none()).then_some(Coordinates([
            bounds[0],
            bounds[1],
            bounds[2] - bounds[0],
            bounds[3] - bounds[1],
        ]));
        let parent_id = (!parent.is_empty()).then_some(parent.clone());
        let mut create = self.plan_scene_edit_with_control(
            SceneEdit::Create {
                id: id.clone(),
                name,
                object: if warp {
                    SceneCreate::Warp {
                        bounds: Some(if old_warp.is_some() {
                            [0., 0., 1., 1.]
                        } else {
                            bounds.map(|v| v as f32)
                        }),
                    }
                } else {
                    // Measure against the neutral basis at local zero. The normal
                    // creation default under Warp is the center of its UV domain.
                    SceneCreate::Bone {
                        origin: Some(PreciseVec2::default()),
                    }
                },
                part_id,
                parent_id,
                before,
                deformation_before: Some(roots[0].clone()),
            },
            limits,
            control,
        )?;
        let mut candidate = SceneWorkspace::new(self);
        if direction && !warp {
            create.domain.delta.created_bones[0].bone.inherit = Inherit::Direction;
        }
        candidate.apply(&create.domain.delta);
        if !warp {
            let mut c = bone_coordinates.unwrap_or(Coordinates([0., 0., 1., 1.]));
            let origin = match requested_origin {
                Some(p) => p,
                None => candidate
                    .model()
                    .bone_group_origin(&id, &roots, c, control)?,
            };
            c.0[0] = origin.x;
            c.0[1] = origin.y;
            coordinates = Some(c);
            let bone = &mut create.domain.delta.created_bones[0].bone;
            bone.setup.x = origin.x;
            bone.setup.y = origin.y;
            if !bone.valid_setup() {
                return Err(Status::error("INVALID_BONE_SETUP", &id));
            }
            candidate.apply(&Delta {
                bones: vec![bone.clone()],
                ..Default::default()
            });
        }
        if let Some(old) = old_warp.filter(|_| warp) {
            let mut transform = candidate.model().get_transform(&id).unwrap().clone();
            let w = &mut transform.warp;
            w.rows = old.rows;
            w.columns = old.columns;
            w.quad = old.quad;
            w.points = (0..=old.rows)
                .flat_map(|row| {
                    (0..=old.columns).map(move |column| {
                        Vec2::new(
                            column as f32 / old.columns as f32,
                            row as f32 / old.rows as f32,
                        )
                    })
                })
                .collect();
            candidate
                .model()
                .validate_transform(&transform)
                .into_result()?;
            candidate.transforms.insert(id.clone(), Arc::new(transform));
        }
        let reparent = candidate.model().plan_scene_edit_with_control(
            SceneEdit::Reparent {
                edit: ReparentEdit::keep_local(sources, id.clone()),
            },
            limits,
            control,
        )?;
        candidate.apply(&reparent.domain.delta);
        // The Builder captures the final inserted deformer after all child
        // coordinate conversions have been installed and validated.
        let mut plan = self.empty_scene_plan();
        plan.domain.affected = reparent.domain.affected;
        if warp {
            let mut transform = candidate.model().get_transform(&id).unwrap().clone();
            transform.original_shape = None;
            plan.domain.delta.transforms.push(transform);
        } else {
            plan.domain.delta.created_bones = create.domain.delta.created_bones;
        }
        plan.domain.affected.push(id.clone());
        for source in &roots {
            control.checkpoint()?;
            if let Some(mesh) = candidate.meshes.get(source) {
                let mut mesh = (**mesh).clone();
                if let Some(c) = coordinates {
                    c.points(&mut mesh.base_positions);
                }
                plan.domain.delta.meshes.push(mesh);
                if let Some(binding) = self.binding_for_mesh(source) {
                    let mut binding = binding.clone();
                    if let Some(c) = coordinates {
                        for points in binding.columns.position_rows_mut() {
                            c.points(points);
                        }
                    }
                    if self.get_binding(&binding.id) != Some(&binding) {
                        plan.domain.affected.push(binding.id.clone());
                        plan.domain.delta.bindings.push(binding);
                    }
                }
            } else if self.get_transform(source).is_some() {
                let mut transform = candidate.model().get_transform(source).unwrap().clone();
                if let Some(c) = coordinates {
                    c.points(&mut transform.warp.points);
                    c.bezier(&mut transform.warp.bezier);
                }
                plan.domain.delta.transforms.push(transform);
                if let Some(binding) = self.warp_binding(source) {
                    let mut binding = binding.clone();
                    if let Some(c) = coordinates {
                        for row in binding
                            .track
                            .properties_mut()
                            .unwrap()
                            .lattices_mut()
                            .unwrap()
                        {
                            let row = Arc::make_mut(row);
                            c.points(&mut row.positions);
                            c.bezier(&mut row.bezier);
                        }
                    }
                    if self.get_scene_binding(&binding.id) != Some(&binding) {
                        plan.domain.affected.push(binding.id.clone());
                        plan.domain.delta.scene_bindings.push(binding);
                    }
                }
            } else {
                let mut bone = candidate
                    .model()
                    .content
                    .bones
                    .get(source)
                    .unwrap()
                    .bone
                    .clone();
                if let Some(c) = coordinates {
                    if warp && bone.inherit != Inherit::Direction && !parent.is_empty() {
                        return Err(Status::error("BONE_SETUP_NOT_PRESERVED", source));
                    }
                    bone.setup.x = (bone.setup.x - c.0[0]) / c.0[2];
                    bone.setup.y = (bone.setup.y - c.0[1]) / c.0[3];
                    for binding in self.bindings_for_scene(source) {
                        let mut binding = binding.clone();
                        let samples = binding.track.properties_mut().unwrap();
                        for (i, field) in ["x", "y"].iter().enumerate() {
                            if let Some(crate::function::Column::Coordinate { values }) =
                                samples.column_mut(field)
                            {
                                for v in Arc::make_mut(values) {
                                    *v = (*v - c.0[i]) / c.0[i + 2];
                                }
                            }
                        }
                        if self.get_scene_binding(&binding.id) != Some(&binding) {
                            plan.domain.affected.push(binding.id.clone());
                            plan.domain.delta.scene_bindings.push(binding);
                        }
                    }
                }
                plan.domain.delta.bones.push(bone);
            }
            if let Some(c) = coordinates {
                for binding in self.blend_bindings_for_target(source) {
                    let mut binding = binding.clone();
                    match &mut binding.keyforms {
                        DeltaKeyforms::Mesh(forms) => {
                            for form in forms {
                                for p in &mut form.positions {
                                    *p = c.delta(*p);
                                }
                            }
                        }
                        DeltaKeyforms::Warp(forms) => {
                            for form in forms {
                                for p in &mut form.points {
                                    *p = c.delta(*p);
                                }
                            }
                        }
                        DeltaKeyforms::Bone(forms) => {
                            for form in forms {
                                if let Some(p) = &mut form.origin {
                                    *p = c.delta(*p);
                                }
                            }
                        }
                        _ => return Err(Status::error("WRONG_SHAPE_TARGET", &binding.id)),
                    }
                    if self.get_blend_binding(&binding.id) != Some(&binding) {
                        plan.domain.affected.push(binding.id.clone());
                        plan.domain.delta.blends.push(binding);
                    }
                }
            }
            plan.domain.affected.push(source.clone());
        }
        plan.domain.delta.hierarchy = Some(candidate.model().hierarchy_order().clone());
        plan.domain.affected.sort();
        plan.domain.affected.dedup();
        plan.cost = Some(cost);
        Ok(plan)
    }

    fn bone_group_origin(
        &self,
        id: &str,
        roots: &[String],
        coordinates: Coordinates,
        control: &ConversionControl,
    ) -> Result<PreciseVec2, Status> {
        let mut frame = crate::DrawableFrame::default();
        crate::evaluation::evaluate_frame_including_hidden(self, &Default::default(), &mut frame)
            .into_result()?;
        let roots: HashSet<_> = roots.iter().map(String::as_str).collect();
        let mut bounds: Option<[f64; 4]> = None;
        let add = |bounds: &mut Option<[f64; 4]>, p: Vec2| {
            let (x, y) = (f64::from(p.x), f64::from(p.y));
            *bounds = Some(bounds.map_or([x, y, x, y], |[a, b, c, d]| {
                [a.min(x), b.min(y), c.max(x), d.max(y)]
            }));
        };
        for drawable in &frame.drawables {
            control.checkpoint()?;
            let mut ancestor = drawable.id.as_str();
            while !ancestor.is_empty() && !roots.contains(ancestor) {
                ancestor = self.scene_deformer_parent(ancestor).unwrap_or("");
            }
            if !ancestor.is_empty() {
                for &point in &drawable.positions {
                    add(&mut bounds, point);
                }
            }
        }
        if bounds.is_none() {
            for deformer in &frame.deformers {
                let mut ancestor = deformer.id.as_str();
                while !ancestor.is_empty() && !roots.contains(ancestor) {
                    ancestor = self.scene_deformer_parent(ancestor).unwrap_or("");
                }
                if !ancestor.is_empty() {
                    for &point in &deformer.points {
                        add(&mut bounds, point);
                    }
                }
            }
        }
        if bounds.is_none() {
            for bone in &frame.bones {
                if roots.contains(bone.id.as_str()) {
                    add(
                        &mut bounds,
                        Vec2::new(bone.origin[0] as f32, bone.origin[1] as f32),
                    );
                }
            }
        }
        let Some([x0, y0, x1, y1]) = bounds else {
            return Ok(PreciseVec2::default());
        };
        let neutral = frame
            .bones
            .iter()
            .find(|d| d.id == id)
            .ok_or_else(|| Status::error("MISSING_BONE", id))?;
        let [a, b] = neutral.x_axis;
        let [c, d] = neutral.y_axis;
        let det = a * d - b * c;
        if !det.is_finite() || det == 0. {
            return Err(Status::error("SINGULAR_PARENT", id));
        }
        let dx = (x0 + x1) / 2. - neutral.origin[0];
        let dy = (y0 + y1) / 2. - neutral.origin[1];
        // A Warp maps the pivot but its lattice density is not inherited
        // by the axes. Convert the offset from the neutral basis to UV.
        Ok(PreciseVec2::new(
            (d * dx - c * dy) / det * coordinates.0[2],
            (a * dy - b * dx) / det * coordinates.0[3],
        ))
    }

    fn mirrored_for_group(&self, id: &str) -> bool {
        use crate::function::Column;
        let reflected = self.content.bones.get(id).is_some_and(|record| {
            let p = record.bone.setup;
            p.reflect_x || p.reflect_y
        });
        reflected || self.bindings_for_scene(id).any(|b| {
            b.track.properties().is_some_and(|samples| {
                ["reflect_x", "reflect_y"].iter().any(|field| {
                    matches!(samples.column(field), Some(Column::Reflection { values }) if values.iter().any(|v| *v))
                })
            })
        })
    }

    fn bone_group_coordinates(&self, parent: &str) -> Option<Coordinates> {
        let mut parent = parent;
        let (mut width, mut height) = (1f64, 1f64);
        while let Some(transform) = self.get_transform(parent) {
            if transform.warp_skinning.is_some()
                || self.warp_binding(parent).is_some()
                || !self.blend_bindings_for_target(parent).is_empty()
            {
                return None;
            }
            let warp = &transform.warp;
            if warp.bezier.is_some() {
                return None;
            }
            let origin = warp.points[0];
            let x = warp.points[warp.columns as usize].x - origin.x;
            let y = warp.points[(warp.rows * (warp.columns + 1)) as usize].y - origin.y;
            if x <= 0. || y <= 0. {
                return None;
            }
            let tolerance = x.max(y).max(1.) * 1e-5;
            for row in 0..=warp.rows {
                for column in 0..=warp.columns {
                    let p = warp.points[(row * (warp.columns + 1) + column) as usize];
                    if (p.x - origin.x - x * column as f32 / warp.columns as f32).abs() > tolerance
                        || (p.y - origin.y - y * row as f32 / warp.rows as f32).abs() > tolerance
                    {
                        return None;
                    }
                }
            }
            width *= f64::from(x);
            height *= f64::from(y);
            parent = transform.parent();
        }
        if !width.is_finite() || !height.is_finite() || width == 0. || height == 0. {
            return None;
        }
        let mut ancestor = parent;
        while !ancestor.is_empty() {
            let bone = &self.content.bones.get(ancestor)?.bone;
            if self.mirrored_for_group(ancestor) {
                return None;
            }
            ancestor = bone.parent();
        }
        // Keep the fixed lattice scale in the child inputs.
        Some(Coordinates([0., 0., 1. / width, 1. / height]))
    }
}
