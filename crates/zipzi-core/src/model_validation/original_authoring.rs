//! Independent canvas baselines. Native Warp evaluation first maps its stored
//! lattice through its parent, so a captured canvas lattice retains that Warp's
//! complete runtime interpolation, including below nonlinear parents.
use super::*;
use crate::deformers::{rotation_parent_angle, warp_points, PsmVec2};
use crate::evaluation::EvaluationModel;
use crate::evaluation::PreviewValues;
use crate::{
    skeleton::{Bone, BoneLocal, BoneWorld, Inherit},
    DeformerOriginal, DeformerOriginalShape, DeformerOriginalSnapshot, DeformerOriginalSource,
    PreciseVec2, Vec2, WarpTransform,
};

#[derive(Debug)]
pub struct OriginalParentSpace {
    origin: Vec2,
    basis: [Vec2; 2],
    warp: Option<WarpTransform>,
    bone: Option<BoneWorld>,
    scale: f32,
    identity: bool,
    flat: Vec<f32>,
    affine: bool,
}
impl OriginalParentSpace {
    pub fn new(
        doc: &impl EvaluationModel,
        parent: &str,
        context: &PreviewValues,
    ) -> Result<Self, Status> {
        if parent.is_empty() {
            return Ok(Self {
                origin: Vec2::default(),
                basis: [Vec2::new(1., 0.), Vec2::new(0., 1.)],
                warp: None,
                scale: 1.,
                bone: None,
                identity: true,
                flat: Vec::new(),
                affine: true,
            });
        }
        if let Some(world) = crate::evaluation::bones::bone_world_at(doc, parent, context)? {
            let point = |[x, y]: [f64; 2]| Vec2::new(x as f32, y as f32);
            return Ok(Self {
                origin: point(world.origin),
                basis: [point(world.x_axis), point(world.y_axis)],
                warp: None,
                scale: world.uniform_scale(),
                bone: Some(world),
                identity: false,
                flat: Vec::new(),
                affine: true,
            });
        }
        let mut frame = crate::DrawableFrame::default();
        crate::evaluation::evaluate_frame_including_hidden(doc, context, &mut frame)
            .into_result()?;
        let control = frame
            .deformers
            .iter()
            .find(|d| d.id == parent)
            .ok_or_else(|| Status::error("MISSING_TRANSFORM", parent))?;
        let transform = doc.get_transform(parent).unwrap();
        Self::from_warp(&transform.warp, control)
    }
    /// Freeze the presented lattice, including skinning and all upstream deformation.
    pub fn from_warp(
        definition: &WarpTransform,
        control: &zipzi_contract::evaluation::EvaluatedDeformer,
    ) -> Result<Self, Status> {
        if definition.rows == 0
            || definition.columns == 0
            || (definition.rows as usize + 1).checked_mul(definition.columns as usize + 1)
                != Some(control.points.len())
        {
            return Err(Status::error("INVALID_WARP", &control.id));
        }
        let origin = control.points[0];
        let warp = WarpTransform {
            rows: definition.rows,
            columns: definition.columns,
            quad: definition.quad,
            points: control.points.clone(),
            bezier: None,
        };
        let x = warp.points[warp.columns as usize];
        let y = warp.points[(warp.rows * (warp.columns + 1)) as usize];
        let basis = [
            Vec2::new(x.x - origin.x, x.y - origin.y),
            Vec2::new(y.x - origin.x, y.y - origin.y),
        ];
        let warp = Some(warp);
        let scale = control.inherited_scale;
        let flat = warp.as_ref().map_or_else(Vec::new, |w| {
            w.points.iter().flat_map(|p| [p.x, p.y]).collect()
        });
        let mut space = Self {
            origin,
            basis,
            warp,
            bone: None,
            scale,
            identity: false,
            flat,
            affine: true,
        };
        space.affine = space.test_affine();
        Ok(space)
    }
    pub fn point(&self, p: Vec2) -> Vec2 {
        if let Some(b) = self.bone {
            return b.geometry_point(p);
        }
        if let Some(w) = &self.warp {
            let mut output = [0.; 2];
            warp_points(
                w.rows as i32,
                w.columns as i32,
                w.quad,
                &self.flat,
                &[p.x, p.y],
                &mut output,
                1,
            );
            Vec2::new(output[0], output[1])
        } else {
            Vec2::new(
                self.basis[0].x * p.x + self.basis[1].x * p.y + self.origin.x,
                self.basis[0].y * p.x + self.basis[1].y * p.y + self.origin.y,
            )
        }
    }
    pub fn displaced_point(&self, initial: Vec2, delta: Vec2) -> Result<Vec2, Status> {
        if self.identity {
            return Ok(Vec2::new(initial.x + delta.x, initial.y + delta.y));
        }
        let start = self.point(initial);
        let goal = Vec2::new(start.x + delta.x, start.y + delta.y);
        if self.affine() {
            let p = self.inverse(PreciseVec2::new(goal.x.into(), goal.y.into()))?;
            Ok(Vec2::new(p.x as f32, p.y as f32))
        } else {
            crate::evaluation::pose_edit::invert_warp_point(goal, initial, 0.001, |p| self.point(p))
        }
    }
    /// Invert a canvas translation from the authored pivot. Start on the same
    /// branch on every move, including when the press was off the joint centre.
    pub fn displaced_pivot(&self, initial: [f64; 2], delta: [f64; 2]) -> Result<[f64; 2], Status> {
        let singular = || {
            Status::error("SINGULAR_PARENT","The joint cannot be mapped uniquely through the parent. Edit the local coordinates instead.")
        };
        let [u, v] = initial;
        if self.affine() {
            let [a, b] = self.basis;
            let basis = BoneWorld {
                origin: [0.; 2],
                x_axis: [a.x.into(), a.y.into()],
                y_axis: [b.x.into(), b.y.into()],
                direction_scale: None,
            };
            let [x, y] = basis.authoring_point(delta).ok_or_else(singular)?;
            return Ok([u + x, v + y]);
        }
        let p = Vec2::new(u as f32, v as f32);
        let start = self.point(p);
        let goal = Vec2::new(start.x + delta[0] as f32, start.y + delta[1] as f32);
        let w = self.warp.as_ref().ok_or_else(singular)?;
        let stride = w.columns as usize + 1;
        // Each corner Jacobian must have the same non-zero orientation, including
        // for a reflected lattice. A folded cell cannot define a unique pivot.
        let mut sign = 0.;
        for row in 0..w.rows as usize {
            for column in 0..w.columns as usize {
                let i = row * stride + column;
                let corners = [i, i + 1, i + stride + 1, i + stride].map(|i| w.points[i]);
                for j in 0..4 {
                    let a = corners[j];
                    let b = corners[(j + 1) % 4];
                    let c = corners[(j + 3) % 4];
                    let det = (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
                    if !det.is_finite() || det == 0. || sign * det < 0. {
                        return Err(singular());
                    }
                    sign = det.signum();
                }
            }
        }
        if delta == [0.; 2] {
            return Ok(initial);
        }
        let q = crate::evaluation::pose_edit::invert_warp_point(goal, p, 0.001, |point| {
            self.point(point)
        })?;
        let check = self.point(q);
        if !(check.x - goal.x).hypot(check.y - goal.y).is_finite()
            || (check.x - goal.x).hypot(check.y - goal.y) > 0.001
        {
            return Err(singular());
        }
        Ok([u + f64::from(q.x - p.x), v + f64::from(q.y - p.y)])
    }
    /// Convert an absolute canvas pivot into the parent's typed coordinates.
    /// On a lattice, use the prior UV as the inverse seed. The centre is the
    /// seed only when a new edge has no authored UV yet.
    pub fn local_pivot(&self, canvas: [f64; 2], initial: [f64; 2]) -> Result<[f64; 2], Status> {
        if self.affine() {
            let result = self.inverse(PreciseVec2::new(canvas[0], canvas[1]))?;
            return Ok([result.x, result.y]);
        }
        let old = self.point(Vec2::new(initial[0] as f32, initial[1] as f32));
        let uv = self.displaced_pivot(
            initial,
            [canvas[0] - f64::from(old.x), canvas[1] - f64::from(old.y)],
        )?;
        let point = self.point(Vec2::new(uv[0] as f32, uv[1] as f32));
        let error = (f64::from(point.x) - canvas[0]).hypot(f64::from(point.y) - canvas[1]);
        if !error.is_finite() || error > 0.001 {
            return Err(Status::error("PARENT_INVERSE_FAILED","The recovered pivot does not reproduce the canvas point. Edit the local coordinates instead."));
        }
        Ok(uv)
    }
    pub fn skin_reference(&self, id: &str) -> Result<[f64; 6], Status> {
        if let Some(b) = self.bone {
            let [x, y] = b.origin;
            let [a, bx] = b.x_axis;
            let [c, d] = b.y_axis;
            let frame = [x, y, a, bx, c, d];
            BoneWorld::validate_skin_reference(frame, id)?;
            return Ok(frame);
        }
        let [x, y] = self.basis;
        let frame = [self.origin.x, self.origin.y, x.x, x.y, y.x, y.y].map(f64::from);
        crate::skeleton::BoneWorld::validate_skin_reference(frame, id)?;
        Ok(frame)
    }
    pub(crate) fn affine(&self) -> bool {
        self.affine
    }
    fn test_affine(&self) -> bool {
        self.warp.as_ref().is_none_or(|w| {
            let magnitude = w
                .points
                .iter()
                .fold(1f32, |v, p| v.max(p.x.abs()).max(p.y.abs()));
            w.points.iter().enumerate().all(|(i, p)| {
                let u = (i % (w.columns as usize + 1)) as f32 / w.columns as f32;
                let v = (i / (w.columns as usize + 1)) as f32 / w.rows as f32;
                let x = self.origin.x + self.basis[0].x * u + self.basis[1].x * v;
                let y = self.origin.y + self.basis[0].y * u + self.basis[1].y * v;
                (p.x - x).abs().max((p.y - y).abs()) <= (8. * f32::EPSILON * magnitude).min(0.0001)
            })
        })
    }
    fn inverse(&self, p: PreciseVec2) -> Result<PreciseVec2, Status> {
        if self.identity {
            return Ok(p);
        }
        if let Some(b) = self.bone {
            let [x, y] = b.authoring_point([p.x, p.y]).ok_or_else(|| {
                Status::error("SINGULAR_PARENT", "The parent bone has no unique inverse")
            })?;
            return Ok(PreciseVec2::new(x, y));
        }
        if !self.affine() {
            return Err(Status::error(
                "ORIGINAL_PARENT_NONLINEAR",
                "Restoring through a nonlinear parent requires a proven unique inverse",
            ));
        }
        let [x, y] = self.basis;
        let (a, b, c, d) = (
            f64::from(x.x),
            f64::from(y.x),
            f64::from(x.y),
            f64::from(y.y),
        );
        let det = a * d - b * c;
        if !det.is_finite() || det == 0. {
            return Err(Status::error(
                "SINGULAR_PARENT",
                "The current parent has no unique inverse",
            ));
        }
        let (x, y) = (
            p.x - f64::from(self.origin.x),
            p.y - f64::from(self.origin.y),
        );
        let result = PreciseVec2::new((d * x - b * y) / det, (a * y - c * x) / det);
        let check = self.point(Vec2::new(result.x as f32, result.y as f32));
        let error = (f64::from(check.x) - p.x).hypot(f64::from(check.y) - p.y);
        if !error.is_finite() || error > 0.01 {
            return Err(Status::error(
                "ORIGINAL_RESTORE_TOLERANCE",
                format!("Inverse error {error} exceeds 0.01 canvas units"),
            ));
        }
        Ok(result)
    }
    pub(crate) fn inherited_scale(&self) -> f32 {
        self.scale
    }
    pub(crate) fn direction(&self, origin: Vec2) -> f32 {
        if self.identity {
            return 0.;
        }
        if let Some(b) = self.bone {
            return b.direction_angle();
        }
        let mut point = if self.warp.is_none() {
            PsmVec2::default()
        } else {
            PsmVec2::new(origin.x, origin.y)
        };
        rotation_parent_angle(
            self.warp.is_none(),
            |p| {
                let p = if self.warp.is_some() {
                    self.point(Vec2::new(p.x, p.y))
                } else {
                    Vec2::new(
                        self.basis[0].x * p.x + self.basis[1].x * p.y,
                        self.basis[0].y * p.x + self.basis[1].y * p.y,
                    )
                };
                PsmVec2::new(p.x, p.y)
            },
            &mut point,
        )
    }
}

impl Model<'_> {
    pub(crate) fn capture_deformer_original(
        &self,
        id: &str,
        data: &DeformerOriginalShape,
        source: DeformerOriginalSource,
        context: &PreviewValues,
    ) -> Result<DeformerOriginalSnapshot, Status> {
        if source == DeformerOriginalSource::FirstKey
            && self.iter_blend_bindings_for_target(id).next().is_some()
        {
            let mut frame = crate::DrawableFrame::default();
            crate::evaluation::evaluate_frame_including_hidden(self, context, &mut frame)
                .into_result()?;
            let values = frame
                .parameters
                .iter()
                .map(|p| (p.id.clone(), p.value))
                .collect();
            if self
                .iter_blend_bindings_for_target(id)
                .any(|b| !crate::evaluation::evaluate_blend_binding(self, &values, b).is_empty())
            {
                return Err(Status::error(
                    "ORIGINAL_BLEND_UNSUPPORTED",
                    "Automatic original capture is unavailable while deformer BlendShapes contribute",
                ));
            }
        }
        let parent = OriginalParentSpace::new(self, self.spatial_parent(id)?, context)?;
        let shape = match data {
            DeformerOriginalShape::Warp { warp, .. } => {
                let mut warp = warp.clone();
                for p in &mut warp.points {
                    *p = parent.point(*p);
                }
                if let Some(controller) = &mut warp.bezier {
                    for n in &mut controller.nodes {
                        n.position = parent.point(n.position);
                        for h in &mut n.handles {
                            *h = parent.point(*h);
                        }
                    }
                }
                DeformerOriginalShape::Warp {
                    warp,
                    controller_canvas_exact: parent.affine(),
                }
            }
            DeformerOriginalShape::Bone { pose } => {
                let b = &self
                    .content
                    .bones
                    .get(id)
                    .ok_or_else(|| Status::error("MISSING_BONE", id))?
                    .bone;
                DeformerOriginalShape::Bone {
                    pose: parent.bone_to_canvas(b, *pose)?,
                }
            }
        };
        let snapshot = DeformerOriginalSnapshot { source, shape };
        self.validate_deformer_original(&DeformerOriginal {
            snapshot: Some(snapshot.clone()),
            ..Default::default()
        })?;
        Ok(snapshot)
    }
    pub(crate) fn spatial_parent(&self, id: &str) -> Result<&str, Status> {
        self.get_transform(id)
            .map(|t| t.parent())
            .or_else(|| self.content.bones.get(id).map(|r| r.bone.parent()))
            .ok_or_else(|| Status::error("MISSING_OBJECT", id))
    }
    pub(crate) fn original_shape_data(
        &self,
        id: &str,
        target: &ShapeTarget,
    ) -> Result<DeformerOriginalShape, Status> {
        let group = match target {
            ShapeTarget::Base => None,
            ShapeTarget::Ordinary {
                binding_id,
                samples,
            } => {
                let b = self
                    .get_scene_binding(binding_id)
                    .filter(|b| b.target_id() == id)
                    .ok_or_else(|| Status::error("WRONG_SHAPE_TARGET", binding_id))?;
                self.authoring_unlocked(binding_id)?;
                let group = b
                    .track
                    .properties()
                    .ok_or_else(|| Status::error("WRONG_SHAPE_TARGET", binding_id))?;
                let slot = crate::function::GridLayout::new(&b.axes)
                    .column_slot(samples)
                    .filter(|&i| i < group.len())
                    .ok_or_else(|| Status::error("MISSING_KEYFORM", binding_id))?;
                Some((group, slot))
            }
            ShapeTarget::Blend { .. } => {
                return Err(Status::error(
                    "ORIGINAL_BLEND_UNSUPPORTED",
                    "Original updates and restoration require Base or an ordinary stored shape",
                ))
            }
        };
        if let Some(t) = self.get_transform(id) {
            let mut warp = t.warp.clone();
            if let Some((group, i)) = group {
                let row = &group
                    .lattices()
                    .ok_or_else(|| Status::error("WRONG_SHAPE_TARGET", id))?[i];
                warp.points.clone_from(&row.positions);
                warp.bezier.clone_from(&row.bezier);
            }
            Ok(DeformerOriginalShape::Warp {
                warp,
                controller_canvas_exact: true,
            })
        } else {
            let mut pose = self
                .content
                .bones
                .get(id)
                .ok_or_else(|| Status::error("MISSING_BONE", id))?
                .bone
                .setup;
            if let Some((group, i)) = group {
                pose = group.bone_local(i, pose)?;
            }
            Ok(DeformerOriginalShape::Bone { pose })
        }
    }
    pub(crate) fn restored_original_data(
        &self,
        id: &str,
        record: &DeformerOriginal,
        current: &DeformerOriginalShape,
        context: &PreviewValues,
    ) -> Result<DeformerOriginalShape, Status> {
        let snapshot = record.snapshot.as_ref().ok_or_else(|| {
            Status::error(
                "MISSING_DEFORMER_ORIGINAL",
                "Record an original shape first",
            )
        })?;
        let parent = OriginalParentSpace::new(self, self.spatial_parent(id)?, context)?;
        match (&snapshot.shape, current) {
            (
                DeformerOriginalShape::Warp {
                    warp: saved,
                    controller_canvas_exact,
                },
                DeformerOriginalShape::Warp { .. },
            ) => {
                if saved.bezier.is_some() && !controller_canvas_exact {
                    return Err(Status::error(
                        "ORIGINAL_CONTROLLER_NONLINEAR",
                        "The recorded controller passed through a nonlinear parent and cannot be restored as equivalent cubics",
                    ));
                }
                let mut warp = saved.clone();
                let convert = |p: &mut Vec2| -> Result<(), Status> {
                    let local = parent.inverse(PreciseVec2::new(f64::from(p.x), f64::from(p.y)))?;
                    *p = Vec2::new(local.x as f32, local.y as f32);
                    Ok(())
                };
                for p in &mut warp.points {
                    convert(p)?;
                }
                if let Some(controller) = &mut warp.bezier {
                    for n in &mut controller.nodes {
                        convert(&mut n.position)?;
                        for h in &mut n.handles {
                            convert(h)?;
                        }
                    }
                }
                if let (Some(local), Some(canvas)) = (&warp.bezier, &saved.bezier) {
                    use crate::WarpBezierEvaluation;
                    for y in 0..17 {
                        for x in 0..17 {
                            let (u, v) = ((x as f32 + 0.5) / 17., (y as f32 + 0.5) / 17.);
                            let a = parent.point(local.sample(u, v));
                            let b = canvas.sample(u, v);
                            let error = (f64::from(a.x) - f64::from(b.x))
                                .hypot(f64::from(a.y) - f64::from(b.y));
                            if !error.is_finite() || error > 0.01 {
                                return Err(Status::error(
                                    "ORIGINAL_CONTROLLER_TOLERANCE",
                                    "The restored controller exceeds 0.01 canvas units at independent curve samples",
                                ));
                            }
                        }
                    }
                }
                Ok(DeformerOriginalShape::Warp {
                    warp,
                    controller_canvas_exact: true,
                })
            }
            (
                DeformerOriginalShape::Bone { pose },
                DeformerOriginalShape::Bone { pose: current },
            ) => {
                let b = &self.content.bones.get(id).unwrap().bone;
                Ok(DeformerOriginalShape::Bone {
                    pose: parent.bone_from_canvas(b, *pose, *current)?,
                })
            }
            _ => Err(Status::error(
                "ORIGINAL_DEFORMER_TYPE_CHANGED",
                "The saved original has a different deformer type",
            )),
        }
    }
}

