//! Stateless skeletal math shared by Core and standalone playback.
//! Workspaces, animation clocks and resources belong to the caller.
#![forbid(unsafe_code)]
use std::collections::HashMap;
use zipzi_contract::{
    model::{Status, Vec2, VertexId},
    skeleton::*,
};
mod authoring;
pub use authoring::BoneRotationBasis;
pub mod composite;
pub mod constraints;
pub mod curve;
pub mod deformation;
pub mod deformers;
mod direction;
pub mod executor;
pub mod function;
pub mod grid;
pub mod hierarchy;
pub use hierarchy::{GeometryNode, GeometryOrder};
pub mod keyforms;
pub mod mixing;
pub mod model;
pub mod physics;
pub mod polygon_clip;
pub mod range_events;
pub mod scalar;
pub mod shape;
pub mod skin;
pub mod skinning;
pub mod surface;
pub mod time;
pub mod transform;
pub use skinning::skin_vertex;

/// Choose the two-bone IK bend from the authored pose, accounting for reflection.
pub fn ik_bend_positive(
    shoulder: [f64; 2],
    elbow: [f64; 2],
    wrist: [f64; 2],
    parent: Option<BoneWorld>,
) -> bool {
    let cross = (elbow[0] - shoulder[0]) * (wrist[1] - elbow[1])
        - (elbow[1] - shoulder[1]) * (wrist[0] - elbow[0]);
    let mirrored = parent
        .is_some_and(|basis| basis.x_axis[0] * basis.y_axis[1] < basis.x_axis[1] * basis.y_axis[0]);
    let oriented = if mirrored { -cross } else { cross };
    oriented >= -1e-8
}

/// A column-vector affine transform. Model point = origin + x_axis * x + y_axis * y.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct BoneWorld {
    /// Signed scale passed through direction-inheriting chains and Warp lattices.
    #[serde(skip)]
    pub direction_scale: Option<f32>,
    pub origin: [f64; 2],
    pub x_axis: [f64; 2],
    pub y_axis: [f64; 2],
}

impl BoneWorld {
    pub fn skin_reference([x, y, a, b, c, d]: [f64; 6]) -> Self {
        Self {
            direction_scale: None,
            origin: [x, y],
            x_axis: [a, b],
            y_axis: [c, d],
        }
    }

    pub fn validate_skin_reference(frame: [f64; 6], id: &str) -> Result<(), Status> {
        let [_, _, a, b, c, d] = frame;
        let scale = a.abs().max(b.abs()).max(c.abs()).max(d.abs());
        let det = a * d - b * c;
        if frame
            .iter()
            .any(|v| !v.is_finite() || v.abs() > f32::MAX as f64)
            || det.abs() <= scale * scale * f32::EPSILON as f64
        {
            return Err(Status::error("SINGULAR_SKIN_REFERENCE", id));
        }
        Ok(())
    }

    pub fn point(&self, local: [f64; 2]) -> [f64; 2] {
        let d = self.vector(local);
        [self.origin[0] + d[0], self.origin[1] + d[1]]
    }

    /// Resolve a model-space point to bone-local coordinates when the basis is invertible.
    pub fn inverse_point(&self, point: [f64; 2]) -> Option<[f64; 2]> {
        self.inverse_vector([point[0] - self.origin[0], point[1] - self.origin[1]])
    }

    /// Resolve a model-space displacement without applying translation.
    pub fn inverse_vector(&self, [x, y]: [f64; 2]) -> Option<[f64; 2]> {
        let [a, c] = self.x_axis;
        let [b, d] = self.y_axis;
        let det = a * d - b * c;
        if !det.is_finite() || det == 0. {
            return None;
        }
        let local = [(d * x - b * y) / det, (a * y - c * x) / det];
        local.iter().all(|v| v.is_finite()).then_some(local)
    }

    pub fn apply_points(&self, points: &mut [crate::Vec2]) {
        for p in points {
            *p = self.geometry_point(*p);
        }
    }

    /// Transform a bone-local displacement without applying translation.
    pub fn vector(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        [
            self.x_axis[0] * x + self.y_axis[0] * y,
            self.x_axis[1] * x + self.y_axis[1] * y,
        ]
    }
}

fn unit(degrees: f64) -> [f64; 2] {
    let (s, c) = degrees.to_radians().sin_cos();
    [c, s]
}

pub fn scaled([x, y]: [f64; 2], factor: f64) -> [f64; 2] {
    [x * factor, y * factor]
}

