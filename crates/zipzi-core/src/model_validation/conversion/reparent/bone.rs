//! Apply a change of coordinates once to every affected column and delta.
use super::*;
use crate::{
    skeleton::{Bone, BoneChannel as C, BoneLocal, BoneWorld, Inherit},
    DeltaKeyforms, SceneBinding,
};

pub(super) struct BoneChange {
    pub bone: Bone,
    pub bindings: Vec<SceneBinding>,
    pub blends: Vec<crate::BlendShapeBinding>,
    pub error: f64,
    pub magnitude: f64,
    pub axes: usize,
}

impl ParentMap {
    fn position(self, [x, y]: [f64; 2], delta: bool) -> [f64; 2] {
        let [a, b] = self.basis;
        let (u, v) = if delta {
            (0., 0.)
        } else {
            (self.origin.x, self.origin.y)
        };
        [
            u + f64::from(a.x) * x + f64::from(b.x) * y,
            v + f64::from(a.y) * x + f64::from(b.y) * y,
        ]
    }

    fn world(self) -> BoneWorld {
        let [x, y] = self.basis;
        let vec = |p: Vec2| [f64::from(p.x), f64::from(p.y)];
        BoneWorld {
            origin: self.position([0.; 2], false),
            x_axis: vec(x),
            y_axis: vec(y),
            direction_scale: None,
        }
    }

    /// A lattice changes the pivot in UV space but its tangent supplies
    /// orientation and inherited scalar scale, independent of UV density.
    fn axes(self) -> BoneWorld {
        if !self.warp {
            return self.world();
        }
        let (s, c) = self.direction().to_radians().sin_cos();
        BoneWorld {
            origin: [0.; 2],
            x_axis: [(c * self.scale).into(), (s * self.scale).into()],
            y_axis: [(-s * self.scale).into(), (c * self.scale).into()],
            direction_scale: Some(self.scale),
        }
    }
}

