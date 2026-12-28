//! Shared activation and math for a validated, indexed pose.
use super::*;
use std::collections::BTreeMap;
mod schedule;
pub use schedule::{solve, Binding, PhysicsInput, Simulation};
/// A manual slider reads time from channels. Like an ordered function it
/// has no source bone, even if the bound target field contains index zero.
#[inline]
fn active(
    constraint: &RigConstraint,
    source: usize,
    active_bones: &[bool],
    skin_matches: impl FnOnce() -> bool,
) -> bool {
    let enabled = match constraint.kind {
        ConstraintKind::Slider {
            source: SliderSource::Manual,
            ..
        }
        | ConstraintKind::Function { .. } => true,
        _ => active_bones[source],
    };
    enabled && (!constraint.skin_required || skin_matches())
}

pub type V = [f64; 2];
pub fn len(v: V) -> f64 {
    v[0].hypot(v[1])
}
pub fn angle(v: V) -> f64 {
    v[1].atan2(v[0]).to_degrees()
}
fn cross(a: V, b: V) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
pub fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1]]
}
pub fn turn(v: V, degrees: f64) -> V {
    let (s, c) = degrees.to_radians().sin_cos();
    [c * v[0] - s * v[1], s * v[0] + c * v[1]]
}
pub fn wrap(a: f64) -> f64 {
    let a = a.rem_euclid(360.);
    if a > 180. {
        a - 360.
    } else {
        a
    }
}
fn inv(m: BoneWorld, v: V) -> V {
    let det = cross(m.x_axis, m.y_axis);
    if det.abs() < 1e-10 {
        [0., 0.]
    } else {
        [cross(v, m.y_axis) / det, cross(m.x_axis, v) / det]
    }
}
const IDENTITY: BoneWorld = BoneWorld {
    origin: [0.; 2],
    x_axis: [1., 0.],
    y_axis: [0., 1.],
    direction_scale: None,
};

pub trait PropertyMix {
    fn mix(self) -> ConstraintChannel;
}
impl PropertyMix for TransformProperty {
    fn mix(self) -> ConstraintChannel {
        use ConstraintChannel as C;
        use TransformProperty::*;
        match self {
            Rotate => C::MixRotate,
            X => C::MixX,
            Y => C::MixY,
            ScaleX => C::MixScaleX,
            ScaleY => C::MixScaleY,
            ShearY => C::MixShearY,
        }
    }
}
/// Channels addressed by constraint index. None is distinct from writing zero.
#[derive(Clone, Default)]
pub struct ConstraintWrites([Option<f32>; ConstraintChannel::Time as usize + 1]);
impl ConstraintWrites {
    pub fn get(&self, key: ConstraintChannel) -> Option<f32> {
        self.0[key as usize]
    }
    pub fn set(&mut self, key: ConstraintChannel, value: Option<f32>) {
        self.0[key as usize] = value;
    }
}
pub struct Values<'a> {
    pub indexed: Option<&'a ConstraintWrites>,
    pub setup: &'a BTreeMap<ConstraintChannel, f32>,
    pub driven: Option<&'a BTreeMap<ConstraintChannel, f32>>,
    pub animated: Option<&'a BTreeMap<ConstraintChannel, f32>>,
}
impl Values<'_> {
    pub fn get(&self, k: ConstraintChannel, default: f64) -> f64 {
        if let Some(value) = self.indexed.and_then(|v| v.0[k as usize]) {
            return value.into();
        }
        self.animated
            .and_then(|m| m.get(&k))
            .or_else(|| self.driven.and_then(|d| d.get(&k)))
            .or_else(|| self.setup.get(&k))
            .copied()
            .map_or(default, f64::from)
    }
}

/// Per evaluator, reused across paths and polygon clips.
#[derive(Default, Debug)]
pub struct Workspace {
    pub locals: Vec<BoneLocal>,
    pub control: crate::skinning::ControlPoints,
    pub path: path::Workspace,
}