#[inline]
fn world(local: BoneLocal, parent: Option<BoneWorld>, inherit: Inherit) -> BoneWorld {
    if inherit == Inherit::Direction {
        return direction::direction_world(local, 0., parent);
    }
    let mut rotation = f64::from(local.rotation);
    let position = [local.x, local.y];
    let origin = parent.map_or(position, |p| p.point(position));
    let basis = parent.and_then(|mut p| {
        let [a, c] = p.x_axis;
        let [b, d] = p.y_axis;
        let det = a * d - b * c;
        match inherit {
            Inherit::OnlyTranslation | Inherit::Direction => return None,
            Inherit::Normal => {}
            Inherit::NoRotationOrReflection => {
                // Remove the orientation of the parent's X axis and the sign of its area.
                // The perpendicular stretch is its parallelogram height, area / base.
                let length_sq = a * a + c * c;
                if length_sq > 1e-10 {
                    p.y_axis = scaled([-c, a], det.abs() / length_sq);
                    rotation -= c.atan2(a).to_degrees();
                } else {
                    p.x_axis = [0., 0.];
                    p.y_axis = [-b, d];
                    rotation -= 90. - d.atan2(b).to_degrees();
                }
            }
            Inherit::NoScale | Inherit::NoScaleOrReflection => {
                let direction = p.vector(unit(rotation));
                let length = direction[0].hypot(direction[1]);
                let x = if length > 0. {
                    [direction[0] / length, direction[1] / length]
                } else {
                    [0., 0.]
                };
                let sign = if inherit == Inherit::NoScale && det < 0. {
                    -1.
                } else {
                    1.
                };
                p.x_axis = x;
                p.y_axis = scaled([-x[1], x[0]], sign);
                rotation = 0.;
            }
        }
        Some(p)
    });
    let axis = |angle, scale: f32| {
        let direction = scaled(unit(angle), f64::from(scale));
        basis.map_or(direction, |p| p.vector(direction))
    };
    BoneWorld {
        origin,
        x_axis: axis(
            rotation + f64::from(local.shear_x),
            if local.reflect_x {
                -local.scale_x
            } else {
                local.scale_x
            },
        ),
        y_axis: axis(
            rotation + 90. + f64::from(local.shear_y),
            if local.reflect_y {
                -local.scale_y
            } else {
                local.scale_y
            },
        ),
        direction_scale: None,
    }
}

/// Parent indices and FK traversal compiled once from stable IDs.
#[derive(Clone, Debug)]
pub struct BoneTree {
    geometry: std::sync::Arc<GeometryOrder>,
    parents: Vec<Option<usize>>,
    skin_steps: Vec<(usize, Option<BoneWorld>)>,
    subtrees: Vec<std::ops::Range<usize>>,
    inherit: Vec<Inherit>,
    base_angles: Vec<f32>,
    setup: Vec<BoneLocal>,
    setup_axes: Vec<[[f64; 2]; 2]>,
}