impl Model<'_> {
    /// A static bone chain below the destination and its new parent can
    /// share a parameter-driven world translation. Both origins gain the
    /// same displacement, so the relative affine map remains constant.
    /// A Warp, solved pose, separate driver or changing basis needs the
    /// general domain proof instead.
    pub(super) fn shares_parent_translation(&self, old: &str, new: &str) -> bool {
        if new.is_empty()
            || self
                .content
                .rig
                .is_none_or(|rig| !rig.constraints.is_empty())
        {
            return false;
        }
        let mut at = old;
        let mut common = false;
        while !at.is_empty() {
            let Some(record) = self.content.bones.get(at) else {
                return false;
            };
            let bone = &record.bone;
            common |= at == new;
            if bone.surface_anchor.is_some()
                || bone.motion_space.is_some()
                || self
                    .iter_active_blend_bindings_for_target(at)
                    .next()
                    .is_some()
                || self.bindings_for_scene(at).any(|binding| {
                    !common
                        || binding.track.properties().is_none_or(|s| {
                            s.ports
                                .keys()
                                .any(|port| port != C::X.port() && port != C::Y.port())
                        })
                })
            {
                return false;
            }
            at = bone.parent();
        }
        common
    }

    pub(super) fn convert_bone_parent(
        &self,
        id: &str,
        parent: &str,
        old: ParentMap,
        new: ParentMap,
        control: &ConversionControl,
    ) -> Result<BoneChange, Status> {
        let mut bone = self
            .content
            .bones
            .get(id)
            .ok_or_else(|| Status::error("MISSING_BONE", id))?
            .bone
            .clone();
        let initial = bone.setup;
        let ratio = f64::from(old.scale) / f64::from(new.scale);
        let invalid = || Status::error("BONE_SETUP_NOT_PRESERVED", id);
        if !ratio.is_finite() || bone.surface_anchor.is_some() || bone.motion_space.is_some() {
            return Err(invalid());
        }
        let mut error = 0f64;
        let mut magnitude = 1f64;
        let point = |p, delta| {
            let w = old.position(p, delta);
            let basis = new.world();
            if delta {
                basis.inverse_vector(w)
            } else {
                basis.authoring_point(w)
            }
            .ok_or_else(invalid)
        };
        let matrix = [point([1., 0.], true)?, point([0., 1.], true)?];
        let owner = |field: &str| {
            self.bindings_for_scene(id)
                .find(|b| {
                    b.track
                        .properties()
                        .is_some_and(|s| s.ports.contains_key(field))
                })
                .map(|b| b.id.as_str())
        };
        let (x, y) = (owner("x"), owner("y"));
        if x != y
            && ((x.is_some() && matrix[0][1].abs() > 1e-10)
                || (y.is_some() && matrix[1][0].abs() > 1e-10))
        {
            return Err(Status::error(
                "BONE_AXES_NOT_SHARED",
                format!("{id}: group X and Y before converting a coupled change of coordinates"),
            ));
        }
        let direction = bone.inherit == Inherit::Direction;
        let mut convert = |mut pose: BoneLocal| -> Result<BoneLocal, Status> {
            let p = [pose.x, pose.y];
            let world = old.position(p, false);
            let xy = point(p, false)?;
            let after = new.position(xy, false);
            error = error.max((after[0] - world[0]).hypot(after[1] - world[1]));
            magnitude = magnitude.max(world[0].abs() + world[1].abs());
            if direction {
                pose.scale_x = (f64::from(pose.scale_x) * ratio) as f32;
                pose.scale_y = (f64::from(pose.scale_y) * ratio) as f32;
            } else {
                use zipzi_eval::transform::Space;
                let mut local = pose;
                local.x = 0.;
                local.y = 0.;
                let world = Space::Bone(old.axes(), Default::default()).child(&bone, local)?;
                local.rotation += bone.base_angle;
                pose = world
                    .setup_under(Some(new.axes()), bone.inherit, local)
                    .ok_or_else(invalid)?;
                pose.rotation -= bone.base_angle;
            }
            [pose.x, pose.y] = xy;
            Ok(pose)
        };
        let setup = convert(initial)?;
        self.check_bone_tracks(&bone, old, new, control)?;
        let mut axes = 0;
        let mut bindings = Vec::new();
        for original in self.bindings_for_scene(id) {
            let source = original.track.properties().unwrap();
            if !C::ALL
                .into_iter()
                .any(|c| c.appearance().is_none() && source.ports.contains_key(c.port()))
            {
                continue;
            }
            let mut binding = original.clone();
            axes = axes.max(
                binding
                    .axes
                    .iter()
                    .filter(|a| !a.parameter_id.is_empty() && a.samples.len() > 1)
                    .count(),
            );
            let dest = binding.track.properties_mut().unwrap();
            for i in 0..source.len() {
                control.checkpoint()?;
                let pose = convert(source.bone_local(i, initial)?)?;
                // Decoupled members may be converted separately only when the
                // result remains representable by the same set of columns.
                if !direction
                    && C::ALL.into_iter().any(|c| {
                        c.appearance().is_none()
                            && !source.ports.contains_key(c.port())
                            && (c.value(pose) - c.value(setup)).abs() > 1e-5
                    })
                {
                    return Err(Status::error(
                        "BONE_CHANNEL_COUPLING",
                        format!("{}: {}", id, original.id),
                    ));
                }
                dest.write_bone_geometry(i, pose)?;
            }
            if binding != *original {
                bindings.push(binding)
            }
        }
        if direction {
            self.scale_conversion_supported(&bone, ratio)?;
            // Preserve authored angle turns and all angle deltas.
            bone.base_angle = (f64::from(bone.base_angle) + f64::from(old.direction())
                - f64::from(new.direction())) as f32;
        }
        let mut blends = Vec::new();
        for original in self.blend_bindings_for_target(id) {
            let mut b = original.clone();
            if let DeltaKeyforms::Bone(forms) = &mut b.keyforms {
                for f in forms {
                    control.checkpoint()?;
                    if let Some(p) = &mut f.origin {
                        let [x, y] = point([p.x.into(), p.y.into()], true)?;
                        *p = Vec2::new(x as f32, y as f32);
                    }
                    if let Some(s) = &mut f.scale {
                        if !direction && *s != 0. {
                            return Err(invalid());
                        }
                        *s = (f64::from(*s) * ratio) as f32;
                    }
                }
            }
            self.validate_blend_binding(&b).into_result()?;
            blends.push(b);
        }
        bone.setup = setup;
        bone.parent_id = self.resolve_space_parent(parent);
        if !bone.valid_setup() {
            return Err(invalid());
        }
        Ok(BoneChange {
            bone,
            bindings,
            blends,
            error,
            magnitude,
            axes,
        })
    }

    // Grouping remaps setup positions and shape samples. Motion displacements
    // retain their old units, so only unchanged axes can keep their tracks.
    pub(crate) fn check_group_motion_axes(
        &self,
        roots: &[String],
        [width, height]: [f64; 2],
        control: &ConversionControl,
    ) -> Result<(), Status> {
        if width == 1. && height == 1. {
            return Ok(());
        }
        let bones: HashSet<_> = roots
            .iter()
            .map(String::as_str)
            .filter(|id| self.content.bones.contains_key(*id))
            .collect();
        if bones.is_empty() {
            return Ok(());
        }
        for clip in self.motion_order() {
            control.checkpoint()?;
            for (output, target, channel) in self.bone_motion_outputs(clip) {
                let changed = match channel {
                    C::X => width != 1.,
                    C::Y => height != 1.,
                    _ => false,
                };
                if changed && bones.contains(target) {
                    return Err(motion_space_error(target, channel.port(), clip, output));
                }
            }
        }
        Ok(())
    }

    // Direct translation keys are displacements, not absolute poses. Applying
    // a change of basis to stored poses alone cannot convert those keys. An
    // angular offset also fails to commute with anisotropic axis inheritance.
    fn check_bone_tracks(
        &self,
        bone: &Bone,
        old: ParentMap,
        new: ParentMap,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        let constant = !old.residual.direction_unproven && !new.residual.direction_unproven;
        let angular = || {
            if bone.inherit == Inherit::Direction {
                return true;
            }
            let a = old.axes();
            let b = new.axes();
            if a.x_axis == b.x_axis && a.y_axis == b.y_axis {
                return true;
            }
            let (Some([x, y]), Some([u, v])) =
                (b.inverse_vector(a.x_axis), b.inverse_vector(a.y_axis))
            else {
                return false;
            };
            bone.inherit == Inherit::Normal && (x - v).hypot(y + u) <= 1e-6 * x.hypot(y)
        };
        for clip in self.motion_order() {
            control.checkpoint()?;
            for (output, target, c) in self.bone_motion_outputs(clip) {
                if target != bone.id {
                    continue;
                }
                let compatible = match c {
                    C::X => constant && old.basis[0] == new.basis[0],
                    C::Y => constant && old.basis[1] == new.basis[1],
                    C::Rotation | C::ShearX | C::ShearY => angular(),
                    _ => true,
                };
                if !compatible {
                    return Err(motion_space_error(&bone.id, c.port(), clip, output));
                }
            }
        }
        Ok(())
    }

    fn scale_conversion_supported(&self, bone: &Bone, ratio: f64) -> Result<(), Status> {
        if ratio == 1.
            || self
                .iter_active_blend_bindings_for_target(&bone.id)
                .next()
                .is_none()
        {
            return Ok(());
        }
        let id = &bone.id;
        for c in [C::ScaleX, C::ScaleY] {
            let mut low = f64::from(c.value(bone.setup));
            let mut high = low;
            for b in self.bindings_for_scene(id) {
                if let Some(crate::function::Column::Scalar { values, .. }) =
                    b.track.properties().unwrap().column(c.port())
                {
                    for &v in &**values {
                        low = low.min(v.into());
                        high = high.max(v.into())
                    }
                }
            }
            for b in self.iter_active_blend_bindings_for_target(id) {
                if let DeltaKeyforms::Bone(forms) = &b.keyforms {
                    let deltas = forms.iter().map(|f| f64::from(f.scale.unwrap_or_default()));
                    low += deltas.clone().fold(0., f64::min);
                    high += deltas.fold(0., f64::max);
                }
            }
            let (a, b) = bone.scale_bounds();
            let valid = |x: f64| x >= f64::from(a) && x <= f64::from(b);
            if ![low, high, low * ratio, high * ratio]
                .into_iter()
                .all(valid)
            {
                return Err(Status::error(
                    "BONE_SCALE_CLAMP_UNPROVEN",
                    format!("{id}: inherited scale compensation would change BlendShape clamping"),
                ));
            }
        }
        Ok(())
    }

    pub(super) fn verify_reparent_geometry(
        &self,
        plan: &mut ReparentChanges,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        control.checkpoint()?;
        let context = plan.guarantee.context.as_ref().unwrap();
        let mut candidate = SceneWorkspace::new(self);
        candidate.apply(&plan.delta);
        let mut before = crate::DrawableFrame::default();
        let mut after = crate::DrawableFrame::default();
        crate::evaluation::evaluate_frame_including_hidden(
            self,
            &context.parameter_values,
            &mut before,
        )
        .into_result()?;
        control.checkpoint()?;
        crate::evaluation::evaluate_frame_including_hidden(
            &candidate.model(),
            &context.parameter_values,
            &mut after,
        )
        .into_result()?;
        let affected: HashSet<_> = plan.affected.iter().map(String::as_str).collect();
        let mut measured = 0.0f64;
        let mut bounds: Option<[f64; 4]> = None;
        let mut check = |a: Vec2, b: Vec2| {
            measured = measured
                .max((f64::from(a.x) - f64::from(b.x)).hypot(f64::from(a.y) - f64::from(b.y)));
            let (x, y) = (f64::from(a.x), f64::from(a.y));
            bounds = Some(bounds.map_or([x, y, x, y], |[x0, y0, x1, y1]| {
                [x0.min(x), y0.min(y), x1.max(x), y1.max(y)]
            }));
        };
        let after_meshes: std::collections::HashMap<_, _> =
            after.drawables.iter().map(|d| (d.id.as_str(), d)).collect();
        for before in &before.drawables {
            control.checkpoint()?;
            if !affected.contains(before.id.as_str()) {
                continue;
            }
            let after = after_meshes[before.id.as_str()];
            for (a, b) in before.positions.iter().zip(&after.positions) {
                check(*a, *b);
            }
        }
        // Include the moved deformers' own geometry in the reference scale and
        // native check, even when a subtree has no Mesh or only a tiny child.
        let after_deformers: std::collections::HashMap<_, _> =
            after.deformers.iter().map(|d| (d.id.as_str(), d)).collect();
        for before in &before.deformers {
            control.checkpoint()?;
            if !affected.contains(before.id.as_str()) {
                continue;
            }
            let after = after_deformers[before.id.as_str()];
            for (a, b) in before.points.iter().zip(&after.points) {
                check(*a, *b);
            }
        }
        for (a, b) in before
            .bones
            .iter()
            .zip(&after.bones)
            .filter(|(a, _)| affected.contains(a.id.as_str()))
        {
            let vec = |[x, y]: [f64; 2]| Vec2::new(x as f32, y as f32);
            for (p, q) in [
                (a.origin, b.origin),
                (a.x_axis, b.x_axis),
                (a.y_axis, b.y_axis),
            ] {
                check(vec(p), vec(q));
            }
        }
        let residual = if plan.guarantee.strategy == ReparentStrategy::PreserveParameterDomain {
            self.reparent_residual_bound(&candidate.model(), plan, context, control)?
        } else {
            0.
        };
        let g = &mut plan.guarantee;
        g.reference_scale = g
            .reference_scale
            .max(bounds.map_or(1., |[x0, y0, x1, y1]| (x1 - x0).hypot(y1 - y0).max(1.)));
        g.measured_error = g.measured_error.max(measured);
        g.error_bound = g.error_bound.max(measured) + residual;
        if !g.error_bound.is_finite()
            || g.error_bound > g.tolerance + g.relative_tolerance * g.reference_scale
        {
            return Err(Status::error(
                "REPARENT_TOLERANCE_EXCEEDED",
                format!(
                    "Native geometry error {} (bound {}) exceeds {} model units",
                    g.measured_error,
                    g.error_bound,
                    g.tolerance + g.relative_tolerance * g.reference_scale
                ),
            ));
        }
        plan.report.reparent_guarantee = Some(g.clone());
        Ok(())
    }
}
