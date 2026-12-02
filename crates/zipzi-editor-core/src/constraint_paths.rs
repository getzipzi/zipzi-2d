//! Displayed paths share the solver's active slot member and posed control vertices.
use crate::{CanvasFrame, ModelPoint, OverlaySnapshot, ViewportPoint, ViewportTransform};
use std::sync::OnceLock;
use zipzi_core::skeleton::{BoneWorld, EvaluatedPath};

#[derive(Debug, Clone)]
pub struct CanvasPath {
    pub(crate) constraint: Option<String>,
    pub slot: String,
    pub member: String,
    pub points: Vec<[f64; 2]>,
    closed: bool,
    speed: bool,
    lengths: Vec<f32>,
    curve: OnceLock<Option<EvaluatedPath>>,
    samples: OnceLock<Vec<([f64; 2], f64)>>,
}
fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
pub fn viewport(t: ViewportTransform, p: [f64; 2]) -> ViewportPoint {
    t.to_viewport(ModelPoint {
        x: p[0] as f32,
        y: p[1] as f32,
    })
}
impl CanvasPath {
    pub(crate) fn new(
        constraint: Option<String>,
        slot: String,
        member: String,
        points: Vec<[f64; 2]>,
        closed: bool,
        speed: bool,
        lengths: &[f32],
    ) -> Self {
        Self {
            constraint,
            slot,
            member,
            points,
            closed,
            speed,
            lengths: lengths.into(),
            curve: Default::default(),
            samples: Default::default(),
        }
    }
    fn curve(&self) -> Option<&EvaluatedPath> {
        self.curve
            .get_or_init(|| {
                EvaluatedPath::new(&self.points, self.closed, self.speed, &self.lengths)
            })
            .as_ref()
    }
    fn samples(&self) -> &[([f64; 2], f64)] {
        self.samples.get_or_init(|| {
            let Some(curve) = self.curve() else {
                return vec![];
            };
            let mut samples = vec![(curve.sample(0.).0, 0.)];
            let mut start = 0.;
            for &end in curve.curve_ends() {
                for i in 1..=32 {
                    let distance = start + (end - start) * f64::from(i) / 32.;
                    samples.push((curve.sample(distance).0, distance));
                }
                start = end;
            }
            samples
        })
    }
    pub fn draw(&self, t: ViewportTransform, o: &mut OverlaySnapshot) {
        o.accent_lines.extend(
            self.samples()
                .windows(2)
                .map(|p| (viewport(t, p[0].0), viewport(t, p[1].0))),
        );
    }
    pub fn nearest(&self, p: [f64; 2]) -> (f64, f64) {
        let mut best = (f64::INFINITY, 0.);
        for pair in self.samples().windows(2) {
            let [(a, s), (b, e)] = [pair[0], pair[1]];
            let v = [b[0] - a[0], b[1] - a[1]];
            let ratio = (((p[0] - a[0]) * v[0] + (p[1] - a[1]) * v[1])
                / (v[0] * v[0] + v[1] * v[1]).max(1e-20))
            .clamp(0., 1.);
            let d = distance(p, [a[0] + v[0] * ratio, a[1] + v[1] * ratio]);
            if d < best.0 {
                best = (d, s + (e - s) * ratio);
            }
        }
        best
    }
    /// Dragging uses the same open end tangents and closed repetitions as the solver.
    pub fn drag_position(&self, p: [f64; 2], percent: bool, current: f32) -> f32 {
        let Some(curve) = self.curve() else {
            return current;
        };
        let mut best = self.nearest(p);
        let length = curve.length();
        let unit = if percent { length } else { 1. };
        if self.closed {
            let laps = ((f64::from(current) * unit - best.1) / length).round();
            return ((best.1 + laps * length) / unit) as f32;
        }
        for (end, direction) in [(0., -1.), (length, 1.)] {
            let (origin, angle) = curve.sample(end);
            let (dy, dx) = angle.to_radians().sin_cos();
            let along = (p[0] - origin[0]) * dx + (p[1] - origin[1]) * dy;
            if along * direction > 0. {
                let error = distance(p, [origin[0] + along * dx, origin[1] + along * dy]);
                if error < best.0 {
                    best = (error, end + along);
                }
            }
        }
        (best.1 / unit) as f32
    }
    pub fn handle(&self, value: f32, percent: bool) -> [f64; 2] {
        let Some(curve) = self.curve() else {
            return self.points[1];
        };
        let at = f64::from(value) * if percent { curve.length() } else { 1. };
        curve.sample(at).0
    }
}
impl CanvasFrame {
    pub fn constraint_paths(&self) -> impl Iterator<Item = &CanvasPath> {
        self.geometry.skeleton.paths.iter().filter(|p| {
            p.constraint.is_none()
                && self
                    .geometry
                    .in_isolation_scope(&crate::ObjectRef::new(crate::ObjectKind::Slot, &p.slot))
        })
    }
    pub fn constraint_path(
        &self,
        record: &zipzi_core::skeleton::RigConstraint,
    ) -> Option<&CanvasPath> {
        self.geometry.skeleton.path_for(record).filter(|p| {
            self.geometry
                .in_isolation_scope(&crate::ObjectRef::new(crate::ObjectKind::Slot, &p.slot))
        })
    }
    pub fn constraint_bone_world(&self, id: &str) -> Option<BoneWorld> {
        self.geometry.skeleton.worlds.get(id).copied()
    }
}