impl BoneTree {
    pub fn prepare(bones: &[Bone]) -> Result<Self, Status> {
        Self::prepare_mixed(bones, std::iter::empty())
    }
    pub fn prepare_mixed<'a>(
        bones: &'a [Bone],
        warps: impl ExactSizeIterator<Item = &'a zipzi_contract::model::Transform>,
    ) -> Result<Self, Status> {
        if let Some(bone) = bones
            .iter()
            .find(|b| !zipzi_contract::document::valid_uuid(&b.id))
        {
            return Err(Status::error("INVALID_BONE_ID", &bone.id));
        }
        Self::from_geometry(bones, GeometryOrder::from_model(bones.iter(), warps)?)
    }
    #[cfg(test)]
    fn runtime(bones: &[Bone]) -> Result<Self, Status> {
        Self::from_geometry(
            bones,
            GeometryOrder::from_model(bones.iter(), std::iter::empty())?,
        )
    }

    fn from_geometry(bones: &[Bone], geometry: GeometryOrder) -> Result<Self, Status> {
        let mut parents = Vec::with_capacity(bones.len());
        for (i, bone) in bones.iter().enumerate() {
            if !bone.valid_setup() {
                return Err(Status::error("INVALID_BONE_SETUP", &bone.id));
            }
            parents.push(match geometry.parent(GeometryNode::Bone(i)) {
                Some(GeometryNode::Bone(p)) => Some(p),
                _ => None,
            });
        }
        let traversal = geometry.early();
        let mut sizes = vec![1; bones.len()];
        for &i in traversal.iter().rev() {
            if let Some(p) = parents[i] {
                sizes[p] += sizes[i];
            }
        }
        let mut subtrees = vec![0..0; bones.len()];
        for (start, &i) in traversal.iter().enumerate() {
            subtrees[i] = start + 1..start + sizes[i];
        }
        let mut skin_steps = Vec::new();
        let mut end = 0;
        for (pos, &i) in traversal.iter().enumerate() {
            let bone = &bones[i];
            let neutral = if let Some(space) = &bone.motion_space {
                if pos < end || parents[i].is_none() {
                    return Err(Status::error("INVALID_MOTION_SPACE", &bone.id));
                }
                BoneWorld::validate_skin_reference(space.neutral, &bone.id)?;
                end = subtrees[i].end;
                Some(BoneWorld::skin_reference(space.neutral))
            } else {
                None
            };
            if pos < end {
                if bone.inherit != Inherit::Normal {
                    return Err(Status::error("INVALID_MOTION_SPACE_INHERIT", &bone.id));
                }
                skin_steps.push((i, neutral));
            }
        }
        Ok(Self {
            skin_steps,
            geometry: std::sync::Arc::new(geometry),
            subtrees,
            parents,
            base_angles: bones.iter().map(|b| b.base_angle).collect(),
            inherit: bones.iter().map(|b| b.inherit).collect(),
            setup: bones.iter().map(|b| b.setup).collect(),
            setup_axes: bones
                .iter()
                .map(|b| Self::local_axes(b.setup, b.base_angle))
                .collect(),
        })
    }

    pub fn indices(&self) -> &std::sync::Arc<HashMap<String, usize>> {
        self.geometry.bone_indices()
    }

    pub fn shared_geometry(&self) -> std::sync::Arc<GeometryOrder> {
        self.geometry.clone()
    }
    pub fn geometry(&self) -> &GeometryOrder {
        &self.geometry
    }

    pub fn has_motion_spaces(&self) -> bool {
        !self.skin_steps.is_empty()
    }

    /// Recompose only the selected subtrees. Never feed this palette back into simulation.
    pub fn skin_worlds<'a>(
        &self,
        worlds: &'a [BoneWorld],
        locals: &[BoneLocal],
        out: &'a mut Vec<BoneWorld>,
    ) -> &'a [BoneWorld] {
        if self.skin_steps.is_empty() {
            return worlds;
        }
        out.clear();
        out.extend_from_slice(worlds);
        for &(i, neutral) in &self.skin_steps {
            if let Some(frame) = neutral {
                let parent = self.parents[i].unwrap();
                let saved = out[parent];
                out[parent] = frame;
                out[i] = self.world_for_local(i, locals[i], out);
                out[parent] = saved;
            } else {
                out[i] = self.world_for_local(i, locals[i], out);
            }
        }
        out
    }
    pub fn parent(&self, bone: usize) -> Option<usize> {
        self.parents[bone]
    }

    pub fn inheritance(&self, bone: usize) -> Inherit {
        self.inherit[bone]
    }

    // Keep trigonometry and nonstandard inheritance out of the common
    // setup-basis loop. Both animation and preview call world_for_local.
    #[inline(never)]
    fn local_axes(mut local: BoneLocal, base: f32) -> [[f64; 2]; 2] {
        local.rotation += base;
        let w = world(local, None, Inherit::Normal);
        [w.x_axis, w.y_axis]
    }

    pub fn set_setup(&mut self, index: usize, local: BoneLocal) {
        self.setup[index] = local;
        self.setup_axes[index] = Self::local_axes(local, self.base_angles[index]);
    }

    /// Author-order input for evaluating an unanimated pose or copying to an animation workspace.
    pub fn setup(&self) -> &[BoneLocal] {
        &self.setup
    }

    /// Parent-first depth-first traversal, visiting siblings in author order.
    pub fn preorder(&self) -> &[usize] {
        self.geometry.early()
    }

    /// Evaluate a single local transform against its already evaluated parent.
    #[inline]
    pub fn world_for_local(
        &self,
        index: usize,
        local: BoneLocal,
        worlds: &[BoneWorld],
    ) -> BoneWorld {
        self.compose(index, local, self.parents[index].map(|p| &worlds[p]))
    }
    #[inline(always)]
    fn compose(&self, index: usize, local: BoneLocal, parent: Option<&BoneWorld>) -> BoneWorld {
        let inherit = self.inherit[index];
        if inherit != Inherit::Normal {
            return self.inherited_world(index, local, parent.copied(), inherit);
        }
        // Position and appearance changes leave the setup basis intact.
        let setup = &self.setup[index];
        let same = (local.reflect_x == setup.reflect_x)
            & (local.reflect_y == setup.reflect_y)
            & (local.rotation == setup.rotation)
            & (local.shear_x == setup.shear_x)
            & (local.shear_y == setup.shear_y)
            & (local.scale_x == setup.scale_x)
            & (local.scale_y == setup.scale_y);
        let [x, y] = if same {
            self.setup_axes[index]
        } else {
            Self::local_axes(local, self.base_angles[index])
        };
        let p = [local.x, local.y];
        BoneWorld {
            origin: parent.map_or(p, |m| m.point(p)),
            x_axis: parent.map_or(x, |m| m.vector(x)),
            y_axis: parent.map_or(y, |m| m.vector(y)),
            direction_scale: None,
        }
    }

    #[inline(never)]
    fn inherited_world(
        &self,
        index: usize,
        local: BoneLocal,
        parent: Option<BoneWorld>,
        inherit: Inherit,
    ) -> BoneWorld {
        let base = self.base_angles[index];
        if inherit == Inherit::Direction {
            return direction::direction_world(local, base, parent);
        }
        world(
            BoneLocal {
                rotation: base + local.rotation,
                ..local
            },
            parent,
            inherit,
        )
    }

    /// Returns author-order matrices. All temporary pose data belongs to this call.
    pub fn evaluate(&self, locals: &[BoneLocal]) -> Result<Vec<BoneWorld>, Status> {
        let mut worlds = Vec::new();
        self.evaluate_into(locals, &mut worlds)?;
        Ok(worlds)
    }

    pub fn evaluate_into(
        &self,
        locals: &[BoneLocal],
        worlds: &mut Vec<BoneWorld>,
    ) -> Result<(), Status> {
        if locals.len() != self.parents.len() {
            return Err(Status::error(
                "INVALID_BONE_POSE",
                "Expected one local pose per bone",
            ));
        }
        worlds.resize(
            locals.len(),
            BoneWorld {
                origin: [0.; 2],
                x_axis: [1., 0.],
                y_axis: [0., 1.],
                direction_scale: None,
            },
        );
        // Depth-first order usually visits a child immediately after its parent.
        // Forward the computed basis in this loop, without loading it back
        // from the author-order output. Siblings and roots use indexed FK.
        let mut previous: Option<(usize, BoneWorld)> = None;
        for &i in self.preorder() {
            if !locals[i].is_finite() {
                return Err(Status::error(
                    "INVALID_BONE_POSE",
                    format!("bone index {i}"),
                ));
            }
            let pose = match &previous {
                Some((prev, w))
                    if self.parents[i] == Some(*prev) && self.inherit[i] == Inherit::Normal =>
                {
                    self.compose(i, locals[i], Some(w))
                }
                _ => self.world_for_local(i, locals[i], worlds),
            };
            previous = Some((i, pose));
            if !(pose.origin[0].is_finite()
                & pose.origin[1].is_finite()
                & pose.x_axis[0].is_finite()
                & pose.x_axis[1].is_finite()
                & pose.y_axis[0].is_finite()
                & pose.y_axis[1].is_finite())
            {
                return Err(Status::error(
                    "INVALID_BONE_POSE",
                    format!("Non-finite world transform at bone index {i}"),
                ));
            }
            worlds[i] = pose;
        }
        Ok(())
    }
}

