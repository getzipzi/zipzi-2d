//! Each destination coordinate resolves directly against the previous grid.
//! Store offsets per axis, never a Cartesian product of coordinates or weights.
use super::{ConversionLimits, ConversionWork};
use crate::{
    document::{valid_uuid, GridOperation},
    function::{GridAxis, GridDimension, GridLayout},
    BindingAxis, BindingSample, Status,
};
use std::collections::HashMap;

pub(crate) trait EditableAxis: GridDimension {
    fn samples_mut(&mut self) -> &mut Vec<BindingSample>;
}
impl EditableAxis for GridAxis {
    fn samples_mut(&mut self) -> &mut Vec<BindingSample> {
        &mut self.samples
    }
}
impl EditableAxis for BindingAxis {
    fn samples_mut(&mut self) -> &mut Vec<BindingSample> {
        &mut self.samples
    }
}

pub(crate) enum Change {
    Reorder,
    Insert(usize, f32),
    InsertMany,
    Move,
    Delete(usize, f32),
}

/// Only bindings own parameter assignment and reduction. Those operations
/// prepare their target axes separately, then use the same source planner.
pub(crate) fn edit_axes<A: EditableAxis>(
    axes: &mut [A],
    operation: GridOperation,
) -> Result<Change, Status> {
    use GridOperation::*;
    let sample_index = |id: &str| {
        axes.iter()
            .enumerate()
            .find_map(|(i, a)| a.samples().iter().position(|s| s.id == id).map(|j| (i, j)))
            .ok_or_else(|| Status::error("MISSING_SAMPLE", id))
    };
    match operation {
        ReorderAxes { axis_ids } => {
            if axis_ids.len() != axes.len() {
                return Err(Status::error(
                    "INVALID_AXIS_ORDER",
                    "Every axis is required",
                ));
            }
            for (i, id) in axis_ids.iter().enumerate() {
                let j = axes
                    .iter()
                    .position(|a| a.id() == id)
                    .ok_or_else(|| Status::error("MISSING_AXIS", id))?;
                if j < i {
                    return Err(Status::error("DUPLICATE_AXIS", id));
                }
                axes.swap(i, j);
            }
            Ok(Change::Reorder)
        }
        InsertSamples { samples } => {
            if samples.is_empty() {
                return Err(Status::error("INVALID_KEYS", "No samples"));
            }
            for crate::document::GridInsertion { axis_id, sample } in samples {
                edit_axes(
                    axes,
                    InsertSample {
                        axis_id,
                        id: sample.id,
                        value: sample.value,
                    },
                )?;
            }
            Ok(Change::InsertMany)
        }
        InsertSample { axis_id, id, value } => {
            let i = axes
                .iter()
                .position(|a| a.id() == axis_id)
                .ok_or_else(|| Status::error("MISSING_AXIS", &axis_id))?;
            if !valid_uuid(&id)
                || axes
                    .iter()
                    .any(|a| a.id() == id || a.samples().iter().any(|s| s.id == id))
            {
                return Err(Status::error("DUPLICATE_ID", id));
            }
            if !value.is_finite() {
                return Err(Status::error("INVALID_KEYS", axis_id));
            }
            let samples = axes[i].samples_mut();
            let j = samples.partition_point(|s| s.value < value);
            if samples.get(j).is_some_and(|s| s.value == value) {
                return Err(Status::error("DUPLICATE_KEY", axis_id));
            }
            samples.insert(j, BindingSample { id, value });
            Ok(Change::Insert(i, value))
        }
        MoveSample { sample_id, value } => {
            let (i, j) = sample_index(&sample_id)?;
            let samples = axes[i].samples_mut();
            samples[j].value = value;
            samples.sort_by(|a, b| a.value.total_cmp(&b.value));
            Ok(Change::Move)
        }
        DeleteSample { sample_id } => {
            let (i, j) = sample_index(&sample_id)?;
            if axes[i].assigned() && axes[i].samples().len() == 1 {
                return Err(Status::error("AXIS_REDUCTION_REQUIRED", axes[i].id()));
            }
            let removed = axes[i].samples_mut().remove(j);
            Ok(Change::Delete(i, removed.value))
        }
        _ => Err(Status::error(
            "INVALID_GRID_OPERATION",
            "Port change requires a binding",
        )),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Interval {
    pub lo: f32,
    pub hi: f32,
    pub value: f32,
}

#[derive(Clone, Copy)]
pub(crate) enum Source {
    Base,
    Copy(usize),
    Between(usize, usize, Interval),
}

/// No snapping. At an endpoint or outside the old domain use the nearest row.
pub(super) fn segment(samples: &[BindingSample], value: f32) -> Result<Source, Status> {
    let last = samples
        .len()
        .checked_sub(1)
        .ok_or_else(|| Status::error("INVALID_KEYS", "Cannot sample an empty axis"))?;
    let hi = samples.partition_point(|s| s.value < value).min(last);
    if hi == 0 || samples[hi].value <= value {
        return Ok(Source::Copy(hi));
    }
    Ok(Source::Between(
        hi - 1,
        hi,
        Interval {
            lo: samples[hi - 1].value,
            hi: samples[hi].value,
            value,
        },
    ))
}

pub(crate) enum Weights {
    Single([(usize, f32); 1]),
    Pair([(usize, f32); 2]),
    Product(Vec<(usize, f32)>),
}
impl Weights {
    pub(crate) fn slice(&self) -> &[(usize, f32)] {
        match self {
            Self::Single(v) => v,
            Self::Pair(v) => v,
            Self::Product(v) => v,
        }
    }
}

/// The common one-dimensional operation does not allocate per sample.
/// Extra intervals occur only at intersections of new slices.
pub(crate) struct Cell {
    first: Source,
    extra: Vec<Source>,
}
impl Cell {
    pub(crate) fn weights(self) -> Weights {
        let first = self.first.weights();
        if self.extra.is_empty() {
            return first;
        }
        let mut product = first.slice().to_vec();
        for axis in self.extra {
            let weights = axis.weights();
            let old = product;
            product = Vec::with_capacity(old.len() * weights.slice().len());
            for &(offset, k) in weights.slice() {
                product.extend(old.iter().map(|&(i, w)| (i + offset, w * k)));
            }
        }
        Weights::Product(product)
    }
    pub(crate) fn scalar(&self, values: &[f32]) -> f32 {
        fn sample(values: &[f32], base: usize, first: Source, extra: &[Source]) -> f64 {
            let at = |i: usize| match extra.split_last() {
                Some((&axis, rest)) => sample(values, base + i, axis, rest),
                None => f64::from(values[base + i]),
            };
            match first {
                Source::Copy(i) => at(i),
                Source::Base => at(0),
                Source::Between(lo, hi, r) => {
                    let t = (f64::from(r.value) - f64::from(r.lo))
                        / (f64::from(r.hi) - f64::from(r.lo));
                    let a = at(lo);
                    a + (at(hi) - a) * t
                }
            }
        }
        sample(values, 0, self.first, &self.extra) as f32
    }
}
impl Source {
    fn offset(self, stride: usize) -> Self {
        match self {
            Self::Base => Self::Base,
            Self::Copy(i) => Self::Copy(i * stride),
            Self::Between(i, j, t) => Self::Between(i * stride, j * stride, t),
        }
    }
    pub(crate) fn weights(self) -> Weights {
        let single = |i| Weights::Single([(i, 1.)]);
        match self {
            Self::Base => single(0),
            Self::Copy(i) => single(i),
            Self::Between(i, j, r) => {
                let t = (r.value - r.lo) / (r.hi - r.lo);
                if t == 0. {
                    single(i)
                } else {
                    Weights::Pair([(i, 1. - t), (j, t)])
                }
            }
        }
    }
}

struct AxisMap {
    len: usize,
    stride: usize,
    // Unchanged sample order, including reordered axes, only needs a stride.
    offsets: Vec<Source>,
}

pub(crate) struct GridEditPlan<A> {
    pub axes: Vec<A>,
    pub count: usize,
    origin: Source,
    maps: Vec<AxisMap>,
}

impl<A: GridDimension> GridEditPlan<A> {
    /// A final reduction produces one temporary host value even though
    /// the new table has zero stored rows.
    pub(crate) fn ordinary(
        old: &[A],
        axes: Vec<A>,
        removed: Option<(String, f32)>,
        bytes_per_form: usize,
        limits: ConversionLimits,
    ) -> Result<(Self, ConversionWork), Status> {
        let dims: Vec<_> = GridLayout::new(&axes)
            .active()
            .map(|a| a.samples().len())
            .collect();
        // The provenance report retains all contributors. Count new interior
        // coordinates per dimension before allocating any Cartesian payload.
        let mut contributors = 1usize;
        for axis in GridLayout::new(&axes).active() {
            let n = axis.samples().len();
            let interpolated = if let Some(a) =
                GridLayout::new(old).active().find(|a| a.id() == axis.id())
            {
                if a.samples().len() >= n {
                    0
                } else {
                    let known: std::collections::HashSet<_> =
                        a.samples().iter().map(|s| &s.id).collect();
                    axis.samples()
                        .iter()
                        .filter(|s| {
                            !known.contains(&s.id)
                                && matches!(segment(a.samples(), s.value), Ok(Source::Between(..)))
                        })
                        .count()
                }
            } else {
                0
            };
            contributors = contributors.saturating_mul(n.saturating_add(interpolated));
        }
        let address_bytes = old
            .len()
            .max(axes.len())
            .checked_mul(80)
            .and_then(|n| n.checked_add(192))
            .and_then(|n| n.checked_mul(8))
            .ok_or_else(|| Status::error("AUTHORING_CAPACITY_OVERFLOW", "Conversion addresses"))?;
        let bytes_per_form = bytes_per_form
            .checked_add(address_bytes)
            .ok_or_else(|| Status::error("AUTHORING_CAPACITY_OVERFLOW", "Conversion payload"))?;
        let mut cost = limits.check_grid(&dims, bytes_per_form)?;
        let additional = contributors.saturating_sub(2 * cost.sample_combinations);
        if additional > 0 {
            cost = limits.check_conversion(
                cost.sample_combinations,
                cost.payload_bytes
                    .saturating_add(additional.saturating_mul(address_bytes / 8)),
            )?;
        }
        GridLayout::new(&axes).validate("Binding grid")?;
        let plan = Self::new(old, axes, removed, cost.sample_combinations)?;
        Ok((plan, cost))
    }

    /// Both layouts have been admitted and sized before any payload allocation.
    pub(crate) fn new(
        old: &[A],
        axes: Vec<A>,
        removed: Option<(String, f32)>,
        count: usize,
    ) -> Result<Self, Status> {
        let before = GridLayout::new(old);
        let after = GridLayout::new(&axes);
        let mut strides = HashMap::new();
        let mut stride = 1usize;
        let mut origin = Source::Base;
        for a in before.active() {
            strides.insert(a.id(), (a, stride));
            if let Some((_, value)) = removed.as_ref().filter(|(id, _)| id == a.id()) {
                origin = segment(a.samples(), *value)?.offset(stride);
            } else if matches!(origin, Source::Base) {
                origin = Source::Copy(0);
            }
            stride = stride
                .checked_mul(a.samples().len())
                .ok_or_else(|| Status::error("AUTHORING_CAPACITY_OVERFLOW", a.id()))?;
        }
        let mut maps = Vec::new();
        for target in after.active() {
            let mut map = AxisMap {
                len: target.samples().len(),
                stride: 0,
                offsets: vec![],
            };
            if let Some(&(a, stride)) = strides.get(target.id()) {
                map.stride = stride;
                if !a
                    .samples()
                    .iter()
                    .map(|s| &s.id)
                    .eq(target.samples().iter().map(|s| &s.id))
                {
                    let indices: HashMap<_, _> = a
                        .samples()
                        .iter()
                        .enumerate()
                        .map(|(i, s)| (&s.id, i))
                        .collect();
                    map.offsets = target
                        .samples()
                        .iter()
                        .map(|s| {
                            let source = match indices.get(&s.id) {
                                Some(&i) => Source::Copy(i),
                                None => segment(a.samples(), s.value)?,
                            };
                            Ok(source.offset(stride))
                        })
                        .collect::<Result<_, Status>>()?;
                }
            }
            maps.push(map);
        }
        Ok(Self {
            axes,
            count,
            origin,
            maps,
        })
    }

    pub(crate) fn max_contributors(&self) -> usize {
        let count = self
            .maps
            .iter()
            .filter(|m| m.offsets.iter().any(|s| matches!(s, Source::Between(..))))
            .count()
            + usize::from(matches!(self.origin, Source::Between(..)));
        1usize << count
    }

    /// Offset sums fit because each is bounded by the checked old product.
    pub(crate) fn sources(&self) -> impl ExactSizeIterator<Item = Cell> + '_ {
        (0..self.count).map(|mut slot| {
            let mut offset = 0;
            let mut source = self.origin;
            let mut extra = Vec::new();
            for map in &self.maps {
                let index = slot % map.len;
                slot /= map.len;
                match map.offsets.get(index) {
                    None => offset += index * map.stride,
                    Some(Source::Copy(i)) => offset += i,
                    Some(&other) if matches!(source, Source::Between(..)) => extra.push(other),
                    Some(&other) => source = other,
                }
            }
            let first = match source {
                Source::Base => Source::Base,
                Source::Copy(i) => Source::Copy(offset + i),
                Source::Between(i, j, t) => Source::Between(offset + i, offset + j, t),
            };
            Cell { first, extra }
        })
    }

    pub(crate) fn coordinates(&self, slot: usize) -> Vec<String> {
        GridLayout::new(&self.axes)
            .coordinates_at(slot)
            .map(|(_, s)| s.id.clone())
            .collect()
    }
}