pub struct Pose<'a> {
    pub terminal_path: bool,
    pub tree: &'a BoneTree,
    pub lengths: &'a [f32],
    pub authored_locals: &'a [BoneLocal],
    pub locals: &'a mut [BoneLocal],
    pub worlds: &'a mut [BoneWorld],
}
impl Pose<'_> {
    fn parent(&self, i: usize) -> BoneWorld {
        self.tree.parent(i).map_or(IDENTITY, |p| self.worlds[p])
    }
    /// Make a completed batch of local writes visible to the next step.
    pub fn propagate(&mut self, changed: impl IntoIterator<Item = usize>) {
        for i in changed {
            self.update(i);
            self.descendants(i);
        }
    }
    pub fn update(&mut self, i: usize) {
        self.worlds[i] = self.tree.world_for_local(i, self.locals[i], self.worlds);
    }
    pub fn descendants(&mut self, i: usize) {
        for pos in self.tree.subtrees[i].clone() {
            self.update(self.tree.preorder()[pos]);
        }
    }
    pub fn recover_local(&mut self, i: usize) {
        let parent = self.parent(i);
        let w = self.worlds[i];
        let xy = inv(parent, sub(w.origin, parent.origin));
        let rotation = match self.tree.inherit[i] {
            Inherit::NoScale | Inherit::NoScaleOrReflection => angle(inv(parent, w.x_axis)),
            _ => 0.,
        };
        let basis = world(
            BoneLocal {
                rotation: rotation as f32,
                ..Default::default()
            },
            Some(parent),
            self.tree.inherit[i],
        );
        let x = inv(basis, w.x_axis);
        let y = inv(basis, w.y_axis);
        let r = angle(x);
        let reflected = cross(x, y) < 0.;
        self.locals[i] = BoneLocal {
            x: xy[0],
            y: xy[1],
            rotation: (rotation + r) as f32,
            scale_x: len(x) as f32,
            scale_y: (if reflected { -len(y) } else { len(y) }) as f32,
            shear_x: 0.,
            shear_y: wrap(angle(y) - r + if reflected { 90. } else { -90. }) as f32,
            ..self.locals[i]
        };
    }
    fn recover_legacy_no_scale(&mut self, i: usize) {
        let parent = self.parent(i);
        let target = self.worlds[i];
        let xy = inv(parent, sub(target.origin, parent.origin));
        let basis = world(
            BoneLocal {
                rotation: self.authored_locals[i].rotation,
                ..Default::default()
            },
            Some(parent),
            self.tree.inherit[i],
        );
        let x = inv(basis, target.x_axis);
        let y = inv(basis, target.y_axis);
        let scale_x = len(x);
        let det = cross(x, y);
        let (rotation, scale_y, shear_y) = if scale_x > 0.0001 {
            let dot = x[0] * y[0] + x[1] * y[1];
            (angle(x), det / scale_x, -dot.atan2(det).to_degrees())
        } else {
            (90. - angle(y), len(y), 0.)
        };
        self.locals[i] = BoneLocal {
            x: xy[0],
            y: xy[1],
            rotation: rotation as f32,
            scale_x: if scale_x > 0.0001 { scale_x as f32 } else { 0. },
            scale_y: scale_y as f32,
            shear_x: 0.,
            shear_y: shear_y as f32,
            ..self.locals[i]
        };
    }
    pub fn property(&self, i: usize, k: TransformProperty, local: bool, off: &[f32; 6]) -> f64 {
        use TransformProperty::*;
        let l = self.locals[i];
        let w = self.worlds[i];
        let offset = f64::from(off[k as usize]);
        if local {
            return offset
                + match k {
                    Rotate => f64::from(l.rotation),
                    X => l.x,
                    Y => l.y,
                    ScaleX => f64::from(l.scale_x),
                    ScaleY => f64::from(l.scale_y),
                    ShearY => f64::from(l.shear_y),
                };
        }
        match k {
            X | Y => w.point([off[1] as f64, off[2] as f64])[usize::from(k == Y)],
            Rotate => (angle(w.x_axis)
                + if cross(w.x_axis, w.y_axis) > 0. {
                    offset
                } else {
                    -offset
                })
            .rem_euclid(360.),
            ScaleX => len(w.x_axis) + offset,
            ScaleY => len(w.y_axis) + offset,
            ShearY => angle(w.y_axis) - angle(w.x_axis) - 90. + offset,
        }
    }
    fn write(
        &mut self,
        i: usize,
        k: TransformProperty,
        value: f64,
        mix: f64,
        add: bool,
        world_scale_factors: Option<&mut [f64; 2]>,
    ) {
        use TransformProperty::*;
        let scale = matches!(k, ScaleX | ScaleY);
        let target = |old: f64| {
            if add && scale {
                old * (1. + (value - 1.) * mix)
            } else if add {
                old + value * mix
            } else {
                old + (value - old) * mix
            }
        };
        let Some(scale_factors) = world_scale_factors else {
            let l = &mut self.locals[i];
            let dst = match k {
                Rotate => &mut l.rotation,
                X => return l.x = target(l.x),
                Y => return l.y = target(l.y),
                ScaleX => &mut l.scale_x,
                ScaleY => &mut l.scale_y,
                ShearY => &mut l.shear_y,
            };
            if !scale || add || *dst != 0. {
                *dst = target(f64::from(*dst)) as f32;
            }
            return;
        };
        let w = &mut self.worlds[i];
        match k {
            X => w.origin[0] = target(w.origin[0]),
            Y => w.origin[1] = target(w.origin[1]),
            Rotate => {
                let delta = wrap(value - if add { 0. } else { angle(w.x_axis) }) * mix;
                w.x_axis = turn(w.x_axis, delta);
                w.y_axis = turn(w.y_axis, delta);
            }
            ScaleX | ScaleY => {
                let axis = if k == ScaleX {
                    &mut w.x_axis
                } else {
                    &mut w.y_axis
                };
                let l = len(*axis);
                if l > 0. {
                    let factor = target(l) / l;
                    scale_factors[usize::from(k == ScaleY)] *= factor;
                    *axis = scaled(*axis, factor);
                }
            }
            ShearY => {
                let delta = if add {
                    value
                } else {
                    wrap(value + 90. - angle(w.y_axis) + angle(w.x_axis))
                };
                if delta * mix != 0. {
                    w.direction_scale = None;
                    w.y_axis = turn(w.y_axis, delta * mix);
                }
            }
        }
    }
}
fn stretch(l: &mut BoneLocal, f: f64, mode: ScaleYMode) {
    l.scale_x *= f as f32;
    match mode {
        ScaleYMode::None => {}
        ScaleYMode::Uniform => l.scale_y *= f as f32,
        ScaleYMode::Volume => {
            l.scale_y /= if f < 0.7 {
                0.25 + 0.642857 * f as f32
            } else {
                f as f32
            }
        }
    }
}
fn ik_one(s: &mut Pose<'_>, i: usize, target: V, mix: f64, v: &Values<'_>, mode: ScaleYMode) {
    let parent = s.parent(i);
    let l = s.locals[i];
    let w = s.worlds[i];
    let direction = sub(target, w.origin);
    let basis = world(BoneLocal::default(), Some(parent), s.tree.inherit[i]);
    let desired = match s.tree.inherit[i] {
        Inherit::NoScale | Inherit::NoScaleOrReflection => inv(parent, direction),
        _ => inv(basis, direction),
    };
    let target_angle = angle(desired) - f64::from(s.tree.base_angles[i]) - f64::from(l.shear_x)
        + if l.scale_x < 0. { 180. } else { 0. };
    let local = &mut s.locals[i];
    local.rotation += (wrap(target_angle - f64::from(l.rotation)) * mix) as f32;
    let distance = match s.tree.inherit[i] {
        Inherit::NoScale | Inherit::NoScaleOrReflection => len(direction),
        _ => len(desired),
    };
    let length = f64::from(s.lengths[i]) * f64::from(l.scale_x);
    if length > 1e-5
        && ((distance > length && v.get(ConstraintChannel::Stretch, 0.) != 0.)
            || (distance < length && v.get(ConstraintChannel::Compress, 0.) != 0.))
    {
        stretch(local, 1. + (distance / length - 1.) * mix, mode);
    }
    s.update(i);
    s.descendants(i);
}

