//! Parameter-driven, bone-independent geometry available before the skeletal solve.
use crate::{
    grid::Selection,
    transform::{evaluate, SceneSamples, TransformState},
};
use zipzi_contract::{
    model::{SpaceParentId, Status, Transform, Vec2},
    skeleton::{Bone, BoneLocal, SurfaceAnchor},
};

#[derive(Debug, Clone, Default)]
pub struct Surfaces(Vec<(usize, SurfaceAnchor)>);

impl Surfaces {
    pub fn prepare<'a>(
        bones: &[Bone],
        get: impl Fn(&str) -> Option<&'a Transform>,
    ) -> Result<Self, Status> {
        let mut roots = Self::default();
        for (slot, b) in bones.iter().enumerate() {
            if let Some(anchor) = &b.surface_anchor {
                if b.parent_id.is_some() || !anchor.point.iter().all(|v| v.is_finite()) {
                    return Err(Status::error("INVALID_SURFACE_ANCHOR", &b.id));
                }
                chain(anchor, &get)?;
                roots.0.push((slot, anchor.clone()));
            }
        }
        Ok(roots)
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Re-read setup geometry so edits to a lattice never leave a stale reference.
    pub fn apply<'a>(
        &self,
        locals: &mut [BoneLocal],
        get: impl Fn(&str) -> Option<&'a Transform>,
        sample: impl Fn(&str) -> Option<(SceneSamples<'a>, Selection)>,
    ) -> Result<(), Status> {
        for (slot, anchor) in &self.0 {
            let path = chain(anchor, &get)?;
            let mut points = Vec::new();
            let mut pose = |live: bool| -> Result<_, Status> {
                let mut parent = None;
                for t in path.iter().rev() {
                    let mut state = TransformState::default();
                    let binding = if live { sample(&t.id) } else { None };
                    evaluate(
                        t,
                        true,
                        parent.as_ref(),
                        None,
                        None,
                        None,
                        binding.as_ref().map(|(rows, _)| *rows),
                        binding.as_ref().map(|(_, s)| s),
                        std::iter::empty(),
                        std::iter::empty(),
                        &[],
                        true,
                        &mut points,
                        &mut state,
                    )
                    .into_result()?;
                    parent = Some(state);
                }
                let [x, y] = anchor.point;
                let h = if path[0].warp().is_some() { 0.001 } else { 1. };
                let mut samples = [Vec2::new(x, y), Vec2::new(x - h, y), Vec2::new(x + h, y)];
                parent.unwrap().apply(&mut samples);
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
                return Err(Status::error("INVALID_SURFACE_POSE", &anchor.transform_id));
            }
        }
        Ok(())
    }
}

fn direction([_, a, b]: [Vec2; 3]) -> Option<f32> {
    let (x, y) = (b.x - a.x, b.y - a.y);
    (x.hypot(y) > 1e-6).then(|| y.atan2(x))
}

fn chain<'a>(
    anchor: &SurfaceAnchor,
    get: &impl Fn(&str) -> Option<&'a Transform>,
) -> Result<Vec<&'a Transform>, Status> {
    let mut path = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut id = &anchor.transform_id;
    loop {
        let t = get(id).ok_or_else(|| Status::error("MISSING_ANCHOR_SURFACE", id))?;
        if !seen.insert(&t.id)
            || t.warp_skinning.is_some()
            || matches!(t.parent_id, Some(SpaceParentId::Bone(_)))
        {
            return Err(Status::error("DEPENDENT_ANCHOR_SURFACE", id));
        }
        path.push(t);
        if let Some(SpaceParentId::Transform(parent)) = &t.parent_id {
            id = parent;
        } else {
            break;
        }
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zipzi_contract::model::{TransformData, WarpKeyform, WarpTransform};

    #[test]
    fn collapsed_tangent_retains_local_angle_and_bone_parent_is_rejected() {
        let mut t = Transform {
            id: "warp".into(),
            data: TransformData::Warp(WarpTransform {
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
            }),
            ..Default::default()
        };
        let a = SurfaceAnchor {
            transform_id: t.id.clone(),
            point: [0.5, 0.5],
            orient: true,
        };
        let roots = Surfaces(vec![(0, a.clone())]);
        let keys = [WarpKeyform {
            positions: vec![Vec2::new(3., 4.); 4],
            ..Default::default()
        }];
        let mut locals = [BoneLocal {
            rotation: 17.,
            ..Default::default()
        }];
        roots
            .apply(
                &mut locals,
                |_| Some(&t),
                |_| {
                    Some((
                        SceneSamples::Warp(&keys),
                        Selection {
                            indices: vec![0],
                            weights: vec![1.],
                            enabled: true,
                        },
                    ))
                },
            )
            .unwrap();
        assert_eq!(
            (locals[0].x, locals[0].y, locals[0].rotation),
            (2.5, 3.5, 17.)
        );
        t.parent_id = Some(SpaceParentId::Bone("driver".into()));
        assert!(chain(&a, &|_| Some(&t)).is_err());
        t.parent_id = Some(SpaceParentId::Transform(t.id.clone()));
        assert!(chain(&a, &|_| Some(&t)).is_err());
    }
}
