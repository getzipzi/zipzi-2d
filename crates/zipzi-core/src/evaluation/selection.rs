use std::collections::HashMap;

use crate::evaluation::EvaluationModel;

use crate::geometry::validate_positions;
use crate::keyforms::find_key_segment;
use crate::types::{
    Appearance, BlendShapeBinding, BlendShapeConstraint, RotationPose, Status, Vec2,
};

#[derive(Debug, Clone)]
pub(super) struct RuntimeRotationPose {
    pub(super) origin: Vec2,
    pub(super) angle: f32,
    pub(super) scale: f32,
    pub(super) reflect_x: bool,
    pub(super) reflect_y: bool,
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
pub(crate) struct Selection {
    pub(super) indices: Vec<usize>,
    pub(super) weights: Vec<f32>,
    pub(super) enabled: bool,
}

/// Authored keys are strictly increasing. Exact identity takes precedence even
/// when several keys fit inside the editor's tolerance.
pub(super) fn stored_sample(keys: &[f32], value: f32) -> Option<usize> {
    let index = keys.partition_point(|&key| key < value);
    if keys.get(index) == Some(&value) {
        return Some(index);
    }
    // The tolerance interval is contiguous on a sorted axis.
    let first = keys.partition_point(|&key| value - key >= 1e-6);
    let nearby = |&key: &f32| (value - key).abs() < 1e-6;
    (keys.get(first).is_some_and(nearby) && !keys.get(first + 1).is_some_and(nearby))
        .then_some(first)
}

/// Locate a writable cell in a validated ordinary grid at normalized preview
/// values. The first active axis varies fastest. The slot is local to this
/// snapshot; keep the form's sample IDs when capturing an edit.
pub fn stored_keyform_slot(
    doc: &impl EvaluationModel,
    values: &super::PreviewValues,
    axes: &[crate::BindingAxis],
) -> Option<usize> {
    let mut slot: Option<usize> = None;
    for axis in axes.iter().rev().filter(|a| !a.parameter_id.is_empty()) {
        let parameter = doc.control_domain(&axis.parameter_id)?;
        let value = *values.get(&axis.parameter_id)?;
        let index = stored_axis_index(&axis.keys, value, 0.1f32.powi(parameter.decimal_places))?;
        slot = Some(
            slot.unwrap_or(0)
                .checked_mul(axis.keys.len())?
                .checked_add(index)?,
        );
    }
    slot
}

pub(super) fn stored_axis_index(keys: &[f32], value: f32, epsilon: f32) -> Option<usize> {
    let index = stored_sample(keys, value)?;
    let segment = find_key_segment(value, keys, epsilon, epsilon * 1.5);
    if segment.index as usize != index || segment.weight != 0.0 {
        return None;
    }
    // A nearby value is editable only if the evaluator also snapped to it.
    if value != keys[index] && !segment.needs_check {
        return None;
    }
    Some(index)
}

pub(super) fn select<'a>(
    doc: &impl EvaluationModel,
    values: &HashMap<String, f32>,
    binding: &[crate::types::BindingAxis],
    out: &'a mut Selection,
) -> &'a Selection {
    select_grid(
        binding
            .iter()
            .filter(|a| !a.parameter_id.is_empty())
            .map(|axis| {
                let p = doc.control_domain(&axis.parameter_id).unwrap();
                (
                    &axis.keys[..],
                    values[&axis.parameter_id],
                    0.1f32.powi(p.decimal_places),
                )
            }),
        out,
    );
    out
}

/// Sample an interned grid once per frame using numeric parameter slots.
/// Keep the Cartesian expansion order identical to the scalar reference.
pub(super) fn select_prepared(
    parameters: &[super::types::EvaluatedParameter],
    axes: &[super::prepared::SelectionAxis],
    out: &mut Selection,
) {
    select_prepared_with(axes, out, |slot| parameters[slot].value);
}

pub(super) fn select_prepared_with(
    axes: &[super::prepared::SelectionAxis],
    out: &mut Selection,
    values: impl Fn(usize) -> f32,
) {
    select_grid(
        axes.iter()
            .map(|axis| (&axis.keys[..], values(axis.parameter), axis.epsilon)),
        out,
    );
}

/// Expand active axes in declaration order. Both direct and prepared
/// consumers use this order for floating-point accumulation and storage.
fn select_grid<'a>(axes: impl Iterator<Item = (&'a [f32], f32, f32)>, out: &mut Selection) {
    expand_grid(
        axes.map(|(keys, value, epsilon)| {
            let segment = find_key_segment(value, keys, epsilon, epsilon * 1.5);
            (keys.len(), segment)
        }),
        out,
    );
}