// In the grandparent's coordinates the tip of a bent lower link describes an
// ellipse around the elbow. Its intersections with a circle give the two IK poses.
fn ik_two(
    s: &mut Pose<'_>,
    upper: usize,
    lower: usize,
    target: V,
    mix: f64,
    v: &Values<'_>,
    mode: ScaleYMode,
) {
    let p = s.locals[upper];
    let sx = f64::from(p.scale_x.abs());
    let sy = f64::from(p.scale_y.abs());
    let stretch_enabled = v.get(ConstraintChannel::Stretch, 0.) != 0.;
    let bend = if v.get(ConstraintChannel::BendPositive, 1.) != 0. {
        1.
    } else {
        -1.
    };
    let uniform = (sx - sy).abs() <= 1e-5;
    if !uniform || stretch_enabled {
        s.locals[lower].y = 0.;
    }
    let c = s.locals[lower];
    let grandparent = s.parent(upper);
    let elbow = s.worlds[upper].vector([c.x.into(), c.y.into()]);
    let first = len(inv(grandparent, elbow));
    let direction = inv(grandparent, sub(target, s.worlds[upper].origin));
    if first < 1e-5 {
        s.locals[lower].rotation = -s.tree.base_angles[lower];
        ik_one(s, upper, target, mix, v, ScaleYMode::None);
        return;
    }
    let second = f64::from(s.lengths[lower]) * f64::from(c.scale_x.abs());
    let a = second * sx;
    let b = second * sy;
    let mut radius = len(direction);
    let soft =
        v.get(ConstraintChannel::Softness, 0.) * sx * (1. + f64::from(c.scale_x.abs())) * 0.5;
    if soft > 0. {
        let excess = radius - first - a + soft;
        if excess > 0. {
            radius -= excess - soft * (1. - (1. - (excess / (2. * soft)).min(1.)).powi(2));
        }
    }
    let quadratic = a * a - b * b;
    let linear = 2. * first * a;
    let constant = first * first + b * b - radius * radius;
    // Two endpoints, at most one stationary point and two real roots.
    let mut candidates = [-1., 1., 0., 0., 0.];
    let mut count = 2;
    let mut push = |value| {
        candidates[count] = value;
        count += 1;
    };
    if uniform {
        if stretch_enabled && radius > first + a {
            stretch(
                &mut s.locals[upper],
                1. + mix * (radius / (first + a) - 1.),
                mode,
            );
        }
        if linear != 0. {
            push((-constant / linear).clamp(-1., 1.));
        }
    } else {
        push((-linear / (2. * quadratic)).clamp(-1., 1.));
        let disc = linear * linear - 4. * quadratic * constant;
        if disc >= 0. {
            for root in [
                (-linear - disc.sqrt()) / (2. * quadratic),
                (-linear + disc.sqrt()) / (2. * quadratic),
            ] {
                if (-1. ..=1.).contains(&root) {
                    push(root);
                }
            }
        }
    }
    let error = |u: f64| (quadratic * u * u + linear * u + constant).abs();
    let cos = candidates[..count]
        .iter()
        .copied()
        .min_by(|u, v| {
            let d = error(*u) - error(*v);
            if d.abs() < 1e-9 {
                (first + a * u).abs().total_cmp(&(first + a * v).abs())
            } else {
                d.total_cmp(&0.)
            }
        })
        .unwrap_or(1.);
    let elbow_angle = bend * cos.acos();
    let base = angle(direction) - angle([first + a * cos, b * elbow_angle.sin()]);
    let mirror = if p.scale_x * p.scale_y < 0. { -1. } else { 1. };
    let offset = angle([c.x.into(), c.y.into()]) * mirror;
    let rotation = base - offset - f64::from(s.tree.base_angles[upper])
        + if p.scale_x < 0. { 180. } else { 0. };
    // Convert the elbow direction back into the upper bone's local basis
    // before removing the lower bone's local X-axis shear.
    let flex = (elbow_angle.to_degrees() + offset) * mirror
        - f64::from(s.tree.base_angles[lower])
        - f64::from(c.shear_x)
        + if c.scale_x < 0. { 180. } else { 0. };
    s.locals[upper].rotation += (wrap(rotation - f64::from(p.rotation)) * mix) as f32;
    s.locals[lower].rotation += (wrap(flex - f64::from(c.rotation)) * mix) as f32;
    s.update(upper);
    s.descendants(upper);
}