impl OriginalParentSpace {
    /// Under a lattice the sampled tangent frame is already based at the pivot.
    fn matrix_parent(&self, local: &mut BoneLocal) -> Option<BoneWorld> {
        if self.warp.is_none() {
            return self.bone;
        }
        let frame = BoneWorld::under_warp(
            BoneLocal {
                x: local.x,
                y: local.y,
                ..Default::default()
            },
            0.,
            self.scale,
            |p| {
                let q = self.point(Vec2::new(p.x, p.y));
                PsmVec2::new(q.x, q.y)
            },
        );
        local.x = 0.;
        local.y = 0.;
        Some(frame)
    }
    /// The final world pose and the affine frame at its pivot. A Warp's
    /// tangent supplies the rotation basis, never the UV translation inverse.
    pub fn bone_frame(
        &self,
        b: &Bone,
        mut local: BoneLocal,
    ) -> Result<(BoneWorld, Option<BoneWorld>), Status> {
        use zipzi_eval::transform::Space;
        let pose = local;
        let parent = self.matrix_parent(&mut local);
        let world = if self.warp.is_some() && b.inherit == Inherit::Direction {
            BoneWorld::under_warp(pose, b.base_angle, self.scale, |p| {
                let q = self.point(Vec2::new(p.x, p.y));
                PsmVec2::new(q.x, q.y)
            })
        } else {
            parent
                .map_or(Space::Model, |p| Space::Bone(p, Default::default()))
                .child(b, local)?
        };
        Ok((world, parent))
    }
    pub fn bone_to_canvas(&self, b: &Bone, mut pose: BoneLocal) -> Result<BoneLocal, Status> {
        if self.identity {
            pose.rotation += b.base_angle;
            return Ok(pose);
        }
        if b.inherit == Inherit::Direction {
            let local = Vec2::new(pose.x as f32, pose.y as f32);
            if !self.identity {
                let p = self.point(local);
                pose.x = p.x.into();
                pose.y = p.y.into();
            }
            pose.rotation = b.base_angle + (pose.rotation + self.direction(local));
            pose.scale_x *= self.scale;
            pose.scale_y *= self.scale;
            return Ok(pose);
        }
        let (world, _) = self.bone_frame(b, pose)?;
        pose.rotation += b.base_angle;
        world
            .setup_under(None, Inherit::Normal, pose)
            .ok_or_else(|| Status::error("BONE_SETUP_NOT_PRESERVED", &b.id))
    }
    pub fn bone_from_canvas(
        &self,
        b: &Bone,
        mut pose: BoneLocal,
        old: BoneLocal,
    ) -> Result<BoneLocal, Status> {
        use zipzi_eval::transform::Space;
        let error = || Status::error("BONE_SETUP_NOT_PRESERVED", &b.id);
        if self.identity {
            pose.rotation -= b.base_angle;
            return Ok(pose);
        }
        let [x, y] = self.local_pivot([pose.x, pose.y], [old.x, old.y])?;
        let xy = PreciseVec2::new(x, y);
        let desired = pose;
        if b.inherit == Inherit::Direction {
            if self.scale == 0. {
                return Err(Status::error("SINGULAR_PARENT", &b.id));
            }
            pose.x = xy.x;
            pose.y = xy.y;
            pose.rotation = (pose.rotation - b.base_angle)
                - self.direction(Vec2::new(pose.x as f32, pose.y as f32));
            pose.scale_x /= self.scale;
            pose.scale_y /= self.scale;
        } else {
            let canvas = Space::Model.child(&Bone::default(), pose)?;
            let mut local = BoneLocal {
                x: xy.x,
                y: xy.y,
                // Keep the stored rotation, reflection and scale branches. Using the
                // edited pose here would fold an angle change into both shears.
                ..pose
            };
            let parent = self.matrix_parent(&mut local);
            pose = canvas
                .setup_under(parent, b.inherit, local)
                .ok_or_else(error)?;
            pose.x = xy.x;
            pose.y = xy.y;
            pose.rotation -= b.base_angle;
        }
        let check = self.bone_to_canvas(b, pose)?;
        let canvas = |mut p: BoneLocal| {
            p.x = 0.;
            p.y = 0.;
            Space::Model.child(&Bone::default(), p)
        };
        if !pose.is_finite()
            || (check.x - desired.x).hypot(check.y - desired.y) > 0.01
            || !canvas(check)?.matches_authoring_pose(canvas(desired)?)
        {
            return Err(error());
        }
        Ok(pose)
    }
}
