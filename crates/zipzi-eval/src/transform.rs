//! Shared pose, lattice interpolation and parent composition.
use crate::BoneWorld;
use crate::{deformers::*, geometry::validate_positions, grid::*};
use zipzi_contract::{animation::SceneDelta, function::MixMode, model::*};

fn origin32(p: PreciseVec2) -> Result<Vec2, Status> {
    let p = Vec2::new(p.x as f32, p.y as f32);
    validate_positions(&[p]).into_result()?;
    Ok(p)
}
/// Borrowed projection for interpolation and external formats. Neutral values
/// are synthesized, never stored in the document as irrelevant source fields.
pub struct SceneSample<'a> {
    pub keys: &'a [f32],
    pub positions: &'a [Vec2],
    pub rotation: RotationPose,
    pub appearance: Appearance,
    pub draw_order: f32,
}

/// Borrow the same rows from a frozen Function or a transient authoring track.
#[derive(Clone, Copy)]
pub enum SceneSamples<'a> {
    Warp(&'a [WarpKeyform]),
    Rotation(&'a [RotationKeyform]),
    Part(&'a [PartKeyform]),
    Bone(&'a [BoneKeyform]),
}

impl<'a> From<&'a SceneTrack> for SceneSamples<'a> {
    fn from(track: &'a SceneTrack) -> Self {
        match track {
            SceneTrack::Warp { keyforms, .. } => Self::Warp(keyforms),
            SceneTrack::Rotation { keyforms, .. } => Self::Rotation(keyforms),
            SceneTrack::Part { keyforms, .. } => Self::Part(keyforms),
            SceneTrack::Bone { keyforms, .. } => Self::Bone(keyforms),
        }
    }
}

impl<'a> SceneSamples<'a> {
    pub fn is_empty(self) -> bool {
        match self {
            Self::Warp(f) => f.is_empty(),
            Self::Rotation(f) => f.is_empty(),
            Self::Part(f) => f.is_empty(),
            Self::Bone(f) => f.is_empty(),
        }
    }

    pub fn sample(self, index: usize) -> SceneSample<'a> {
        match self {
            Self::Warp(keyforms) => {
                let f = &keyforms[index];
                SceneSample {
                    keys: &f.keys,
                    positions: &f.positions,
                    rotation: RotationPose::default(),
                    appearance: f.appearance,
                    draw_order: 0.0,
                }
            }
            Self::Rotation(keyforms) => {
                let f = &keyforms[index];
                SceneSample {
                    keys: &f.keys,
                    positions: &[],
                    rotation: f.rotation,
                    appearance: f.appearance,
                    draw_order: 0.0,
                }
            }
            Self::Part(keyforms) => {
                let f = &keyforms[index];
                SceneSample {
                    keys: &f.keys,
                    positions: &[],
                    rotation: RotationPose::default(),
                    appearance: Appearance::default(),
                    draw_order: f.draw_order,
                }
            }
            Self::Bone(keyforms) => SceneSample {
                keys: &keyforms[index].keys,
                positions: &[],
                rotation: RotationPose::default(),
                appearance: Appearance::default(),
                draw_order: 0.,
            },
        }
    }
}

#[derive(Debug, Clone)]
pub struct RuntimeRotationPose {
    pub origin: Vec2,
    pub angle: f32,
    pub scale: f32,
    pub reflect_x: bool,
    pub reflect_y: bool,
}
impl From<RotationPose> for RuntimeRotationPose {
    fn from(p: RotationPose) -> Self {
        Self {
            origin: Vec2::new(p.origin.x as f32, p.origin.y as f32),
            angle: p.angle,
            scale: p.scale,
            reflect_x: p.reflect_x,
            reflect_y: p.reflect_y,
        }
    }
}
impl Default for RuntimeRotationPose {
    fn default() -> Self {
        RotationPose::default().into()
    }
}

#[derive(Debug, Clone, Default)]
pub struct TransformSource {
    kind: TransformKind,
    rows: usize,
    columns: usize,
    quad: bool,
    pub base_angle: f32,
}
impl From<&Transform> for TransformSource {
    fn from(t: &Transform) -> Self {
        Self {
            kind: t.kind(),
            rows: t.warp().map_or(0, |w| w.rows as usize),
            columns: t.warp().map_or(0, |w| w.columns as usize),
            quad: t.warp().is_some_and(|w| w.quad),
            base_angle: t.rotation().map_or(0.0, |r| r.base_angle),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct TransformState {
    pub source: TransformSource,
    pub pose: RuntimeRotationPose,
    pub points: Vec<f32>,
    pub appearance: Appearance,
    pub inherited_scale: f32,
    pub enabled: bool,
}

impl TransformState {
    pub fn apply(&self, points: &mut [Vec2]) {
        if self.source.kind == TransformKind::Warp {
            warp_points_in_place(
                self.source.rows as i32,
                self.source.columns as i32,
                self.source.quad,
                &self.points,
                points,
            );
        } else {
            rotation_points_in_place(
                self.source.base_angle,
                self.pose.angle,
                self.pose.scale,
                PsmVec2::new(self.pose.origin.x, self.pose.origin.y),
                self.pose.reflect_x,
                self.pose.reflect_y,
                points,
            );
        }
    }

    pub fn point(&self, p: PsmVec2) -> PsmVec2 {
        let input = [p.x, p.y];
        let mut output = [0.0f32; 2];
        if self.source.kind == TransformKind::Warp {
            warp_points(
                self.source.rows as i32,
                self.source.columns as i32,
                self.source.quad,
                &self.points,
                &input,
                &mut output,
                1,
            );
        } else {
            rotation_points(
                self.source.base_angle,
                self.pose.angle,
                self.pose.scale,
                PsmVec2::new(self.pose.origin.x, self.pose.origin.y),
                self.pose.reflect_x,
                self.pose.reflect_y,
                &input,
                &mut output,
                1,
            );
        }
        PsmVec2::new(output[0], output[1])
    }
}

#[allow(clippy::too_many_arguments)]
pub fn evaluate<'a>(
    t: &Transform,
    part_enabled: bool,
    ancestor: Option<&TransformState>,
    bone: Option<&BoneWorld>,
    b: Option<SceneSamples<'_>>,
    selection: Option<&Selection>,
    changes: impl Iterator<Item = &'a SceneDelta>,
    deltas: impl Iterator<Item = (&'a DeltaKeyforms, usize)>,
    blend_selections: &[BlendSelection],
    include_hidden: bool,
    points: &mut Vec<Vec2>,
    output: &mut TransformState,
) -> Status {
    let id = &t.id;
    let mut transform_state = std::mem::take(&mut *output);
    transform_state.points.clear();
    transform_state = TransformState {
        source: t.into(),
        pose: t.rotation().map(|r| r.pose).unwrap_or_default().into(),
        points: transform_state.points,
        appearance: t.appearance,
        inherited_scale: 1.0,
        enabled: t.enabled && part_enabled,
    };
    points.clear();
    if let Some(w) = t.warp() {
        points.extend_from_slice(&w.points);
    }
    if let Some(sel) = selection {
        transform_state.enabled &= sel.enabled;
    }
    if let Some(parent) = ancestor {
        transform_state.enabled &= parent.enabled;
    }

    if transform_state.enabled || include_hidden {
        if let Some(b_ref) = b {
            let sel = selection.as_ref().unwrap();
            transform_state.appearance = blend_appearance(sel, |i| b_ref.sample(i).appearance);
            if t.kind() == TransformKind::Rotation {
                transform_state.pose = RuntimeRotationPose::default();
                transform_state.pose.scale = 0.0;
                let first = b_ref.sample(sel.indices[0]).rotation;
                transform_state.pose.reflect_x = first.reflect_x;
                transform_state.pose.reflect_y = first.reflect_y;
                for k in 0..sel.indices.len() {
                    let p = b_ref.sample(sel.indices[k]).rotation;
                    let origin = match origin32(p.origin) {
                        Ok(orig) => orig,
                        Err(s) => return s,
                    };
                    let w = sel.weights[k];
                    transform_state.pose.origin.x += origin.x * w;
                    transform_state.pose.origin.y += origin.y * w;
                    transform_state.pose.angle += p.angle * w;
                    transform_state.pose.scale += p.scale * w;
                }
            }
        }
        if t.kind() == TransformKind::Warp {
            let sel_ref = selection.unwrap_or(default_selection());
            let blended = blend_positions(
                sel_ref,
                |i| {
                    if let Some(b_ref) = b {
                        b_ref.sample(i).positions
                    } else {
                        &t.warp().unwrap().points
                    }
                },
                points,
            );
            match blended {
                Ok(()) => (),
                Err(s) => return s,
            }
        } else if b.is_none() {
            let origin = match origin32(t.rotation().unwrap().pose.origin) {
                Ok(orig) => orig,
                Err(s) => return s,
            };
            transform_state.pose.origin = origin;
        }

        for change in changes {
            if !change.warp.is_empty() {
                if change.warp.len() != points.len() {
                    return Status::error("INCOMPATIBLE_WARP_LAYOUT", id);
                }
                for (p, delta) in points.iter_mut().zip(&change.warp) {
                    p.x = MixMode::Additive.apply(p.x, delta.x, 1.);
                    p.y = MixMode::Additive.apply(p.y, delta.y, 1.);
                }
            }
            for (channel, delta) in zipzi_contract::document::MeshAppearanceChannel::ALL
                .into_iter()
                .zip(change.appearance)
            {
                if delta != 0. {
                    let v = channel.get(transform_state.appearance);
                    channel.set(
                        &mut transform_state.appearance,
                        MixMode::Additive.apply(v, delta, 1.).clamp(0., 1.),
                    );
                }
            }
            if t.kind() == TransformKind::Rotation {
                let p = &mut transform_state.pose;
                p.origin.x = MixMode::Additive.apply(p.origin.x, change.origin[0], 1.);
                p.origin.y = MixMode::Additive.apply(p.origin.y, change.origin[1], 1.);
                p.angle = MixMode::Additive
                    .apply(p.angle, change.angle, 1.)
                    .clamp(-3600., 3600.);
                let (min, max) = t.rotation_scale_bounds();
                p.scale = MixMode::Multiply
                    .apply(p.scale, change.scale, 1.)
                    .clamp(min, max);
                if let Some(x) = change.reflect_x {
                    p.reflect_x = x;
                }
                if let Some(y) = change.reflect_y {
                    p.reflect_y = y;
                }
            }
        }

        let mut bs_list = deltas.peekable();
        if bs_list.peek().is_some() {
            for (rows, slot) in bs_list {
                match (rows, t.kind()) {
                    (DeltaKeyforms::Warp(ref forms), TransformKind::Warp) => {
                        let selection = blend_selections[slot].as_slice();
                        for &(kf_idx, eff_w) in selection {
                            if kf_idx < forms.len() {
                                let f = &forms[kf_idx];
                                for (p, dp) in points.iter_mut().zip(&f.points) {
                                    p.x = MixMode::Additive.apply(p.x, dp.x, eff_w);
                                    p.y = MixMode::Additive.apply(p.y, dp.y, eff_w);
                                }
                                if let Some(d_op) = f.opacity {
                                    transform_state.appearance.opacity = MixMode::Additive.apply(
                                        transform_state.appearance.opacity,
                                        d_op,
                                        eff_w,
                                    );
                                }
                                if let Some(d_mul) = f.multiply {
                                    for (channel, delta) in
                                        transform_state.appearance.multiply.iter_mut().zip(d_mul)
                                    {
                                        *channel = MixMode::Additive.apply(*channel, delta, eff_w);
                                    }
                                }
                                if let Some(d_scr) = f.screen {
                                    for (channel, delta) in
                                        transform_state.appearance.screen.iter_mut().zip(d_scr)
                                    {
                                        *channel = MixMode::Additive.apply(*channel, delta, eff_w);
                                    }
                                }
                            }
                        }
                    }
                    (DeltaKeyforms::Rotation(ref forms), TransformKind::Rotation) => {
                        let selection = blend_selections[slot].as_slice();
                        for &(kf_idx, eff_w) in selection {
                            if kf_idx < forms.len() {
                                let f = &forms[kf_idx];
                                if let Some(d_orig) = f.origin {
                                    transform_state.pose.origin.x = MixMode::Additive.apply(
                                        transform_state.pose.origin.x,
                                        d_orig.x,
                                        eff_w,
                                    );
                                    transform_state.pose.origin.y = MixMode::Additive.apply(
                                        transform_state.pose.origin.y,
                                        d_orig.y,
                                        eff_w,
                                    );
                                }
                                if let Some(d_ang) = f.angle {
                                    transform_state.pose.angle = MixMode::Additive.apply(
                                        transform_state.pose.angle,
                                        d_ang,
                                        eff_w,
                                    );
                                }
                                if let Some(d_scale) = f.scale {
                                    transform_state.pose.scale = MixMode::Additive.apply(
                                        transform_state.pose.scale,
                                        d_scale,
                                        eff_w,
                                    );
                                }
                                if let Some(d_op) = f.opacity {
                                    transform_state.appearance.opacity = MixMode::Additive.apply(
                                        transform_state.appearance.opacity,
                                        d_op,
                                        eff_w,
                                    );
                                }
                                if let Some(d_mul) = f.multiply {
                                    for (channel, delta) in
                                        transform_state.appearance.multiply.iter_mut().zip(d_mul)
                                    {
                                        *channel = MixMode::Additive.apply(*channel, delta, eff_w);
                                    }
                                }
                                if let Some(d_scr) = f.screen {
                                    for (channel, delta) in
                                        transform_state.appearance.screen.iter_mut().zip(d_scr)
                                    {
                                        *channel = MixMode::Additive.apply(*channel, delta, eff_w);
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }

            if t.kind() == TransformKind::Rotation {
                transform_state.pose.angle = transform_state.pose.angle.clamp(-3600.0, 3600.0);
                let (minimum, maximum) = t.rotation_scale_bounds();
                transform_state.pose.scale = transform_state.pose.scale.clamp(minimum, maximum);
            }
            transform_state.appearance.opacity = transform_state.appearance.opacity.clamp(0.0, 1.0);
            for c in 0..3 {
                transform_state.appearance.multiply[c] =
                    transform_state.appearance.multiply[c].clamp(0.0, 1.0);
                transform_state.appearance.screen[c] =
                    transform_state.appearance.screen[c].clamp(0.0, 1.0);
            }
        }

        transform_state.inherited_scale = if t.kind() == TransformKind::Rotation {
            transform_state.pose.scale
        } else {
            1.0
        };

        if let Some(world) = bone {
            world.apply_points(points);
        }
        if let Some(parent) = ancestor {
            inherit_appearance(&mut transform_state.appearance, &parent.appearance);
            if t.kind() == TransformKind::Warp {
                parent.apply(points);
                transform_state.inherited_scale = parent.inherited_scale;
            } else {
                let mut origin =
                    PsmVec2::new(transform_state.pose.origin.x, transform_state.pose.origin.y);
                let adj = if parent.source.kind == TransformKind::Rotation {
                    // A rotation is affine: derive its direction without its
                    // translation. Subtracting nearby large world points
                    // loses precision, especially after importing small scales.
                    let mut zero = PsmVec2::default();
                    let adj = rotation_parent_angle(
                        true,
                        |point| {
                            let input = [point.x, point.y];
                            let mut output = [0.; 2];
                            rotation_points(
                                parent.source.base_angle,
                                parent.pose.angle,
                                parent.pose.scale,
                                PsmVec2::default(),
                                parent.pose.reflect_x,
                                parent.pose.reflect_y,
                                &input,
                                &mut output,
                                1,
                            );
                            PsmVec2::new(output[0], output[1])
                        },
                        &mut zero,
                    );
                    origin = parent.point(origin);
                    adj
                } else {
                    rotation_parent_angle(false, |point| parent.point(point), &mut origin)
                };
                transform_state.pose.angle += adj;
                transform_state.pose.origin = Vec2::new(origin.x, origin.y);
                transform_state.pose.scale *= parent.inherited_scale;
                transform_state.inherited_scale = transform_state.pose.scale;
            }
        }

        transform_state.points.reserve(points.len() * 2);
        for p in points.iter() {
            transform_state.points.push(p.x);
            transform_state.points.push(p.y);
        }
        let s = validate_positions(points);
        if !s.is_ok() {
            return Status::error(s.code, format!("{}.evaluated_points", id));
        }
    }

    *output = transform_state;
    Status::ok()
}
