//! Ordinary parameter grids, shared by prepared scene evaluation and playback.
use crate::{geometry::validate_positions, keyforms::find_key_segment};
use zipzi_contract::{
    function::MixMode,
    model::{Appearance, Status, Vec2},
};
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Selection {
    pub indices: Vec<usize>,
    pub weights: Vec<f32>,
    pub enabled: bool,
}

/// Expand active axes in declaration order. Both direct and prepared
/// consumers use this order for floating-point accumulation and storage.
pub fn select_grid<'a>(axes: impl Iterator<Item = (&'a [f32], f32, f32)>, out: &mut Selection) {
    expand_grid(
        axes.map(|(keys, value, epsilon)| {
            let segment = find_key_segment(value, keys, epsilon, epsilon * 1.5);
            (keys.len(), segment)
        }),
        out,
    );
}

pub fn expand_grid(
    segments: impl Iterator<Item = (usize, crate::keyforms::KeySearchResult)>,
    out: &mut Selection,
) {
    out.indices.clear();
    out.weights.clear();
    out.indices.push(0);
    out.weights.push(1.0);
    out.enabled = true;
    let mut stride = 1;
    for (length, segment) in segments {
        out.enabled &= !segment.is_outside;
        let count = out.indices.len();
        for i in 0..count {
            out.indices[i] += segment.index as usize * stride;
            if segment.weight != 0.0 {
                out.indices.push(out.indices[i] + stride);
                out.weights.push(out.weights[i] * segment.weight);
                out.weights[i] *= 1.0 - segment.weight;
            }
        }
        stride *= length;
    }
}

pub fn blend_appearance<F>(s: &Selection, mut get: F) -> Appearance
where
    F: FnMut(usize) -> Appearance,
{
    let mut a = Appearance {
        opacity: 0.0,
        multiply: [0.0, 0.0, 0.0],
        screen: [0.0, 0.0, 0.0],
    };
    for k in 0..s.indices.len() {
        let f = get(s.indices[k]);
        let w = s.weights[k];
        a.opacity += f.opacity * w;
        for c in 0..3 {
            a.multiply[c] += f.multiply[c] * w;
            a.screen[c] += f.screen[c] * w;
        }
    }
    a
}

pub fn inherit_appearance(child: &mut Appearance, parent: &Appearance) {
    child.opacity *= parent.opacity;
    for c in 0..3 {
        child.multiply[c] *= parent.multiply[c];
        child.screen[c] = child.screen[c] + parent.screen[c] - child.screen[c] * parent.screen[c];
    }
}

// Mesh, Warp and Bone BlendShapes store signed deltas. Accumulate all
// bindings before clamping so that positive and negative changes can cancel.
pub fn add_delta(
    appearance: &mut Appearance,
    opacity: Option<f32>,
    multiply: Option<[f32; 3]>,
    screen: Option<[f32; 3]>,
    weight: f32,
) {
    if let Some(delta) = opacity {
        appearance.opacity = MixMode::Additive.apply(appearance.opacity, delta, weight);
    }
    for (channels, deltas) in [
        (&mut appearance.multiply, multiply),
        (&mut appearance.screen, screen),
    ] {
        if let Some(deltas) = deltas {
            for (channel, delta) in channels.iter_mut().zip(deltas) {
                *channel = MixMode::Additive.apply(*channel, delta, weight);
            }
        }
    }
}

pub fn clamp_blend(appearance: &mut Appearance) {
    appearance.opacity = appearance.opacity.clamp(0., 1.);
    for channel in appearance.multiply.iter_mut().chain(&mut appearance.screen) {
        *channel = channel.clamp(0., 1.);
    }
}

pub fn default_selection() -> &'static Selection {
    static SELECTION: std::sync::OnceLock<Selection> = std::sync::OnceLock::new();
    SELECTION.get_or_init(|| Selection {
        indices: vec![0],
        weights: vec![1.0],
        enabled: true,
    })
}