pub mod path;
pub use path::EvaluatedPath;

pub fn ik_mix(bones: &[usize], tree: &BoneTree, values: &Values<'_>) -> Option<f64> {
    let mix = values.get(ConstraintChannel::Mix, 1.);
    (mix != 0.
        && (bones.len() == 1
            || bones
                .iter()
                .all(|&bone| tree.inherit[bone] == Inherit::Normal)))
    .then_some(mix)
}

pub fn apply_ik(
    s: &mut Pose<'_>,
    bones: &[usize],
    target: usize,
    mix: f64,
    values: &Values<'_>,
    scale_y: ScaleYMode,
) {
    let target = s.worlds[target].origin;
    if bones.len() == 1 {
        ik_one(s, bones[0], target, mix, values, scale_y);
    } else {
        ik_two(s, bones[0], bones[1], target, mix, values, scale_y);
    }
}

pub fn apply_transform(
    s: &mut Pose<'_>,
    bones: &[usize],
    target: usize,
    kind: &ConstraintKind,
    legacy_spine_42: bool,
    values: &Values<'_>,
) -> bool {
    let ConstraintKind::Transform {
        local_source,
        local_target,
        additive,
        clamp,
        offsets,
        mappings,
    } = kind
    else {
        return false;
    };
    let mut applied = false;
    for &b in bones {
        let mut scale_factors = [1.; 2];
        for m in mappings {
            let mix = values.get(m.to.mix(), 1.);
            if mix == 0. {
                continue;
            }
            applied = true;
            let src = s.property(target, m.from, *local_source, offsets);
            let v = f64::from(m.offset) + (src - f64::from(m.origin)) * f64::from(m.scale);
            let v = if *clamp {
                v.clamp(
                    f64::from(m.max.min(m.offset)),
                    f64::from(m.max.max(m.offset)),
                )
            } else {
                v
            };
            s.write(
                b,
                m.to,
                v,
                mix,
                *additive,
                (!local_target).then_some(&mut scale_factors),
            );
        }
        // A uniform signed scale is meaningful only after both axes are written.
        if let Some(scale) = s.worlds[b].direction_scale {
            let [x, y] = scale_factors.map(|v| v as f32);
            s.worlds[b].direction_scale = (x == y).then_some(scale * x);
        }
        if !applied {
            continue;
        }
        if *local_target {
            s.update(b);
        } else if legacy_spine_42
            && matches!(
                s.tree.inherit[b],
                Inherit::NoScale | Inherit::NoScaleOrReflection
            )
        {
            s.recover_legacy_no_scale(b);
        } else {
            s.recover_local(b);
        }
        s.descendants(b);
    }

    applied
}

