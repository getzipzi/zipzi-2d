//! Borrow the same Cartesian layout from an authoring binding or a definition.
//! Slot numbers are always local to the borrowed version.
use super::{Grid, GridAxis, ScalarCell};
use crate::{document::valid_uuid, BindingAxis, BindingSample, Status};
use std::collections::{BTreeMap, HashSet};

/// Structural dimensions are defined only by stable samples. A binding's
/// numeric playback keys are derived separately when admitting draft input.
pub trait GridDimension {
    fn id(&self) -> &str;
    fn assigned(&self) -> bool;
    fn samples(&self) -> &[BindingSample];
}

impl GridDimension for GridAxis {
    fn id(&self) -> &str {
        &self.id
    }
    fn assigned(&self) -> bool {
        !self.unassigned
    }
    fn samples(&self) -> &[BindingSample] {
        &self.samples
    }
}
impl GridDimension for BindingAxis {
    fn id(&self) -> &str {
        &self.id
    }
    fn assigned(&self) -> bool {
        !self.parameter_id.is_empty()
    }
    fn samples(&self) -> &[BindingSample] {
        &self.samples
    }
}

pub trait GridRow {
    fn samples(&self) -> &[String];
    fn numeric_keys(&self) -> &[f32] {
        &[]
    }
}
macro_rules! row {
    ($row:ty $(, $keys:ident)?) => {
        impl GridRow for $row {
            fn samples(&self) -> &[String] { &self.samples }
            $(fn numeric_keys(&self) -> &[f32] { &self.$keys })?
        }
    }
}
row!(crate::PartKeyform, keys);
row!(crate::WarpKeyform, keys);
row!(crate::RotationKeyform, keys);
row!(crate::BoneKeyform, keys);
row!(crate::GlueKeyform);
row!(ScalarCell);

pub struct GridLayout<'a, A>(&'a [A]);

impl<'a, A: GridDimension> GridLayout<'a, A> {
    pub fn new(axes: &'a [A]) -> Self {
        Self(axes)
    }

    pub fn active(&self) -> impl DoubleEndedIterator<Item = &'a A> + use<'a, A> {
        self.0.iter().filter(|a| a.assigned())
    }

    pub(crate) fn active_indexed(
        &self,
    ) -> impl DoubleEndedIterator<Item = (usize, &'a A)> + use<'a, A> {
        self.0.iter().enumerate().filter(|(_, a)| a.assigned())
    }

    pub fn slice_size(&self, axis: &str) -> Option<usize> {
        let a = self.active().find(|a| a.id() == axis)?;
        self.row_count().ok()?.checked_div(a.samples().len())
    }

    pub fn row_count(&self) -> Result<usize, Status> {
        checked_count(self.active().map(|a| a.samples().len()))
    }

    pub(crate) fn validate(&self, id: &str) -> Result<usize, Status> {
        if self.0.len() > 16 {
            return Err(Status::error("INVALID_BINDING", id));
        }
        let mut ids = HashSet::new();
        for axis in self.0 {
            if !valid_uuid(axis.id()) || !ids.insert(axis.id()) {
                return Err(Status::error("INVALID_AXIS_ID", axis.id()));
            }
            if (axis.assigned() && axis.samples().is_empty())
                || axis.samples().windows(2).any(|s| s[0].value >= s[1].value)
            {
                return Err(Status::error("INVALID_KEYS", axis.id()));
            }
            for s in axis.samples() {
                if !valid_uuid(&s.id) || !ids.insert(&s.id) || !s.value.is_finite() {
                    return Err(Status::error("INVALID_SAMPLE_ID", &s.id));
                }
            }
        }
        self.row_count()
    }

    /// For an admitted layout; the first active dimension varies fastest.
    pub fn coordinates(
        &self,
        slot: usize,
    ) -> Option<impl Iterator<Item = (&'a A, &'a BindingSample)> + use<'a, A>> {
        if slot >= self.row_count().ok()? {
            return None;
        }
        Some(self.coordinates_at(slot))
    }

