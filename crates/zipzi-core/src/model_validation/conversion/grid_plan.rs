//! Structural operations change one sampled dimension or permute all of them.
//! Store offsets per axis, never a Cartesian product of coordinates or weights.
use super::{ConversionControl, ConversionLimits, ConversionWork};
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

pub(crate) struct Weights {
    entries: [(usize, f32); 2],
    len: usize,
}
impl Weights {
    pub(crate) fn slice(&self) -> &[(usize, f32)] {
        &self.entries[..self.len]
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
        let single = |i| Weights {
            entries: [(i, 1.), (0, 0.)],
            len: 1,
        };
        match self {
            Self::Base => single(0),
            Self::Copy(i) => single(i),
            Self::Between(i, j, r) => {
                let t = (r.value - r.lo) / (r.hi - r.lo);
                if t == 0. {
                    single(i)
                } else {
                    Weights {
                        entries: [(i, 1. - t), (j, t)],
                        len: 2,
                    }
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
        // Inventories/provenance coexist with old and new coordinates. Each edit
        // changes at most one sampled dimension, hence at most two source slots.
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
        let cost = limits.check_grid(&dims, bytes_per_form)?;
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

    /// Offset sums fit because each is bounded by the checked old product.
    pub(crate) fn sources(&self) -> impl ExactSizeIterator<Item = Source> + '_ {
        (0..self.count).map(|mut slot| {
            let mut offset = 0;
            let mut source = self.origin;
            for map in &self.maps {
                let index = slot % map.len;
                slot /= map.len;
                match map.offsets.get(index) {
                    None => offset += index * map.stride,
                    Some(Source::Copy(i)) => offset += i,
                    Some(&other) => source = other,
                }
            }
            match source {
                Source::Base => Source::Base,
                Source::Copy(i) => Source::Copy(offset + i),
                Source::Between(i, j, t) => Source::Between(offset + i, offset + j, t),
            }
        })
    }

    /// For edits preserving the set of active axes each surviving row
    /// has one destination. Construct the entire inserted slice before
    /// taking any old row. Reordering swaps owned strings, without cloning.
    pub(crate) fn relocate<R>(
        &self,
        old: &[A],
        rows: &mut [R],
        control: &ConversionControl,
        mut take: impl FnMut(&mut R) -> R,
        coordinates: impl Fn(&mut R) -> &mut [String],
        mut interpolate: impl FnMut(&R, &R, Interval, Vec<String>) -> R,
    ) -> Result<Vec<R>, Status> {
        let mut order: Vec<_> = GridLayout::new(old).active().map(|a| a.id()).collect();
        let mut swaps = Vec::new();
        for (i, a) in GridLayout::new(&self.axes).active().enumerate() {
            if order[i] != a.id() {
                let j = order
                    .iter()
                    .position(|&id| id == a.id())
                    .expect("retained axis");
                order.swap(i, j);
                swaps.push((i, j));
            }
        }
        let mut slice = Vec::with_capacity(self.count.saturating_sub(rows.len()));
        if self.count > rows.len() {
            for (slot, source) in self.sources().enumerate() {
                if slot % 256 == 0 {
                    control.checkpoint()?;
                }
                if let Source::Between(lo, hi, r) = source {
                    slice.push(interpolate(&rows[lo], &rows[hi], r, self.coordinates(slot)));
                }
            }
        }
        let mut slice = slice.into_iter();
        // The builder owns this private working copy. Cancellation during a
        // move discards the entire candidate, including already moved rows.
        let mut next = Vec::with_capacity(self.count);
        for (slot, source) in self.sources().enumerate() {
            if slot % 256 == 0 {
                control.checkpoint()?;
            }
            next.push(match source {
                Source::Copy(i) => {
                    let mut row = take(&mut rows[i]);
                    for &(a, b) in &swaps {
                        coordinates(&mut row).swap(a, b);
                    }
                    row
                }
                Source::Between(..) => slice.next().expect("prepared interior sample"),
                Source::Base => unreachable!("relocation preserves axes"),
            });
        }
        Ok(next)
    }

    pub(crate) fn coordinates(&self, slot: usize) -> Vec<String> {
        GridLayout::new(&self.axes)
            .coordinates_at(slot)
            .map(|(_, s)| s.id.clone())
            .collect()
    }
}
