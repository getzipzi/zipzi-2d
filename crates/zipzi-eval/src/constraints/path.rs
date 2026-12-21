//! Sample cubic paths by arc length in model coordinates.
use super::*;

#[derive(Clone, Debug)]
struct Cubic([V; 4]);
impl Cubic {
    fn at(&self, t: f64) -> (V, f64) {
        let lerp = |a: V, b: V| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        let [a, b, c, d] = self.0;
        let left = lerp(lerp(a, b), lerp(b, c));
        let right = lerp(lerp(b, c), lerp(c, d));
        (lerp(left, right), angle(sub(right, left)))
    }
    fn distances<const N: usize>(&self) -> [f64; N] {
        let mut total = 0.;
        let mut prev = self.0[0];
        std::array::from_fn(|i| {
            let p = self.at((i + 1) as f64 / N as f64).0;
            total += len(sub(p, prev));
            prev = p;
            total
        })
    }
}
fn interval(distance: f64, ends: &[f64]) -> (usize, f64) {
    let i = ends.partition_point(|&v| v < distance).min(ends.len() - 1);
    let start = if i == 0 { 0. } else { ends[i - 1] };
    let width = ends[i] - start;
    (
        i,
        if width > 0. {
            (distance - start) / width
        } else {
            0.
        },
    )
}
/// Cubic geometry with the same distance mapping used by path constraints.
#[derive(Clone, Debug)]
pub struct EvaluatedPath {
    curves: Vec<Cubic>,
    ends: Vec<f64>,
    closed: bool,
    speed: bool,
}
impl EvaluatedPath {
    pub fn new(points: &[[f64; 2]], closed: bool, speed: bool, lengths: &[f32]) -> Option<Self> {
        let mut result = Self {
            curves: Vec::new(),
            ends: Vec::new(),
            closed,
            speed,
        };
        result.reset(points, closed, speed, lengths)?;
        Some(result)
    }

    fn reset(&mut self, points: &[V], closed: bool, speed: bool, lengths: &[f32]) -> Option<()> {
        self.closed = closed;
        self.speed = speed;
        let count = (points.len() / 3).saturating_sub(usize::from(!closed));
        if count == 0 || points.len() % 3 != 0 || (!speed && lengths.len() < count) {
            return None;
        }
        self.curves.clear();
        self.curves.extend((0..count).map(|i| {
            Cubic(std::array::from_fn(|k| {
                points[(3 * i + 1 + k) % points.len()]
            }))
        }));
        let mut total = 0.;
        self.ends.clear();
        self.ends
            .extend(self.curves.iter().enumerate().map(|(i, c)| {
                total = if speed {
                    total + c.distances::<4>()[3]
                } else {
                    f64::from(lengths[i])
                };
                total
            }));
        if total < 1e-9 {
            return None;
        }
        Some(())
    }
    pub fn curve_ends(&self) -> &[f64] {
        &self.ends
    }
    pub fn length(&self) -> f64 {
        *self.ends.last().unwrap()
    }
    pub fn sample(&self, d: f64) -> ([f64; 2], f64) {
        self.sample_cached(d, &mut None)
    }