/// The playback API returns only world matrices. A final, parent-first
/// path chain can leave its locals stale if later solvers neither read
/// them nor rebuild their branch by changing an ancestor.
pub fn terminal_path<T>(
    solvers: &[T],
    tree: &BoneTree,
    describe: impl Fn(&T) -> (&ConstraintKind, usize, &[usize]),
) -> Option<usize> {
    let i = solvers
        .iter()
        .rposition(|s| matches!(describe(s).0, ConstraintKind::Path { .. }))?;
    let chain = describe(&solvers[i]).2;
    let root = *chain.first()?;
    if !chain.windows(2).all(|p| tree.parent(p[1]) == Some(p[0])) {
        return None;
    }
    let mut affected = vec![false; tree.setup().len()];
    for &bone in chain {
        affected[bone] = true;
    }
    // Skinning recomposes these bones from their solved local transforms.
    if tree.skin_steps.iter().any(|(bone, _)| affected[*bone]) {
        return None;
    }
    let mut parent = tree.parent(root);
    while let Some(bone) = parent {
        affected[bone] = true;
        parent = tree.parent(bone);
    }
    for solver in &solvers[i + 1..] {
        let (kind, target, bones) = describe(solver);
        if !matches!(
            kind,
            ConstraintKind::Transform { .. } | ConstraintKind::Ik { .. }
        ) || affected[target]
            || bones.iter().any(|&bone| affected[bone])
        {
            return None;
        }
    }
    Some(i)
}

