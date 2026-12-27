//! Surface anchors sample only independent setup and parameter chains.
//! No constraint outputs, direct animation, BlendShapes or skinned geometry
//! are available to this pass before FK.
use crate::{
    grid::Selection,
    shape::{Branch, ShapeColumns},
    transform::{evaluate, Space, TransformState},
};
use std::collections::{HashMap, HashSet};
use zipzi_contract::{
    model::{SpaceParentId, Status, Transform, Vec2},
    skeleton::{BoneLocal, Skeleton, SurfaceAnchor},
};
#[derive(Debug, Clone)]
enum Source {
    Bone(usize),
    Warp(String),
}
#[derive(Debug, Clone)]
struct Driver {
    slot: usize,
    anchor: SurfaceAnchor,
    path: Vec<Source>,
}
#[derive(Debug, Clone, Default)]
pub struct Surfaces(Vec<Driver>);

impl Surfaces {
    pub fn prepare<'a>(
        rig: &Skeleton,
        get: impl Fn(&str) -> Option<&'a Transform>,
    ) -> Result<Self, Status> {
        if !rig.bones.iter().any(|b| b.surface_anchor.is_some()) {
            return Ok(Self::default());
        }
        let bones: HashMap<_, _> = rig
            .bones
            .iter()
            .enumerate()
            .map(|(i, b)| (b.id.as_str(), i))
            .collect();
        let solved: HashSet<_> = rig
            .constraints
            .iter()
            .flat_map(|c| c.bones.iter().map(String::as_str))
            .collect();
        let mut roots = Self::default();
        let mut remaining = zipzi_contract::binary_wire::MAX_ELEMENTS;
        for (slot, b) in rig.bones.iter().enumerate() {
            let Some(anchor) = &b.surface_anchor else {
                continue;
            };
            if b.parent_id.is_some() || !anchor.point.iter().all(|v| v.is_finite()) {
                return Err(Status::error("INVALID_SURFACE_ANCHOR", &b.id));
            }
            let mut path = Vec::new();
            let mut seen = HashSet::new();
            let mut chain = vec![b.id.as_str()];
            let mut id = Some(&anchor.source);
            while let Some(source) = id {
                remaining = remaining
                    .checked_sub(1)
                    .ok_or_else(|| Status::error("GEOMETRY_BUDGET", &b.id))?;
                chain.push(source.as_str());
                let dependent = || Status::error("DEPENDENT_ANCHOR_SURFACE", chain.join(" -> "));
                let missing = || Status::error("MISSING_ANCHOR_SURFACE", chain.join(" -> "));
                if !seen.insert(source) {
                    return Err(dependent());
                }
                id = match source {
                    SpaceParentId::Warp(id) => {
                        let t = get(id).ok_or_else(missing)?;
                        if t.warp_skinning.is_some() {
                            return Err(dependent());
                        }
                        path.push(Source::Warp(id.clone()));
                        t.parent_id.as_ref()
                    }
                    SpaceParentId::Bone(id) => {
                        let &i = bones.get(id.as_str()).ok_or_else(missing)?;
                        let node = &rig.bones[i];
                        if i == slot
                            || node.surface_anchor.is_some()
                            || node.motion_space.is_some()
                            || solved.contains(id.as_str())
                        {
                            return Err(dependent());
                        }
                        path.push(Source::Bone(i));
                        node.parent_id.as_ref()
                    }
                };
            }
            path.reverse();
            roots.0.push(Driver {
                slot,
                anchor: anchor.clone(),
                path,
            });
        }
        Ok(roots)
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Re-read setup geometry so edits to a lattice never leave a stale reference.
    pub fn apply<'a, I>(
        &self,
        rig: &Skeleton,
        locals: &mut [BoneLocal],
        get: impl Fn(&str) -> Option<&'a Transform>,
        sample: impl Fn(&str) -> I,
    ) -> Result<(), Status>
    where
        I: IntoIterator<Item = (ShapeColumns<'a>, &'a Selection)>,
    {
        for Driver { slot, anchor, path } in &self.0 {
            let mut points = Vec::new();
            let mut pose = |live: bool| -> Result<_, Status> {
                let mut parent = Space::Model;
                let mut lattice = TransformState::default();
                let mut scratch = TransformState::default();
                for source in path {
                    parent = match source {
                        Source::Bone(i) => {
                            let bone = &rig.bones[*i];
                            let mut local = bone.setup;
                            if live {
                                for (columns, selection) in sample(&bone.id) {
                                    columns.sample_bone(selection, &mut local)?;
                                }
                            }
                            let world = parent.child(bone, local)?;
                            Space::Bone(
                                world,
                                Branch {
                                    scale: world.uniform_scale(),
                                    ..Default::default()
                                },
                            )
                        }
                        Source::Warp(id) => {
                            let t = get(id)
                                .ok_or_else(|| Status::error("MISSING_ANCHOR_SURFACE", id))?;
                            evaluate(
                                t,
                                true,
                                parent,
                                None,
                                None,
                                live.then(|| sample(id)).into_iter().flatten(),
                                std::iter::empty(),
                                std::iter::empty(),
                                &[],
                                &mut points,
                                &mut scratch,
                            )?;
                            std::mem::swap(&mut lattice, &mut scratch);
                            Space::Warp(&lattice)
                        }
                    };
                }
                let [x, y] = anchor.point;
                let h = if matches!(anchor.source, SpaceParentId::Warp(_)) {
                    0.001
                } else {
                    1.
                };
                let mut samples = [Vec2::new(x, y), Vec2::new(x - h, y), Vec2::new(x + h, y)];
                parent.apply(&mut samples);
                Ok(samples)
            };
            let rest = pose(false)?;
            let live = pose(true)?;
            let local = &mut locals[*slot];
            local.x += f64::from(live[0].x - rest[0].x);
            local.y += f64::from(live[0].y - rest[0].y);
            if anchor.orient {
                if let (Some(a), Some(b)) = (direction(rest), direction(live)) {
                    let angle = b - a;
                    local.rotation += angle.sin().atan2(angle.cos()).to_degrees();
                }
            }
            if !local.is_finite() {
                return Err(Status::error(
                    "INVALID_SURFACE_POSE",
                    anchor.source.as_str(),
                ));
            }
        }
        Ok(())
    }
}
fn direction([_, a, b]: [Vec2; 3]) -> Option<f32> {
    let (x, y) = (b.x - a.x, b.y - a.y);
    (x.hypot(y) > 1e-6).then(|| y.atan2(x))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zipzi_contract::{
        function::{ShapeSamples, WarpShape},
        model::WarpTransform,
        skeleton::{Bone, BoneChannel},
    };
    #[test]
    fn independent_mixed_chain_rejects_feedback_and_retains_angle_on_collapse() {
        let mut t = Transform {
            id: "warp".into(),
            warp: WarpTransform {
                rows: 1,
                columns: 1,
                quad: true,
                bezier: None,
                points: vec![
                    Vec2::new(0., 0.),
                    Vec2::new(1., 0.),
                    Vec2::new(0., 1.),
                    Vec2::new(1., 1.),
                ],
            },
            ..Default::default()
        };
        let mut rig = Skeleton::default();
        rig.bones.push(Bone {
            id: "driver".into(),
            surface_anchor: Some(SurfaceAnchor {
                source: SpaceParentId::Warp(t.id.clone()),
                point: [0.5, 0.5],
                orient: true,
            }),
            ..Default::default()
        });
        let samples = ShapeSamples::warp(
            t.id.clone(),
            1,
            1,
            [(
                WarpShape {
                    positions: vec![Vec2::new(3., 4.); 4],
                    bezier: None,
                },
                Default::default(),
            )],
        );
        let mut locals = [BoneLocal {
            rotation: 17.,
            ..Default::default()
        }];
        let sel = Selection {
            indices: vec![0],
            weights: vec![1.],
            enabled: true,
        };
        Surfaces::prepare(&rig, |_| Some(&t))
            .unwrap()
            .apply(
                &rig,
                &mut locals,
                |_| Some(&t),
                |_| Some((ShapeColumns::from(&samples), &sel)),
            )
            .unwrap();
        assert_eq!(
            (locals[0].x, locals[0].y, locals[0].rotation),
            (2.5, 3.5, 17.)
        );
        t.parent_id = SpaceParentId::bone("driver");
        assert!(Surfaces::prepare(&rig, |_| Some(&t)).is_err());
        t.parent_id = SpaceParentId::warp(t.id.clone());
        assert!(Surfaces::prepare(&rig, |_| Some(&t)).is_err());
        t.parent_id = None;
        rig.bones.push(Bone {
            id: "source".into(),
            parent_id: SpaceParentId::warp(t.id.clone()),
            ..Default::default()
        });
        rig.bones[0].surface_anchor.as_mut().unwrap().source = SpaceParentId::Bone("source".into());
        let moves = ShapeSamples::bone(
            "source".into(),
            false,
            &[BoneChannel::X],
            &[BoneLocal {
                x: 0.25,
                ..Default::default()
            }],
        );
        Surfaces::prepare(&rig, |_| Some(&t))
            .unwrap()
            .apply(
                &rig,
                &mut locals,
                |_| Some(&t),
                |id| (id == "source").then_some((ShapeColumns::from(&moves), &sel)),
            )
            .unwrap();
        assert!((locals[0].x - 2.75).abs() < 1e-6);
    }
}
