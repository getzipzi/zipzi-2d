//! Explicit edit-state conversion through a nonlinear parent. Inverting a
//! destination lattice is confined to a proven pivot per moved bone. The
//! captured inputs define the scope of the geometry guarantee.
use super::*;
use crate::model_validation::original_authoring::OriginalParentSpace;

pub(super) struct BakedMesh {
    pub mesh: Mesh,
    pub binding: Option<MeshBinding>,
    pub blends: Vec<crate::BlendShapeBinding>,
}

impl Model<'_> {
    pub(super) fn can_bake_reparent_source(
        &self,
        edit: &ReparentEdit,
        id: &str,
        status: &Status,
    ) -> bool {
        edit.strategy == ReparentStrategy::PreserveEditState
            && (self.get_mesh(id).is_some()
                || self.get_transform(id).is_some()
                || self.content.bones.contains_key(id))
            && status.code == "NONLINEAR_PARENT_UNPROVEN"
    }

    /// At the captured pivot, linearize the source lattice using exactly
    /// the signed vertical probe used by direction inheritance. This keeps
    /// the setup, property samples and additive translations editable.
    /// The final candidate is checked by replaying the entire moved subtree.
    pub(super) fn bake_bone_source(
        &self,
        id: &str,
        context: &ReparentContext,
    ) -> Result<ParentMap, Status> {
        let values = &context.parameter_values;
        let mut pose = crate::evaluation::EvaluatedRigPose::default();
        crate::FrameEvaluator::default()
            .evaluate_rig_with_pose(
                self,
                values,
                Default::default(),
                &mut Default::default(),
                &mut pose,
            )
            .into_result()?;
        let index = self
            .content
            .rig
            .and_then(|r| r.bones.iter().position(|b| b.id == id))
            .ok_or_else(|| Status::error("MISSING_BONE", id))?;
        let local = pose.locals[index];
        let space = OriginalParentSpace::new(
            self,
            self.content.bones.get(id).unwrap().bone.parent(),
            values,
        )?;
        Self::pivot_map(&space, [local.x, local.y])
    }

    pub(super) fn can_invert_destination(
        &self,
        edit: &ReparentEdit,
        moving: &[String],
        error: &Status,
    ) -> bool {
        edit.strategy == ReparentStrategy::PreserveEditState
            && error.code == "NONLINEAR_PARENT_UNPROVEN"
            && self.get_transform(&edit.parent_id).is_some()
            && moving.iter().all(|id| self.content.bones.contains_key(id))
    }

    /// Evaluate the destination once, then recover each moved pivot separately.
    /// Two siblings in a curved lattice generally have different tangents.
    pub(super) fn bone_destination_maps(
        &self,
        parent: &str,
        moving: &[String],
        context: &ReparentContext,
        control: &ConversionControl,
    ) -> Result<std::collections::HashMap<String, ParentMap>, Status> {
        let mut frame = crate::DrawableFrame::default();
        crate::evaluation::evaluate_frame_including_hidden(
            self,
            &context.parameter_values,
            &mut frame,
        )
        .into_result()?;
        let deformer = frame
            .deformers
            .iter()
            .find(|d| d.id == parent)
            .ok_or_else(|| Status::error("MISSING_TRANSFORM", parent))?;
        let space =
            OriginalParentSpace::from_warp(&self.get_transform(parent).unwrap().warp, deformer)?;
        let origins: std::collections::HashMap<_, _> = frame
            .bones
            .iter()
            .map(|b| (b.id.as_str(), b.origin))
            .collect();
        moving
            .iter()
            .map(|id| {
                control.checkpoint()?;
                let origin = origins
                    .get(id.as_str())
                    .ok_or_else(|| Status::error("MISSING_BONE", id))?;
                let result = space
                    .local_pivot(*origin, [0.5; 2])
                    .and_then(|uv| Self::pivot_map(&space, uv));
                result.map(|map| (id.clone(), map)).map_err(|mut e| {
                    e.message = format!("{id} → {parent}: {}", e.message);
                    e
                })
            })
            .collect()
    }
    fn pivot_map(space: &OriginalParentSpace, [u, v]: [f64; 2]) -> Result<ParentMap, Status> {
        let uv = Vec2::new(u as f32, v as f32);
        let pivot = space.point(uv);
        let axis = |p| {
            let q = space.point(p);
            Vec2::new(10. * (pivot.x - q.x), 10. * (pivot.y - q.y))
        };
        let x = axis(Vec2::new(uv.x - 0.1, uv.y));
        let y = axis(Vec2::new(uv.x, uv.y - 0.1));
        let map = ParentMap {
            origin: PreciseVec2::new(
                f64::from(pivot.x) - f64::from(x.x) * u - f64::from(y.x) * v,
                f64::from(pivot.y) - f64::from(x.y) * u - f64::from(y.y) * v,
            ),
            basis: [x, y],
            scale: space.inherited_scale(),
            warp: true,
            residual: ParentResidual::pivot(!space.affine()),
        };
        map.inverse(pivot)?;
        Ok(map)
    }

    pub(super) fn bake_transform_parent(
        &self,
        id: &str,
        parent: &str,
        new: ParentMap,
        context: &ReparentContext,
        control: &ConversionControl,
    ) -> Result<warp::WarpChange, Status> {
        let transform = self.get_transform(id).unwrap();
        let old = OriginalParentSpace::new(self, transform.parent(), &context.parameter_values)?;
        let reference =
            crate::evaluation::authoring_warp_positions(self, id, &context.parameter_values)?;
        let point = |p| new.inverse(old.point(p));
        let mut desired = reference.clone();
        for chunk in desired.chunks_mut(256) {
            control.checkpoint()?;
            for p in chunk {
                *p = point(*p)?;
            }
        }
        let mut convert = |points: &mut [Vec2], delta: bool| -> Result<(), Status> {
            for (i, p) in points.iter_mut().enumerate() {
                if i % 256 == 0 {
                    control.checkpoint()?;
                }
                *p = if delta {
                    let q = point(Vec2::new(reference[i].x + p.x, reference[i].y + p.y))?;
                    Vec2::new(q.x - desired[i].x, q.y - desired[i].y)
                } else {
                    point(*p)?
                };
            }
            Ok(())
        };
        let mut change = self.convert_warp_channels(id, parent, false, control, &mut convert)?;
        let mut candidate = SceneWorkspace::new(self);
        for t in &change.transforms {
            candidate
                .transforms
                .insert(t.id.clone(), Arc::new(t.clone()));
        }
        for b in &change.bindings {
            candidate
                .scene_bindings
                .insert(b.id.clone(), Arc::new(b.clone()));
        }
        for b in &change.blends {
            candidate
                .blend_bindings
                .insert(b.id.clone(), Arc::new(b.clone()));
        }
        let actual = crate::evaluation::authoring_warp_positions(
            &candidate.model(),
            id,
            &context.parameter_values,
        )?;
        let correction: Vec<_> = desired
            .iter()
            .zip(actual)
            .map(|(a, b)| Vec2::new(a.x - b.x, a.y - b.y))
            .collect();
        let shift = |points: &mut [Vec2]| -> Result<(), Status> {
            for (i, (p, d)) in points.iter_mut().zip(&correction).enumerate() {
                if i % 256 == 0 {
                    control.checkpoint()?;
                }
                p.x += d.x;
                p.y += d.y;
            }
            crate::geometry::validate_positions(points).into_result()
        };
        shift(&mut change.transforms[0].warp.points)?;
        for binding in &mut change.bindings {
            if let Some(rows) = binding
                .track
                .properties_mut()
                .and_then(|s| s.lattices_mut())
            {
                for row in rows {
                    shift(&mut Arc::make_mut(row).positions)?;
                }
            }
            self.canonicalize_scene_binding(binding).into_result()?;
        }
        self.compensate_warp_bone_scale(
            id,
            old.inherited_scale(),
            new.scale,
            &mut change,
            control,
        )?;
        Ok(change)
    }

    pub(super) fn bake_mesh_parent(
        &self,
        id: &str,
        parent: &str,
        new: ParentMap,
        context: &ReparentContext,
        control: &ConversionControl,
    ) -> Result<BakedMesh, Status> {
        let mesh = self.get_mesh(id).unwrap();
        let old = OriginalParentSpace::new(self, mesh.parent(), &context.parameter_values)?;
        let reference =
            crate::evaluation::authoring_mesh_positions(self, id, &context.parameter_values)?;
        let point = |p| new.inverse(old.point(p));
        let mut desired = reference.clone();
        for chunk in desired.chunks_mut(256) {
            control.checkpoint()?;
            for p in chunk {
                *p = point(*p)?;
            }
        }
        let convert = |points: &mut [Vec2]| -> Result<(), Status> {
            for chunk in points.chunks_mut(256) {
                control.checkpoint()?;
                for p in chunk {
                    *p = point(*p)?;
                }
            }
            Ok(())
        };
        let mut mesh = mesh.clone();
        convert(&mut mesh.base_positions)?;
        mesh.parent_id = self.resolve_space_parent(parent);
        let mut binding = self.binding_for_mesh(id).cloned();
        if let Some(b) = &mut binding {
            for points in b.columns.position_rows_mut() {
                convert(points)?;
            }
            self.canonicalize_binding(b).into_result()?;
        }
        let mut blends = Vec::new();
        for blend in self.blend_bindings_for_target(id) {
            control.checkpoint()?;
            let mut blend = blend.clone();
            if let crate::DeltaKeyforms::Mesh(forms) = &mut blend.keyforms {
                for form in forms {
                    for (i, p) in form.positions.iter_mut().enumerate() {
                        if i % 256 == 0 {
                            control.checkpoint()?;
                        }
                        let q = point(Vec2::new(reference[i].x + p.x, reference[i].y + p.y))?;
                        *p = Vec2::new(q.x - desired[i].x, q.y - desired[i].y);
                    }
                }
            }
            self.validate_blend_binding(&blend).into_result()?;
            blends.push(blend);
        }
        // Nonlinear maps do not commute with interpolation. Recenter all
        // ordinary samples by one displacement field so the frozen interpolated
        // pose (including active BlendShapes) matches native forward evaluation.
        let mut candidate = SceneWorkspace::new(self);
        candidate
            .meshes
            .insert(id.to_owned(), Arc::new(mesh.clone()));
        if let Some(binding) = &binding {
            candidate
                .bindings
                .insert(binding.id.clone(), Arc::new(binding.clone()));
        }
        for blend in &blends {
            candidate
                .blend_bindings
                .insert(blend.id.clone(), Arc::new(blend.clone()));
        }
        let actual = crate::evaluation::authoring_mesh_positions(
            &candidate.model(),
            id,
            &context.parameter_values,
        )?;
        let correction: Vec<_> = desired
            .iter()
            .zip(actual)
            .map(|(a, b)| Vec2::new(a.x - b.x, a.y - b.y))
            .collect();
        let shift = |points: &mut [Vec2]| -> Result<(), Status> {
            for (i, (p, d)) in points.iter_mut().zip(&correction).enumerate() {
                if i % 256 == 0 {
                    control.checkpoint()?;
                }
                p.x += d.x;
                p.y += d.y;
            }
            crate::geometry::validate_positions(points).into_result()
        };
        shift(&mut mesh.base_positions)?;
        if let Some(b) = &mut binding {
            for points in b.columns.position_rows_mut() {
                shift(points)?;
            }
            self.canonicalize_binding(b).into_result()?;
        }
        self.validate_mesh_properties(&mesh).into_result()?;
        Ok(BakedMesh {
            mesh,
            binding,
            blends,
        })
    }
}