pub mod geometry;

pub mod motion;
pub mod motion_controls;
pub mod parameters;
pub mod particles;
pub mod slider;

#[test]
fn motion_space_isolates_chain_without_modifying_physical_or_sibling_worlds() {
    let make = |id: &str, parent: Option<&str>| Bone {
        id: id.into(),
        name: id.into(),
        parent_id: parent.map(|id| zipzi_contract::model::SpaceParentId::Bone(id.to_owned())),
        setup: BoneLocal {
            x: 2.,
            ..Default::default()
        },
        length: 2.,
        inherit: Inherit::Normal,
        surface_anchor: None,
        motion_space: None,
        ..Default::default()
    };
    let mut bones = [
        make("a", None),
        make("b", Some("a")),
        make("c", Some("b")),
        make("d", Some("a")),
    ];
    let boundary = Some(
        MotionSpace {
            neutral: [10., 0., -1., 0., 0., 1.],
        }
        .into(),
    );
    bones[1].motion_space = boundary.clone();
    let tree = BoneTree::runtime(&bones).unwrap();
    let mut locals = tree.setup().to_vec();
    locals[0].x = 100.;
    locals[1].x = 5.;
    let live = tree.evaluate(&locals).unwrap();
    let mut buf = Vec::new();
    let skin = tree.skin_worlds(&live, &locals, &mut buf);
    assert_eq!(live[2].origin[0], 107.);
    assert_eq!(skin[2].origin[0], 3.);
    assert_eq!(skin[3], live[3]);
    bones[2].motion_space = boundary;
    assert!(BoneTree::runtime(&bones).is_err());
    bones[2].motion_space = None;
    std::sync::Arc::make_mut(bones[1].motion_space.as_mut().unwrap()).neutral = [0.; 6];
    assert!(BoneTree::runtime(&bones).is_err());
}