pub(super) fn expand_grid(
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

pub(super) fn blend_appearance<F>(s: &Selection, mut get: F) -> Appearance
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

pub(super) fn inherit_appearance(child: &mut Appearance, parent: &Appearance) {
    child.opacity *= parent.opacity;
    for c in 0..3 {
        child.multiply[c] *= parent.multiply[c];
        child.screen[c] = child.screen[c] + parent.screen[c] - child.screen[c] * parent.screen[c];
    }
}

fn evaluate_constraint(c: &BlendShapeConstraint, val: f32) -> f32 {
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

fn combine_constraints(mix: crate::BlendConstraintMix, factors: impl Iterator<Item = f32>) -> f32 {
    match mix {
        crate::BlendConstraintMix::Minimum => factors.fold(1., f32::min),
        crate::BlendConstraintMix::Multiply => {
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
pub(super) struct BlendSelection {
    entries: [(usize, f32); 2],
    len: usize,
}

impl BlendSelection {
    pub(super) fn as_slice(&self) -> &[(usize, f32)] {
        &self.entries[..self.len]
    }

    pub(super) fn sample(
        &mut self,
        input: &super::prepared::BlendSelectionInput,
        parameters: &[super::types::EvaluatedParameter],
    ) {
        self.len = 0;
        if input.keys.len() < 2 {
            return;
        }
        let value = parameters[input.parameter].value;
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
                .map(|(slot, c)| evaluate_constraint(c, parameters[*slot].value)),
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

pub fn evaluate_blend_binding(
    doc: &impl EvaluationModel,
    values: &HashMap<String, f32>,
    b: &BlendShapeBinding,
) -> Vec<(usize, f32)> {
    if !doc.blend_binding_active(b) {
        return vec![];
    }
    let kt = match doc.get_blend_key_table(&b.key_table_id) {
        Some(kt) => kt,
        None => return Vec::new(),
    };
    let v = values.get(&kt.parameter_id).copied().unwrap_or(0.0);
    let key_count = kt.keys.len();
    if key_count < 2 {
        return Vec::new();
    }

    let mut index = 0usize;
    let mut weight = 0.0f32;
    if v > kt.keys[0] {
        while index + 1 < key_count && v >= kt.keys[index + 1] {
            index += 1;
        }
        if index < key_count - 1 {
            let span = kt.keys[index + 1] - kt.keys[index];
            if span > 0.0 {
                weight = (v - kt.keys[index]) / span;
            }
        }
    }

    let base_key_idx = kt.base_key_idx;
    let mut keyforms = Vec::with_capacity(2);
    if weight != 0.0 && index == base_key_idx {
        keyforms.push((index + 1, weight));
    } else if weight == 0.0 {
        if index != base_key_idx {
            keyforms.push((index, 1.0));
        }
    } else {
        if index + 1 == base_key_idx {
            keyforms.push((index, 1.0 - weight));
        } else {
            keyforms.push((index, 1.0 - weight));
            keyforms.push((index + 1, weight));
        }
    }

    let constraint_weight = combine_constraints(
        b.constraint_mix,
        b.constraint_ids
            .iter()
            .filter_map(|id| doc.get_blend_constraint(id))
            .map(|c| evaluate_constraint(c, values.get(&c.parameter_id).copied().unwrap_or(0.))),
    );

    if constraint_weight == 0.0 {
        return Vec::new();
    }

    keyforms
        .into_iter()
        .map(|(idx, w)| (idx, w * constraint_weight))
        .filter(|(_, w)| *w != 0.0)
        .collect()
}

pub(super) fn default_selection() -> &'static Selection {
    static SELECTION: std::sync::OnceLock<Selection> = std::sync::OnceLock::new();
    SELECTION.get_or_init(|| Selection {
        indices: vec![0],
        weights: vec![1.0],
        enabled: true,
    })
}

pub(super) fn blend_positions<'a, F>(
    s: &Selection,
    mut get: F,
    out: &mut Vec<Vec2>,
) -> Result<(), Status>
where
    F: FnMut(usize) -> &'a [Vec2],
{
    let size = s.indices.first().map(|&i| get(i).len()).unwrap_or(0);
    if size > (i32::MAX as usize) / 2 {
        return Err(Status::error("CAPACITY", "positions"));
    }
    out.clear();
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

#[cfg(test)]
mod selection_tests {
    use super::*;
    use crate::keyforms::{key_combinations, KeyAxis};
    use crate::{BindingAxis, Parameter};

    #[test]
    fn editing_prefers_exact_keys_and_never_guesses_between_neighbors() {
        let keys = [0., 0.0000005, 1.];
        assert_eq!(stored_sample(&keys, 0.), Some(0));
        assert_eq!(stored_sample(&keys, 0.0000005), Some(1));
        assert_eq!(stored_sample(&keys, 0.00000025), None);
        assert_eq!(stored_sample(&keys, 0.0000006), None);
        assert_eq!(stored_sample(&keys, -0.0000001), None);
        assert_eq!(stored_sample(&[0.], 1e-6), None);
        assert_eq!(stored_sample(&[], 0.), None);
    }

    #[test]
    fn stored_cells_follow_evaluation_precision_and_active_axis_order() {
        use crate::BindingAxisEditing;
        let mut builder = crate::state::DocumentState::new(
            uuid::Uuid::new_v4().to_string(),
            crate::types::Canvas::new(100., 100., Vec2::default(), 1.).into(),
        )
        .unwrap()
        .builder();
        let x = uuid::Uuid::new_v4().to_string();
        let y = uuid::Uuid::new_v4().to_string();
        for (id, decimal_places) in [(&x, 7), (&y, 6)] {
            builder
                .create_parameter(Parameter {
                    id: id.clone(),
                    runtime_id: id.clone(),
                    decimal_places,
                    ..Default::default()
                })
                .unwrap();
        }
        let doc = builder.preview().unwrap();
        let mut axes = [
            BindingAxis::new(&x, vec![0., 0.5, 1.]),
            BindingAxis::new("", vec![-1., 1.]),
            BindingAxis::new(&y, vec![0., 1.]),
        ];
        let mut pose = HashMap::from([(x.clone(), 0.5), (y.clone(), 0.0000005)]);
        assert_eq!(stored_keyform_slot(&doc, &pose, &axes[1..2]), None);
        assert_eq!(stored_keyform_slot(&doc, &pose, &axes), Some(1));
        axes.swap(0, 2);
        assert_eq!(stored_keyform_slot(&doc, &pose, &axes), Some(2));
        pose.insert(x.clone(), 0.0000005);
        assert_eq!(stored_keyform_slot(&doc, &pose, &axes), None);
        axes[2] = BindingAxis::new(&x, vec![0., 0.00000005, 1.]);
        pose.insert(x, 0.00000005);
        // The evaluator snaps to the preceding point at this precision.
        assert_eq!(stored_keyform_slot(&doc, &pose, &axes), None);
    }

    fn reference_blend_positions<'a, F>(
        doc: &impl EvaluationModel,
        parent: &str,
        s: &Selection,
        mut get: F,
        out: &mut Vec<Vec2>,
    ) -> Result<(), Status>
    where
        F: FnMut(usize) -> &'a [Vec2],
    {
        if !parent.is_empty() && doc.get_transform(parent).is_none() {
            return Err(Status::error("MISSING_TRANSFORM", parent));
        }
        let size = s.indices.first().map(|&i| get(i).len()).unwrap_or(0);
        if size > (i32::MAX as usize) / 2 {
            return Err(Status::error("CAPACITY", "positions"));
        }
        out.clear();
        out.resize(size, Vec2::default());
        for (&index, &weight) in s.indices.iter().zip(&s.weights) {
            let raw = get(index);
            if raw.len() != size {
                return Err(Status::error("INVALID_LENGTH", "keyform positions"));
            }
            for (target, p) in out.iter_mut().zip(raw) {
                let q = *p;
                if !q.x.is_finite() || !q.y.is_finite() {
                    return Err(Status::error(
                        "NON_FINITE",
                        "Position conversion overflows float32",
                    ));
                }
                if weight != 0.0 {
                    target.x += q.x * weight;
                    target.y += q.y * weight;
                }
            }
        }
        validate_positions(out).into_result()?;
        Ok(())
    }

    #[test]
    fn position_blending_matches_scalar_bits_and_errors() {
        let id = |n| format!("{n:08x}-1111-4111-8111-111111111111");
        let mut seed = 123456789u32;
        let mut rows = vec![Vec::new(); 3];
        for row in &mut rows {
            for _ in 0..257 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let x = (seed as i32) as f32 * 0.00001;
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                row.push(Vec2::new(x, (seed as i32) as f32 * 0.00001));
            }
        }
        for ppu in [1.0, 100.0, f32::MIN_POSITIVE] {
            let mut doc = crate::state::DocumentState::new(
                id(1),
                crate::Canvas::new(640., 480., Vec2::new(320., 240.), ppu).into(),
            )
            .unwrap()
            .builder();
            assert!(doc
                .create_transform(crate::Transform {
                    id: id(2),
                    runtime_id: id(2),
                    ..Default::default()
                })
                .is_ok());
            for parent in [String::new(), id(2)] {
                for weights in [
                    vec![0.125, 0.375, 0.5],
                    vec![1., 0., -0.],
                    vec![0., 0., 0.],
                    vec![1., 1., 1.],
                ] {
                    let selection = Selection {
                        indices: vec![0, 1, 2],
                        weights,
                        enabled: true,
                    };
                    for exceptional in [
                        None,
                        Some(f32::MAX),
                        Some(f32::INFINITY),
                        Some(f32::NAN),
                        Some(-0.0),
                    ] {
                        let mut data = rows.clone();
                        if let Some(value) = exceptional {
                            data[1][128].x = value;
                        }
                        let mut expected = Vec::new();
                        let mut actual = Vec::new();
                        let reference = reference_blend_positions(
                            &doc.preview().unwrap(),
                            &parent,
                            &selection,
                            |i| &data[i],
                            &mut expected,
                        );
                        let result = blend_positions(&selection, |i| &data[i], &mut actual);
                        assert_eq!(result, reference);
                        if result.is_ok() {
                            let bits = |positions: &[Vec2]| {
                                positions
                                    .iter()
                                    .map(|p| [p.x.to_bits(), p.y.to_bits()])
                                    .collect::<Vec<_>>()
                            };
                            assert_eq!(
                                bits(&actual),
                                bits(&expected),
                                "parent={parent}, ppu={ppu}, weights={:?}",
                                selection.weights
                            );
                        }
                    }
                    let mut truncated = rows.clone();
                    truncated[1].pop();
                    let mut expected = Vec::new();
                    let mut actual = Vec::new();
                    assert_eq!(
                        blend_positions(&selection, |i| &truncated[i], &mut actual),
                        reference_blend_positions(
                            &doc.preview().unwrap(),
                            &parent,
                            &selection,
                            |i| &truncated[i],
                            &mut expected
                        )
                    );
                }
            }
        }
    }

    #[test]
    fn delta_mix_interpolates_before_combining_and_saturates_only_once() {
        use crate::BlendConstraintMix::{Minimum, Multiply};
        let c = BlendShapeConstraint {
            id: String::new(),
            parameter_id: String::new(),
            samples: vec![],
            keys: vec![0., 1.],
            weights: vec![0.5, 2.5],
        };
        let raw = evaluate_constraint(&c, 0.5);
        assert_eq!(raw, 1.5);
        for (mix, expected) in [(Minimum, 0.5), (Multiply, 0.75)] {
            assert_eq!(combine_constraints(mix, [raw, 0.5].into_iter()), expected);
            assert_eq!(combine_constraints(mix, [raw, 2.].into_iter()), 1.);
            assert_eq!(combine_constraints(mix, std::iter::empty()), 1.);
            assert_eq!(combine_constraints(mix, [0., 2.].into_iter()), 0.);
        }
    }

    #[test]
    fn delta_product_allows_large_and_small_factors_to_cancel() {
        let large = 2f32.powi(100);
        let small = large.recip();
        for (a, b) in [(large, small), (small, large)] {
            let factors = std::iter::repeat_n(a, 12)
                .chain(std::iter::repeat_n(b, 12))
                .chain([0.5]);
            assert_eq!(
                combine_constraints(crate::BlendConstraintMix::Multiply, factors),
                0.5
            );
        }
    }

    #[test]
    fn compiled_blend_selection_matches_reference_at_keys_and_constraints() {
        use crate::{BlendShapeKeyTable, BlendShapeTargetKind, DeltaKeyforms, ParameterKind};
        let id = |n| format!("{n:08x}-1111-4111-8111-111111111111");
        let mut doc = crate::state::DocumentState::new(
            id(1),
            crate::Canvas::new(100., 100., Vec2::default(), 1.).into(),
        )
        .unwrap()
        .builder();
        for (n, kind) in [(2, ParameterKind::BlendShape), (3, ParameterKind::Normal)] {
            assert!(doc
                .create_parameter(Parameter {
                    id: id(n),
                    kind,
                    minimum: -10.,
                    maximum: 10.,
                    ..Default::default()
                })
                .is_ok());
        }
        let constraint = BlendShapeConstraint {
            samples: Default::default(),
            id: id(5),
            parameter_id: id(3),
            keys: vec![-1., 0., 1.],
            weights: vec![0., 0.75, 1.],
        };
        assert!(doc.create_blend_constraint(constraint.clone()).is_ok());
        let mut table = BlendShapeKeyTable {
            samples: Default::default(),
            base_sample_id: Default::default(),
            id: id(4),
            parameter_id: id(2),
            keys: vec![0.],
            base_key_idx: 0,
        };
        assert!(doc.create_blend_key_table(table.clone()).is_ok());
        let binding = BlendShapeBinding {
            constraint_mix: Default::default(),
            id: id(6),
            target_id: id(7),
            target_kind: BlendShapeTargetKind::Mesh,
            key_table_id: id(4),
            constraint_ids: vec![id(5)],
            keyforms: DeltaKeyforms::Mesh(vec![]),
        };
        let mut selection = BlendSelection::default();
        for count in 1..=5 {
            table.keys = (0..count).map(|i| i as f32 - 2.).collect();
            for base in 0..count {
                table.base_key_idx = base;
                assert!(doc.replace_blend_key_table(table.clone()).is_ok());
                let input = super::super::prepared::BlendSelectionInput {
                    mix: binding.constraint_mix,
                    parameter: 0,
                    keys: table.keys.clone(),
                    base_key: base,
                    constraints: vec![(1, constraint.clone())],
                };
                for value in [-3., -2., -1.99999, -1.5, -1., -0.1, 0., 0.75, 1., 2., 3.] {
                    for constraint_value in [-2., -1., -0.5, 0., 0.5, 1., 2.] {
                        selection.sample(
                            &input,
                            &[
                                super::super::types::EvaluatedParameter {
                                    value,
                                    ..Default::default()
                                },
                                super::super::types::EvaluatedParameter {
                                    value: constraint_value,
                                    ..Default::default()
                                },
                            ],
                        );
                        let values = [(id(2), value), (id(3), constraint_value)].into();
                        assert_eq!(selection.as_slice(), evaluate_blend_binding(&doc.preview().unwrap(), &values, &binding),
                            "count={count}, base={base}, value={value}, constraint={constraint_value}");
                    }
                }
            }
        }
    }

    #[test]
    fn sparse_selection_matches_cartesian_reference() {
        let mut doc = crate::state::DocumentState::new(
            "00000000-0000-4000-8000-000000000001",
            crate::types::Canvas::new(100., 100., Vec2::default(), 1.).into(),
        )
        .unwrap()
        .builder();
        let id = "00000000-0000-4000-8000-000000000002";
        assert!(doc
            .create_parameter(Parameter {
                id: id.into(),
                ..Default::default()
            })
            .is_ok());
        let binding = vec![
            BindingAxis {
                id: Default::default(),
                samples: Default::default(),
                parameter_id: id.into(),
                keys: vec![-1., 0., 1.]
            };
            5
        ];
        let mut scratch = Selection::default();
        for value in [-2., -1., -0.8, -0.5, 0., 0.3, 1., 2.] {
            let values = [(id.to_owned(), value)].into();
            let result = select(&doc.preview().unwrap(), &values, &binding, &mut scratch);
            let segment = find_key_segment(value, &binding[0].keys, 0.000001, 0.0000015);
            let axes = vec![
                KeyAxis {
                    index: segment.index,
                    key_count: 3,
                    weight: segment.weight
                };
                5
            ];
            let mut indices = vec![0; 32];
            let mut weights = vec![0.; 32];
            let count = key_combinations(&axes, &mut indices, &mut weights);
            assert_eq!(
                result.indices,
                indices[..count]
                    .iter()
                    .map(|&i| i as usize)
                    .collect::<Vec<_>>()
            );
            assert_eq!(result.weights, weights[..count]);
            assert_eq!(result.enabled, !segment.is_outside);
            let axes: Vec<_> = binding
                .iter()
                .map(|axis| super::super::prepared::SelectionAxis {
                    parameter: 0,
                    keys: axis.keys.clone(),
                    epsilon: 0.1f32.powi(doc.parameter(id).unwrap().decimal_places),
                })
                .collect();
            let mut compiled = Selection::default();
            select_prepared(
                &[super::super::types::EvaluatedParameter {
                    value,
                    ..Default::default()
                }],
                &axes,
                &mut compiled,
            );
            assert_eq!(compiled.indices, result.indices);
            assert_eq!(compiled.weights, result.weights);
            assert_eq!(compiled.enabled, result.enabled);
        }
        let binding = vec![
            BindingAxis {
                id: Default::default(),
                samples: Default::default(),
                parameter_id: id.into(),
                keys: vec![0.]
            };
            80
        ];
        let result = select(
            &doc.preview().unwrap(),
            &[(id.into(), 0.)].into(),
            &binding,
            &mut scratch,
        );
        assert_eq!(result.indices, [0]);
        assert_eq!(result.weights, [1.]);
    }
}