pub fn blend_positions<'a, F>(s: &Selection, mut get: F, out: &mut Vec<Vec2>) -> Result<(), Status>
where
    F: FnMut(usize) -> &'a [Vec2],
{
    let first = s.indices.first().map(|&i| get(i));
    let size = first.map_or(0, <[Vec2]>::len);
    if size > (i32::MAX as usize) / 2 {
        return Err(Status::error("CAPACITY", "positions"));
    }
    out.clear();
    if let (Some(points), [_], [1.0]) = (first, &s.indices[..], &s.weights[..]) {
        if !crate::geometry::positions_finite(points) {
            return Err(Status::error(
                "NON_FINITE",
                "Position conversion overflows float32",
            ));
        }
        // Match accumulation from positive zero even for authored -0.0.
        out.extend(points.iter().map(|p| Vec2::new(0. + p.x, 0. + p.y)));
        return Ok(());
    }
    out.resize(size, Vec2::default());
    for (&index, &weight) in s.indices.iter().zip(&s.weights) {
        let raw = get(index);
        if raw.len() != size {
            return Err(Status::error("INVALID_LENGTH", "keyform positions"));
        }
        let mut finite = true;
        for (target, p) in out.iter_mut().zip(raw) {
            finite &= p.x.is_finite() & p.y.is_finite();
            if weight != 0. {
                target.x += p.x * weight;
                target.y += p.y * weight;
            }
        }
        if !finite {
            return Err(Status::error(
                "NON_FINITE",
                "Position conversion overflows float32",
            ));
        }
    }
    validate_positions(out).into_result()?;
    Ok(())
}

/// Scene preparation has checked every row for length and finite coordinates.
/// Fold common selections in one pass over the lattice, preserving the order
/// of the scalar accumulation (including its initial positive zero).
pub(crate) fn blend_warp_positions<'a>(
    s: &Selection,
    mut get: impl FnMut(usize) -> &'a [Vec2],
    out: &mut Vec<Vec2>,
) -> Result<(), Status> {
    match (&s.indices[..], &s.weights[..]) {
        ([i], [1.0]) => {
            out.clear();
            out.extend(get(*i).iter().map(|p| Vec2::new(0. + p.x, 0. + p.y)));
            return Ok(());
        }
        ([i, j], &[a, b]) if a != 0. && b != 0. => {
            blend_rows(out, [get(*i), get(*j)], [a, b]);
        }
        ([i, j, k, l], &[a, b, c, d]) if a != 0. && b != 0. && c != 0. && d != 0. => {
            blend_rows(out, [get(*i), get(*j), get(*k), get(*l)], [a, b, c, d]);
        }
        _ => return blend_positions(s, get, out),
    }
    validate_positions(out).into_result()
}

fn blend_rows<const N: usize>(out: &mut Vec<Vec2>, rows: [&[Vec2]; N], weights: [f32; N]) {
    out.resize(rows[0].len(), Vec2::default());
    blend_into(out, rows, weights);
}

#[inline(never)]
fn blend_into<const N: usize>(out: &mut [Vec2], rows: [&[Vec2]; N], weights: [f32; N]) {
    let n = out.len();
    let rows = rows.map(|r| &r[..n]);
    for (i, dst) in out.iter_mut().enumerate() {
        let mut p = Vec2::default();
        for j in 0..N {
            p.x += rows[j][i].x * weights[j];
            p.y += rows[j][i].y * weights[j];
        }
        *dst = p;
    }
}

/// Quantize sampled priorities while keeping authored integers exact, including negative values.
pub fn sampled_order(value: f32) -> i32 {
    let adjusted = if value.fract() == 0.0 {
        value
    } else {
        value + 0.001
    };
    adjusted.clamp(-2147483648.0, 2147483520.0) as i32
}

use zipzi_contract::model::{BlendConstraintMix, BlendShapeConstraint};
#[derive(Debug, Clone)]
pub struct BlendSelectionInput {
    pub mix: BlendConstraintMix,
    pub parameter: usize,
    pub keys: Vec<f32>,
    pub base_key: usize,
    pub constraints: Vec<(usize, BlendShapeConstraint)>,
}

