//! Local lattice sampling and geometry composition shared by authoring and playback.
use crate::{
    deformers::{warp_points, warp_points_in_place, PsmVec2, QuadMap},
    grid::{add_delta, clamp_blend, inherit_appearance, BlendSelection, Selection},
    shape::{Branch, ShapeColumns, WarpColumns},
    BoneWorld, GeometryNode, Inherit,
};
use zipzi_contract::{
    animation::SceneDelta,
    function::{Column, MixMode},
    model::*,
    skeleton::{Bone, BoneLocal},
};

/// Borrow the same columns from a Function or a transient authoring track.
#[derive(Clone, Copy)]
pub enum SceneSamples<'a> {
    Properties(ShapeColumns<'a>),
    Part(&'a [PartKeyform]),
}
impl<'a> From<&'a SceneTrack> for SceneSamples<'a> {
    fn from(track: &'a SceneTrack) -> Self {
        match track {
            SceneTrack::Properties(samples) => Self::Properties(samples.into()),
            SceneTrack::Part { keyforms, .. } => Self::Part(keyforms),
        }
    }
}
impl<'a> SceneSamples<'a> {
    pub fn is_empty(self) -> bool {
        match self {
            Self::Part(f) => f.is_empty(),
            Self::Properties(c) => !c.domain && c.ports.is_empty(),
        }
    }
    pub fn columns(self) -> Option<ShapeColumns<'a>> {
        match self {
            Self::Properties(c) => Some(c),
            Self::Part(_) => None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct TransformState {
    rows: i32,
    columns: i32,
    quad: bool,
    pub points: Vec<f32>,
    pub branch: Branch,
    /// A lattice carries the closest ancestor bone's scale across Warp edges.
    pub inherited_scale: f32,
}
impl TransformState {
    pub(crate) fn is_quad(&self) -> bool {
        self.quad
    }

    pub(crate) fn compose_quad(
        &self,
        t: &Transform,
        local: &[Vec2],
        mut cached: Option<&mut QuadMap>,
        output: &mut TransformState,
    ) -> Result<(), Status> {
        debug_assert!(self.quad);
        if let Some(map) = cached.as_deref_mut() {
            map.prepare(self.rows, self.columns, local);
        }
        output.points.resize(2 * local.len(), 0.);
        crate::deformers::map_quad_lattice(
            self.rows,
            self.columns,
            &self.points,
            local,
            cached.as_deref(),
            &mut output.points,
        );
        output.finish_lattice(t)
    }

    fn finish_lattice(&mut self, t: &Transform) -> Result<(), Status> {
        if !self.points.iter().fold(true, |ok, x| ok & x.is_finite()) {
            return Err(Status::error(
                "NON_FINITE",
                format!("{}.evaluated_points", t.id),
            ));
        }
        self.rows = t.warp.rows as i32;
        self.columns = t.warp.columns as i32;
        self.quad = t.warp.quad;
        Ok(())
    }

    pub(crate) fn append_mapped(&self, map: &QuadMap, out: &mut Vec<Vec2>) {
        debug_assert!(self.quad);
        map.append(self.rows, self.columns, &self.points, out);
    }

    pub fn apply(&self, points: &mut [Vec2]) {
        warp_points_in_place(self.rows, self.columns, self.quad, &self.points, points);
    }
    pub fn point(&self, p: PsmVec2) -> PsmVec2 {
        let mut output = [0.; 2];
        warp_points(
            self.rows,
            self.columns,
            self.quad,
            &self.points,
            &[p.x, p.y],
            &mut output,
            1,
        );
        PsmVec2::new(output[0], output[1])
    }
}

/// The parent has already been composed. Edges used purely for weighting
/// cannot pass a branch's appearance or visibility.
#[derive(Clone, Copy, Default)]
pub enum Space<'a> {
    #[default]
    Model,
    Bone(BoneWorld, Branch),
    Warp(&'a TransformState),
}
impl<'a> Space<'a> {
    #[inline]
    pub fn resolve(
        parent: Option<GeometryNode<usize>>,
        worlds: &[BoneWorld],
        branch: impl FnOnce(usize) -> Branch,
        warps: &'a [TransformState],
    ) -> Self {
        match parent {
            None => Self::Model,
            Some(GeometryNode::Bone(i)) => Self::Bone(worlds[i], branch(i)),
            Some(GeometryNode::Warp(i)) => Self::Warp(&warps[i]),
        }
    }
    #[inline]
    pub fn branch(self) -> Branch {
        match self {
            Self::Model => Branch::default(),
            Self::Bone(_, b) => b,
            Self::Warp(w) => w.branch,
        }
    }
    pub fn apply(self, points: &mut [Vec2]) {
        match self {
            Self::Model => {}
            Self::Bone(b, _) => b.apply_points(points),
            Self::Warp(w) => w.apply(points),
        }
    }
    /// Sample the direction at the live pivot on a lattice. For a matrix
    /// inheritance mode the tangent frame is the parent's affine basis.
    pub fn child(self, bone: &Bone, mut local: BoneLocal) -> Result<BoneWorld, Status> {
        let world = match self {
            Self::Warp(w) if bone.inherit == Inherit::Direction => {
                BoneWorld::under_warp(local, bone.base_angle, w.inherited_scale, |p| w.point(p))
            }
            Self::Warp(w) => {
                let basis = BoneWorld::under_warp(
                    BoneLocal {
                        x: local.x,
                        y: local.y,
                        ..Default::default()
                    },
                    0.,
                    w.inherited_scale,
                    |p| w.point(p),
                );
                local.x = 0.;
                local.y = 0.;
                local.rotation += bone.base_angle;
                crate::world(local, Some(basis), bone.inherit)
            }
            other => {
                let parent = if let Self::Bone(b, _) = other {
                    Some(b)
                } else {
                    None
                };
                if bone.inherit == Inherit::Direction {
                    crate::direction::direction_world(local, bone.base_angle, parent)
                } else {
                    local.rotation += bone.base_angle;
                    crate::world(local, parent, bone.inherit)
                }
            }
        };
        if !world
            .origin
            .into_iter()
            .chain(world.x_axis)
            .chain(world.y_axis)
            .all(|v| (v as f32).is_finite())
        {
            return Err(Status::error("INVALID_BONE_POSE", &bone.id));
        }
        Ok(world)
    }
}

#[derive(Default)]
pub struct WarpBindingPose {
    pub local: Vec<Vec2>,
    pub skinned: Vec<Vec2>,
    pub worlds: Vec<BoneWorld>,
}

/// Compute one Warp, retaining the scratch and result allocations across
/// frames. Even a hidden Warp can be the source of a queried bone pose.
#[allow(clippy::too_many_arguments)]
pub fn evaluate<'a>(
    t: &Transform,
    part_enabled: bool,
    parent: Space<'_>,
    skin: Option<crate::skinning::SkinPose<'_>>,
    local_capture: Option<&mut WarpBindingPose>,
    tables: impl Iterator<Item = (ShapeColumns<'a>, &'a Selection)>,
    changes: impl Iterator<Item = &'a SceneDelta>,
    deltas: impl Iterator<Item = (&'a DeltaKeyforms, usize)>,
    blend_selections: &[BlendSelection],
    points: &mut Vec<Vec2>,
    output: &mut TransformState,
) -> Result<(), Status> {
    let tables = tables.map(|(cols, s)| (cols.warp_columns(), s));
    let local = sample_local(t, tables, changes, deltas, blend_selections, points)?;
    output.inherit(local, part_enabled, parent);
    compose(t, parent, skin, local_capture, points, output)
}

/// Sample only in the Warp's own space. Neither visibility of the enclosing
/// part nor a change to the parent lattice affects these values.
pub(crate) fn sample_local<'a>(
    t: &Transform,
    tables: impl Iterator<Item = (WarpColumns<&'a Column>, &'a Selection)>,
    changes: impl Iterator<Item = &'a SceneDelta>,
    deltas: impl Iterator<Item = (&'a DeltaKeyforms, usize)>,
    blend_selections: &[BlendSelection],
    points: &mut Vec<Vec2>,
) -> Result<Branch, Status> {
    let mut enabled = t.enabled;
    let mut appearance = t.appearance;
    let mut sampled = false;
    for (columns, selection) in tables {
        enabled &= !columns.domain || selection.enabled;
        sampled |= columns.sample(selection, points, &mut appearance)?;
    }
    if !sampled {
        points.clone_from(&t.warp.points);
    }
    for change in changes {
        if !change.warp.is_empty() {
            if change.warp.len() != points.len() {
                return Err(Status::error("INCOMPATIBLE_WARP_LAYOUT", &t.id));
            }
            for (p, d) in points.iter_mut().zip(&change.warp) {
                p.x += d.x;
                p.y += d.y;
            }
        }
        for (channel, delta) in zipzi_contract::document::MeshAppearanceChannel::ALL
            .into_iter()
            .zip(change.appearance)
        {
            if delta != 0. {
                let value = channel.get(appearance);
                channel.set(&mut appearance, (value + delta).clamp(0., 1.));
            }
        }
    }
    let mut edited = false;
    for (rows, slot) in deltas {
        let DeltaKeyforms::Warp(forms) = rows else {
            return Err(Status::error("INVALID_BLEND_TARGET", &t.id));
        };
        edited = true;
        for &(i, w) in blend_selections[slot].as_slice() {
            let Some(f) = forms.get(i) else { continue };
            for (p, d) in points.iter_mut().zip(&f.points) {
                p.x = MixMode::Additive.apply(p.x, d.x, w);
                p.y = MixMode::Additive.apply(p.y, d.y, w);
            }
            add_delta(&mut appearance, f.opacity, f.multiply, f.screen, w);
        }
    }
    if edited {
        clamp_blend(&mut appearance);
    }
    Ok(Branch {
        appearance,
        enabled,
    })
}

impl TransformState {
    pub(crate) fn inherit(&mut self, mut local: Branch, part_enabled: bool, parent: Space<'_>) {
        let ancestor = parent.branch();
        local.enabled &= part_enabled && ancestor.enabled;
        if !matches!(parent, Space::Model) {
            inherit_appearance(&mut local.appearance, &ancestor.appearance);
        }
        self.branch = local;
        self.inherited_scale = match parent {
            Space::Model => 1.,
            Space::Bone(world, _) => world.uniform_scale(),
            Space::Warp(w) => w.inherited_scale,
        };
    }
}

pub(crate) fn compose(
    t: &Transform,
    parent: Space<'_>,
    skin: Option<crate::skinning::SkinPose<'_>>,
    mut local_capture: Option<&mut WarpBindingPose>,
    points: &mut Vec<Vec2>,
    output: &mut TransformState,
) -> Result<(), Status> {
    if let Some(out) = local_capture.as_mut() {
        out.local.clone_from(points);
    }
    if let Some(skin) = skin {
        skin.apply(points)?;
    }
    if let Some(out) = local_capture {
        out.skinned.clone_from(points);
    }
    parent.apply(points);
    output.points.resize(2 * points.len(), 0.);
    for (dst, p) in output.points.as_chunks_mut::<2>().0.iter_mut().zip(points) {
        *dst = [p.x, p.y];
    }
    output.finish_lattice(t)
}