    fn sample_cached(&self, mut d: f64, cache: &mut Option<(usize, [f64; 10])>) -> (V, f64) {
        let total = self.length();
        if self.closed {
            d = d.rem_euclid(total);
        }
        if d < 0. || d > total {
            let (p, r) = if d < 0. {
                self.curves[0].at(0.)
            } else {
                self.curves[self.curves.len() - 1].at(1.)
            };
            let delta = scaled(unit(r), if d < 0. { d } else { d - total });
            return ([p[0] + delta[0], p[1] + delta[1]], r);
        }
        let (i, mut t) = interval(d, &self.ends);
        let c = &self.curves[i];
        if self.speed {
            // Consecutive bones often occupy the same curve. The cache lives
            // for this solve only, since control points can move each frame.
            let fine = match cache {
                Some((index, fine)) if *index == i => fine,
                _ => &mut cache.insert((i, c.distances::<10>())).1,
            };
            let (j, f) = interval(t * fine[9], fine);
            t = (j as f64 + f) / 10.;
        }
        c.at(t)
    }
}
#[derive(Default, Debug)]
pub struct Workspace {
    path: Option<EvaluatedPath>,
    lengths: Vec<f64>,
    poses: Vec<(V, f64)>,
}
pub fn apply(
    scratch: &mut Workspace,
    s: &mut Pose<'_>,
    bones: &[usize],
    points: &[V],
    closed: bool,
    speed: bool,
    lengths: &[f32],
    percent: bool,
    spacing: PathSpacing,
    rotation: PathRotation,
    offset: f32,
    slot: BoneWorld,
    v: &Values<'_>,
) -> bool {
    use ConstraintChannel as C;
    let mr = v.get(C::MixRotate, 1.);
    let mx = v.get(C::MixX, 1.);
    let my = v.get(C::MixY, 1.);
    if mr == 0. && mx == 0. && my == 0. {
        return false;
    }
    if let Some(path) = &mut scratch.path {
        if path.reset(points, closed, speed, lengths).is_none() {
            return false;
        }
    } else {
        scratch.path = EvaluatedPath::new(points, closed, speed, lengths);
    }
    let Some(path) = &scratch.path else {
        return false;
    };
    let total = path.length();
    let mut cache = None;
    let mut at = |d| path.sample_cached(d, &mut cache);
    let space = v.get(C::Spacing, 0.);
    let mut d = v.get(C::Position, 0.) * if percent { total } else { 1. };
    let n = bones.len() + usize::from(rotation != PathRotation::Tangent);
    let lengths = &mut scratch.lengths;
    lengths.clear();
    lengths.extend(
        bones
            .iter()
            .map(|&b| f64::from(s.lengths[b]) * len(s.worlds[b].x_axis)),
    );
    let sum: f64 = lengths[..n - 1].iter().sum();
    let poses = &mut scratch.poses;
    poses.clear();
    poses.push(at(d));
    for (i, &b) in bones.iter().take(n - 1).enumerate() {
        let setup = f64::from(s.lengths[b]);
        d += match spacing {
            PathSpacing::Percent => space * total,
            PathSpacing::Proportional => {
                if sum > 0. {
                    total * space * (if setup < 1e-5 { space } else { lengths[i] }) / sum
                } else {
                    0.
                }
            }
            _ if setup < 1e-5 => space,
            PathSpacing::Length => (setup + space).max(0.) * lengths[i] / setup,
            PathSpacing::Fixed => space * lengths[i] / setup,
        };
        poses.push(at(d));
    }
    let offset = f64::from(offset)
        * if cross(slot.x_axis, slot.y_axis) > 0. {
            1.
        } else {
            -1.
        };
    let mut pos = poses[0].0;
    for (i, &b) in bones.iter().enumerate() {
        let w = &mut s.worlds[b];
        w.origin[0] += (pos[0] - w.origin[0]) * mx;
        w.origin[1] += (pos[1] - w.origin[1]) * my;
        let next = poses.get(i + 1).copied().unwrap_or(poses[i]);
        let delta = sub(next.0, pos);
        let distance = len(delta);
        pos = next.0;
        if rotation == PathRotation::ChainScale && lengths[i] > 0. {
            w.x_axis = scaled(w.x_axis, 1. + mr * (distance / lengths[i] - 1.));
        }
        if mr > 0. {
            let orientation = if rotation == PathRotation::Tangent {
                poses[i].1
            } else if distance < 1e-9 {
                next.1
            } else {
                angle(delta)
            };
            let r = orientation - angle(w.x_axis);
            if rotation == PathRotation::Chain && offset == 0. {
                let tip = scaled(turn(w.x_axis, r), s.lengths[b].into());
                for j in 0..2 {
                    pos[j] += (tip[j] - delta[j]) * mr;
                }
            }
            let r = wrap(r + offset) * mr;
            w.x_axis = turn(w.x_axis, r);
            w.y_axis = turn(w.y_axis, r);
        }
        if !s.terminal_path {
            s.recover_local(b);
        }
        // The next operation reads only its own world and its parent's.
        // On a single-child chain update just that child now. The last write
        // flushes the remaining subtree. Revisiting the entire tail after
        // each bone would make long chains quadratic.
        if let Some(&child) = bones.get(i + 1).filter(|&&c| {
            s.tree.parents[c] == Some(b) && s.tree.subtrees[b].len() == s.tree.subtrees[c].len() + 1
        }) {
            s.update(child);
        } else {
            s.descendants(b);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cached_sampling_handles_revisiting_curves_and_wraps() {
        let points = [[0., 0.], [0., 0.], [1., 1.], [2., 0.], [3., 0.], [3., 1.]];
        let path = EvaluatedPath::new(&points, true, true, &[]).unwrap();
        let mut cache = None;
        for t in [0., 0.1, 0.11, 0.9, 0.2, -0.3, 1.5, 2.2] {
            let d = t * path.length();
            assert_eq!(path.sample_cached(d, &mut cache), path.sample(d));
        }
    }

    #[test]
    fn evaluated_path_uses_authored_distance_and_open_end_tangents() {
        let points = [[0., 0.], [0., 0.], [1., 0.], [2., 0.], [3., 0.], [3., 0.]];
        let path = EvaluatedPath::new(&points, false, false, &[12.]).unwrap();
        assert_eq!(path.length(), 12.);
        assert_eq!(path.sample(6.).0, [1.5, 0.]);
        assert_eq!(path.sample(-2.).0, [-2., 0.]);
        assert_eq!(path.sample(14.).0, [5., 0.]);
        let closed = EvaluatedPath::new(&points, true, true, &[]).unwrap();
        assert_eq!(closed.sample(closed.length()), closed.sample(0.));
        assert!(EvaluatedPath::new(&points, false, false, &[]).is_none());
    }
}