pub fn evaluate_constraint(c: &BlendShapeConstraint, val: f32) -> f32 {
    let n = c.keys.len();
    if n == 0 {
        return 1.0;
    }
    if n == 1 || val <= c.keys[0] {
        return c.weights[0];
    }
    if val >= c.keys[n - 1] {
        return c.weights[n - 1];
    }
    let mut idx = 0;
    while idx + 1 < n && val >= c.keys[idx + 1] {
        idx += 1;
    }
    let span = c.keys[idx + 1] - c.keys[idx];
    if span <= 0.0 {
        return c.weights[idx];
    }
    let t = (val - c.keys[idx]) / span;
    c.weights[idx] * (1.0 - t) + c.weights[idx + 1] * t
}

pub fn combine_constraints(mix: BlendConstraintMix, factors: impl Iterator<Item = f32>) -> f32 {
    match mix {
        BlendConstraintMix::Minimum => factors.fold(1., f32::min),
        BlendConstraintMix::Multiply => {
            // Keep the product in [2^-256, 2^256) with exact power-of-two
            // shifts. A later f32 factor can compensate even after a long
            // run of large or small factors would have overflowed f64.
            let high = 2f64.powi(256);
            let scale = high * high;
            let mut shifts = 0i64;
            let mut product = 1f64;
            for x in factors {
                if x == 0. {
                    return 0.;
                }
                product *= f64::from(x);
                if product >= high {
                    product /= scale;
                    shifts += 1;
                } else if product < high.recip() {
                    product *= scale;
                    shifts -= 1;
                }
            }
            // Any remaining shift puts the result above one or below the
            // smallest representable f32. Saturate only at this point.
            match shifts {
                1.. => 1.,
                0 => product.min(1.) as f32,
                _ => 0.,
            }
        }
    }
}

/// A one-dimensional BlendShape table selects at most two non-base keys.
#[derive(Debug, Clone, Default)]
pub struct BlendSelection {
    entries: [(usize, f32); 2],
    len: usize,
}

impl BlendSelection {
    pub fn as_slice(&self) -> &[(usize, f32)] {
        &self.entries[..self.len]
    }

    pub fn sample(
        &mut self,
        input: &BlendSelectionInput,
        parameters: &[zipzi_contract::evaluation::EvaluatedParameter],
    ) {
        self.sample_with(input, |i| parameters[i].value);
    }
    pub fn sample_with(&mut self, input: &BlendSelectionInput, parameter: impl Fn(usize) -> f32) {
        self.len = 0;
        if input.keys.len() < 2 {
            return;
        }
        let value = parameter(input.parameter);
        let mut index = 0;
        let mut weight = 0.0;
        if value > input.keys[0] {
            while index + 1 < input.keys.len() && value >= input.keys[index + 1] {
                index += 1;
            }
            if index < input.keys.len() - 1 {
                let span = input.keys[index + 1] - input.keys[index];
                if span > 0.0 {
                    weight = (value - input.keys[index]) / span;
                }
            }
        }
        let constraint_weight = combine_constraints(
            input.mix,
            input
                .constraints
                .iter()
                .map(|(slot, c)| evaluate_constraint(c, parameter(*slot))),
        );
        if constraint_weight == 0.0 {
            return;
        }
        let mut push = |index, weight: f32| {
            let weight = weight * constraint_weight;
            if weight != 0.0 {
                self.entries[self.len] = (index, weight);
                self.len += 1;
            }
        };
        if weight != 0.0 && index == input.base_key {
            push(index + 1, weight);
        } else if weight == 0.0 {
            if index != input.base_key {
                push(index, 1.0);
            }
        } else {
            push(index, 1.0 - weight);
            if index + 1 != input.base_key {
                push(index + 1, weight);
            }
        }
    }
}

pub fn glue_pair(mut a: Vec2, mut b: Vec2, intensity: f32, wa: f32, wb: f32) -> (Vec2, Vec2) {
    let d = Vec2::new(b.x - a.x, b.y - a.y);
    a.x += d.x * (intensity * wa);
    a.y += d.y * (intensity * wa);
    b.x -= d.x * (intensity * wb);
    b.y -= d.y * (intensity * wb);
    (a, b)
}