    pub(crate) fn coordinates_at(
        &self,
        mut slot: usize,
    ) -> impl Iterator<Item = (&'a A, &'a BindingSample)> + use<'a, A> {
        self.active().map(move |a| {
            let i = slot % a.samples().len();
            slot /= a.samples().len();
            (a, &a.samples()[i])
        })
    }

    pub fn address(&self, slot: usize) -> Option<BTreeMap<String, String>> {
        Some(
            self.coordinates(slot)?
                .map(|(a, s)| (a.id().to_owned(), s.id.clone()))
                .collect(),
        )
    }

    pub fn indexed_address(&self, indices: &[usize]) -> Option<BTreeMap<String, String>> {
        if indices.len() != self.active().count() {
            return None;
        }
        let slot = self.index_slot(|i, _| Some(indices[i]))?;
        self.address(slot)
    }

    pub(crate) fn index_slot(
        &self,
        mut index: impl FnMut(usize, &A) -> Option<usize>,
    ) -> Option<usize> {
        let mut slot = None;
        let mut stride = 1usize;
        for (i, a) in self.active().enumerate() {
            let j = index(i, a)?;
            if j >= a.samples().len() {
                return None;
            }
            slot = Some(stride.checked_mul(j)?.checked_add(slot.unwrap_or(0))?);
            stride = stride.checked_mul(a.samples().len())?;
        }
        slot
    }

    fn matches(&self, slot: usize, row: &impl GridRow) -> bool {
        self.coordinates_at(slot)
            .map(|(_, s)| &s.id)
            .eq(row.samples())
    }

    pub fn resolve(
        &self,
        address: &BTreeMap<String, String>,
        rows: &[impl GridRow],
    ) -> Result<usize, Status> {
        let slot = self.resolve_address(address, rows.len())?;
        if !rows.get(slot).is_some_and(|r| self.matches(slot, r)) {
            return Err(Status::error("INVALID_GRID_ADDRESS", "Grid coordinate"));
        }
        Ok(slot)
    }

    pub fn resolve_address(
        &self,
        address: &BTreeMap<String, String>,
        cells: usize,
    ) -> Result<usize, Status> {
        let invalid = || Status::error("INVALID_GRID_ADDRESS", "Grid coordinate");
        if address.len() != self.active().count() || self.row_count()? != cells {
            return Err(invalid());
        }
        let mut error = None;
        let slot = self
            .index_slot(|_, a| {
                let Some(id) = address.get(a.id()) else {
                    error = Some(Status::error("MISSING_AXIS", a.id()));
                    return None;
                };
                let index = a.samples().iter().position(|s| s.id == *id);
                if index.is_none() {
                    error = Some(Status::error("MISSING_SAMPLE", id));
                }
                index
            })
            .ok_or_else(|| error.unwrap_or_else(invalid))?;
        Ok(slot)
    }

    /// Binding commands accept a set of IDs in any order. Resolve against
    /// this owner before checking the canonical order of its stored row.
    pub fn sample_slot(&self, ids: &[String], rows: &[impl GridRow]) -> Option<usize> {
        if ids.len() != self.active().count() || self.row_count().ok()? != rows.len() {
            return None;
        }
        let slot = self.index_slot(|_, a| a.samples().iter().position(|s| ids.contains(&s.id)))?;
        self.matches(slot, rows.get(slot)?).then_some(slot)
    }

    pub fn column_slot(&self, ids: &[String]) -> Option<usize> {
        if ids.len() != self.active().count() {
            return None;
        }
        self.index_slot(|_, a| a.samples().iter().position(|s| ids.contains(&s.id)))
    }

    pub fn sample_ids(&self, slot: usize) -> Option<Vec<String>> {
        Some(self.coordinates(slot)?.map(|(_, s)| s.id.clone()).collect())
    }

    pub fn ordered_slot(&self, samples: &[String]) -> Result<usize, Status> {
        self.index_slot(|i, a| {
            let id = samples.get(i)?;
            a.samples().iter().position(|s| s.id == *id)
        })
        .filter(|_| samples.len() == self.active().count())
        .ok_or_else(|| Status::error("INVALID_KEY_COMBINATION", "Grid coordinate"))
    }
}

fn checked_count(dimensions: impl Iterator<Item = usize>) -> Result<usize, Status> {
    let mut count = None;
    for n in dimensions {
        count = Some(
            n.checked_mul(count.unwrap_or(1))
                .ok_or_else(|| Status::error("INVALID_LENGTH", "Grid size overflow"))?,
        );
    }
    Ok(count.unwrap_or(0))
}

pub(crate) fn validate_cells(id: &str, table: &Grid<impl GridRow>) -> Result<(), Status> {
    let layout = GridLayout::new(&table.axes);
    if table.rows.len() != layout.validate(id)? {
        return Err(Status::error("INVALID_LENGTH", id));
    }
    for (slot, row) in table.rows.iter().enumerate() {
        if !row.numeric_keys().is_empty() || !layout.matches(slot, row) {
            return Err(Status::error("INVALID_KEY_COMBINATION", id));
        }
    }
    Ok(())
}

impl GridLayout<'_, BindingAxis> {
    pub fn scene_slot(&self, ids: &[String], track: &crate::SceneTrack) -> Option<usize> {
        use crate::SceneTrack::*;
        match track {
            Part { keyforms, .. } => self.sample_slot(ids, keyforms),
            Bone { keyforms, .. } => self.sample_slot(ids, keyforms),
            Rotation { keyforms, .. } => self.sample_slot(ids, keyforms),
            Warp { keyforms, .. } => self.sample_slot(ids, keyforms),
        }
    }

    /// Resolve candidate dimensions with the same axis edit as the binding
    /// command. No payloads are built while the timeline is choosing a cell.
    pub fn preview_insertions(
        &self,
        insertions: impl IntoIterator<Item = crate::document::GridOperation>,
    ) -> Result<(Vec<usize>, usize), Status> {
        use crate::model_validation::conversion::grid_plan::edit_axes;
        let mut axes = self.0.to_vec();
        for op in insertions {
            if !matches!(op, crate::document::GridOperation::InsertSample { .. }) {
                return Err(Status::error(
                    "INVALID_GRID_OPERATION",
                    "Expected insertion",
                ));
            }
            edit_axes(&mut axes, op)?;
        }
        let dims: Vec<_> = GridLayout::new(&axes)
            .active()
            .map(|a| a.samples.len())
            .collect();
        let count = checked_count(dims.iter().copied())?;
        Ok((dims, count))
    }
}