/// Bind a spatial constraint after the bone and slot tables are fixed.
fn bind_constraint(
    c: &RigConstraint,
    tree: &BoneTree,
    ids: &HashMap<String, usize>,
    slots: &HashMap<String, usize>,
) -> Result<(usize, Vec<usize>), Status> {
    let index = |id: &str| {
        ids.get(id)
            .copied()
            .ok_or_else(|| Status::error("INVALID_CONSTRAINT", id))
    };
    let target = if matches!(c.kind, ConstraintKind::Path { .. }) {
        *slots
            .get(&c.target)
            .ok_or_else(|| Status::error("INVALID_PATH_SLOT", &c.target))?
    } else {
        index(&c.target)?
    };
    let bones = c
        .bones
        .iter()
        .map(|s| index(s))
        .collect::<Result<Vec<_>, _>>()?;
    if bones.is_empty()
        || c.setup.values().any(|v| !v.is_finite())
        || (matches!(c.kind, ConstraintKind::Ik { .. })
            && (bones.len() > 2 || (bones.len() == 2 && tree.parent(bones[1]) != Some(bones[0]))))
    {
        return Err(Status::error("INVALID_CONSTRAINT", &c.name));
    }
    if let ConstraintKind::Physics(cfg) = &c.kind {
        if !(cfg.reference_scale > 0. && cfg.limit >= 0. && cfg.fps > 0. && cfg.fps <= 1000.)
            || ![
                cfg.reference_scale,
                cfg.limit,
                cfg.fps,
                cfg.translation[0],
                cfg.translation[1],
                cfg.rotate,
                cfg.shear,
                cfg.scale,
            ]
            .iter()
            .all(|x| x.is_finite())
        {
            return Err(Status::error("INVALID_PHYSICS_CONSTRAINT", &c.name));
        }
    }
    Ok((target, bones))
}

/// Validate the ordered solver record before either authoring or playback binding.
/// The document separately checks ownership, port types and library references.
fn validate_rotation_step(c: &RigConstraint, rig: &Skeleton) -> Result<(), Status> {
    use std::collections::HashSet;
    let invalid = || Status::error("INVALID_FUNCTION_STEP", &c.id);
    let ConstraintKind::Function {
        inputs,
        outputs,
        after,
    } = &c.kind
    else {
        return Err(invalid());
    };
    if c.bones.is_empty()
        || c.bones.len() != outputs.len()
        || c.bones.len() > 4096
        || inputs.len() > 4096
        || !c.globals.is_empty()
        || !c.setup.is_empty()
        || c.legacy_spine_42
        || c.bones.iter().collect::<HashSet<_>>().len() != c.bones.len()
    {
        return Err(invalid());
    }
    if let Some(id) = after {
        if !rig
            .constraints
            .iter()
            .take_while(|s| s.id != c.id)
            .any(|s| &s.id == id)
        {
            return Err(Status::error(
                "INVALID_CONSTRAINT_ORDER",
                format!("{} must follow {id}", c.id),
            ));
        }
    }

    if outputs.iter().any(|o| !(0.0..=1.).contains(&o.weight)) {
        return Err(invalid());
    }
    Ok(())
}