pub fn exact_segment<T>(
    keys: &[T],
    value: f32,
    key: impl Fn(&T) -> f32,
) -> (usize, crate::keyforms::KeySearchResult) {
    let length = keys.len();
    let hi = keys.partition_point(|k| key(k) < value);
    let exact = hi < length && key(&keys[hi]) == value;
    let outside = !exact && (hi == 0 || hi == length);
    let (index, weight) = if exact {
        (hi, 0.)
    } else if outside {
        (0, 0.)
    } else {
        (
            hi - 1,
            ((f64::from(value) - f64::from(key(&keys[hi - 1])))
                / (f64::from(key(&keys[hi])) - f64::from(key(&keys[hi - 1])))) as f32,
        )
    };
    (
        length,
        crate::keyforms::KeySearchResult {
            index: index as i32,
            weight,
            is_outside: outside,
            needs_check: false,
        },
    )
}

pub fn scalar_cell(selection: &Selection, values: &[f32], exact: bool) -> f32 {
    let weights = selection.indices.iter().zip(&selection.weights);
    match exact {
        false => weights.fold(0., |sum, (&i, &w)| sum + values[i] * w),
        true => {
            let mut sum = 0f64;
            let mut total = 0f64;
            for (&i, &w) in weights {
                sum += f64::from(values[i]) * f64::from(w);
                total += f64::from(w);
            }
            (sum / total) as f32
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepared_warp_matches_scalar_bits_and_checks_accumulation_overflow() {
        let rows: Vec<Vec<_>> = (0..8)
            .map(|j| {
                (0..131)
                    .map(|i| {
                        let x = (i * j) as f32 * 0.03;
                        Vec2::new(x, -x)
                    })
                    .collect()
            })
            .collect();
        let get = |i: usize| rows[i].as_slice();
        let mut actual = Vec::new();
        for weights in [
            vec![1.],
            vec![0.4, 0.6],
            vec![0., 1.],
            vec![0.3, 0.2, 0.3, 0.2],
            vec![0.25, 0., 0.25, 0.5],
            vec![0.125; 8],
        ] {
            let s = Selection {
                indices: (0..weights.len()).rev().collect(),
                weights,
                enabled: true,
            };
            let mut expected = Vec::new();
            blend_positions(&s, get, &mut expected).unwrap();
            blend_warp_positions(&s, get, &mut actual).unwrap();
            assert_eq!(expected.len(), actual.len());
            for (p, q) in expected.iter().zip(&actual) {
                assert_eq!([p.x, p.y].map(f32::to_bits), [q.x, q.y].map(f32::to_bits));
            }
        }
        let large = [Vec2::new(f32::MAX, 1.)];
        let s = Selection {
            indices: vec![0, 1],
            weights: vec![1., 1.],
            enabled: true,
        };
        assert_eq!(
            blend_warp_positions(&s, |_| &large, &mut actual)
                .unwrap_err()
                .code,
            "NON_FINITE"
        );
    }

    #[test]
    fn unit_weight_matches_accumulation_and_rejects_nonfinite_positions() {
        let selected = Selection {
            indices: vec![1],
            weights: vec![1.0],
            enabled: true,
        };
        let mut points = vec![Vec2::new(-0.0, 10.5); 33];
        let mut output = vec![Vec2::new(1., 2.)];
        blend_positions(
            &selected,
            |i| {
                assert_eq!(i, 1);
                &points
            },
            &mut output,
        )
        .unwrap();
        assert_eq!(output, points);
        assert_eq!(output[0].x.to_bits(), 0);
        for (i, bad) in [(0, f32::NEG_INFINITY), (15, f32::INFINITY), (32, f32::NAN)] {
            points[i].y = bad;
            assert_eq!(
                blend_positions(&selected, |_| &points, &mut output)
                    .unwrap_err()
                    .code,
                "NON_FINITE"
            );
            points[i].y = 10.5;
        }
        blend_positions(&selected, |_| &[], &mut output).unwrap();
        assert!(output.is_empty());
    }
}