#[test]
fn cached_and_changed_normal_bases_match_local_composition() {
    let root = Bone {
        id: "root".into(),
        setup: BoneLocal {
            rotation: 21.,
            scale_x: -1.2,
            shear_x: 2.,
            ..Default::default()
        },
        ..Default::default()
    };
    let child = Bone {
        id: "child".into(),
        parent_id: Some(zipzi_contract::model::SpaceParentId::Bone(root.id.clone())),
        base_angle: 11.,
        setup: BoneLocal {
            x: 2.5,
            y: -1.125,
            rotation: 339.,
            shear_y: -5.,
            reflect_x: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let tree = BoneTree::runtime(&[child, root]).unwrap();
    let mut locals = tree.setup().to_vec();
    let original = locals[0];
    let mut out = vec![];
    for next in [
        original,
        BoneLocal { x: 0.5, ..original },
        BoneLocal {
            rotation: -721.,
            ..original
        },
        BoneLocal {
            reflect_x: false,
            ..original
        },
        BoneLocal {
            reflect_y: true,
            ..original
        },
        BoneLocal {
            scale_x: 0.,
            ..original
        },
        BoneLocal {
            scale_y: -0.5,
            ..original
        },
        BoneLocal {
            shear_x: 20.,
            ..original
        },
        BoneLocal {
            shear_y: 0.,
            ..original
        },
    ] {
        locals[0] = next;
        tree.evaluate_into(&locals, &mut out).unwrap();
        let parent = world(locals[1], None, Inherit::Normal);
        let expected = world(
            BoneLocal {
                rotation: 11. + next.rotation,
                ..next
            },
            Some(parent),
            Inherit::Normal,
        );
        assert_eq!(out, [expected, parent]);
    }
    for axis in 0..7 {
        locals[0] = original;
        let a = &mut locals[0].appearance;
        *std::iter::once(&mut a.opacity)
            .chain(&mut a.multiply)
            .chain(&mut a.screen)
            .nth(axis)
            .unwrap() = f32::NAN;
        assert_eq!(
            tree.evaluate_into(&locals, &mut out).unwrap_err().code,
            "INVALID_BONE_POSE"
        );
    }
}

#[test]
fn consecutive_parent_forwarding_agrees_with_indexed_fk_in_forests() {
    use zipzi_contract::model::SpaceParentId;
    let link = |name: &str, parent: Option<&str>, inherit| Bone {
        id: name.into(),
        parent_id: parent.map(|p| SpaceParentId::Bone(p.into())),
        inherit,
        base_angle: 5.,
        setup: BoneLocal {
            x: 1.25,
            y: -2.5,
            rotation: 23.,
            scale_x: -1.25,
            scale_y: -1.25,
            ..Default::default()
        },
        ..Default::default()
    };
    let tree = BoneTree::runtime(&[
        link("left", Some("root"), Inherit::Normal),
        link("tip", Some("left"), Inherit::Normal),
        link("root", None, Inherit::Direction),
        link("sibling", Some("root"), Inherit::Normal),
        link("joint", Some("sibling"), Inherit::Direction),
        link("leaf", Some("joint"), Inherit::Normal),
        link("other", None, Inherit::Normal),
        link("rot", Some("other"), Inherit::NoScale),
    ])
    .unwrap();
    let mut locals = tree.setup().to_vec();
    let mut out = Vec::new();
    for i in 0..20 {
        locals[2].rotation = i as f32 * 57.;
        locals[0].reflect_y = i % 2 == 1;
        locals[5].shear_x = -(i as f32);
        tree.evaluate_into(&locals, &mut out).unwrap();
        let mut indexed = vec![BoneWorld::skin_reference([0.; 6]); locals.len()];
        for &slot in tree.preorder() {
            indexed[slot] = tree.world_for_local(slot, locals[slot], &indexed);
        }
        assert_eq!(out, indexed);
    }
}
