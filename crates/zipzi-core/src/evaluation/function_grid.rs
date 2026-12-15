//! A grid use binds definition-local axes to the controls of a particular
//! character. Only the derived numeric keys and sampling precision are cached.
use super::{parameters, prepared::SelectionAxis, selection, PreviewValues};
use crate::document::{valid_uuid, GridOperation};
use crate::model_validation::{
    bindings::validate_mesh_keyform_payload, conversion::lattice::Lattice,
};
use crate::state::{ConversionControl, ConversionLimits};
use crate::{
    Appearance, BindingAxis, BindingSample, MeshKeyform, Parameter, ParameterKind, Status, Vec2,
};
use std::collections::{BTreeMap, HashSet};
use zipzi_contract::function::{FunctionDef, FunctionGraph, GridAxis, MeshGrid};

/// A source address is independent of the currently displayed axis order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridPoint {
    pub function_id: String,
    pub output_id: String,
    pub samples: BTreeMap<String, String>,
}

impl GridPoint {
    /// Resolve against the current definition, never against a cached slot.
    pub fn resolve_mut<'a>(
        &self,
        graph: &'a mut FunctionGraph,
    ) -> Result<&'a mut MeshKeyform, Status> {
        let Some(FunctionDef::MeshGrid(grid)) = graph.functions.get_mut(&self.function_id) else {
            return Err(Status::error("MISSING_FUNCTION", &self.function_id));
        };
        let active = grid.axes.iter().filter(|a| !a.unassigned).count();
        if grid.output_id != self.output_id || active == 0 || self.samples.len() != active {
            return Err(Status::error("INVALID_GRID_ADDRESS", &self.output_id));
        }
        let mut slot = 0usize;
        for axis in grid.axes.iter().rev().filter(|a| !a.unassigned) {
            let sample = self
                .samples
                .get(&axis.id)
                .ok_or_else(|| Status::error("MISSING_AXIS", &axis.id))?;
            let index = axis
                .samples
                .iter()
                .position(|s| s.id == *sample)
                .ok_or_else(|| Status::error("MISSING_SAMPLE", sample))?;
            slot = slot
                .checked_mul(axis.samples.len())
                .and_then(|n| n.checked_add(index))
                .ok_or_else(|| Status::error("INVALID_GRID_ADDRESS", &self.output_id))?;
        }
        grid.keyforms
            .get_mut(slot)
            .filter(|form| {
                form.samples.len() == active
                    && grid
                        .axes
                        .iter()
                        .filter(|a| !a.unassigned)
                        .zip(&form.samples)
                        .all(|(axis, sample)| self.samples.get(&axis.id) == Some(sample))
            })
            .ok_or_else(|| Status::error("INVALID_GRID_ADDRESS", &self.output_id))
    }
}

/// Mesh-local result before scene hierarchy and BlendShape contributions.
#[derive(Debug, PartialEq)]
pub struct MeshSample {
    pub positions: Vec<Vec2>,
    pub appearance: Appearance,
    pub draw_order: f32,
    pub enabled: bool,
}

pub(crate) fn validate_grid(id: &str, grid: &MeshGrid) -> Result<(), Status> {
    if grid.output_id.is_empty() {
        return Err(Status::error("INVALID_BINDING", id));
    }
    // A mesh awaiting generation can have an empty layout. Payloads must still match.
    if grid.vertex_ids.iter().collect::<HashSet<_>>().len() != grid.vertex_ids.len() {
        return Err(Status::error("INVALID_VERTEX_IDS", id));
    }
    validate_cells(id, &grid.axes, &grid.keyforms, |form| {
        (&form.keys, &form.samples)
    })?;
    for form in &grid.keyforms {
        let status = validate_mesh_keyform_payload(id, grid.vertex_ids.len(), form);
        if !status.is_ok() {
            return Err(status);
        }
    }
    Ok(())
}

pub(crate) fn validate_cells<K>(
    id: &str,
    axes: &[GridAxis],
    forms: &[K],
    coordinates: impl Fn(&K) -> (&[f32], &[String]),
) -> Result<(), Status> {
    if axes.len() > 16 {
        return Err(Status::error("INVALID_BINDING", id));
    }
    let mut ids = HashSet::new();
    let active = axes.iter().filter(|a| !a.unassigned).collect::<Vec<_>>();
    let mut count = usize::from(!active.is_empty());
    for axis in axes {
        if !valid_uuid(&axis.id) || !ids.insert(&axis.id) {
            return Err(Status::error("INVALID_AXIS_ID", &axis.id));
        }
        if (!axis.unassigned && axis.samples.is_empty())
            || axis
                .samples
                .windows(2)
                .any(|pair| pair[0].value >= pair[1].value)
        {
            return Err(Status::error("INVALID_KEYS", &axis.id));
        }
        for sample in &axis.samples {
            if !valid_uuid(&sample.id) || !ids.insert(&sample.id) || !sample.value.is_finite() {
                return Err(Status::error("INVALID_SAMPLE_ID", &sample.id));
            }
        }
        if !axis.unassigned {
            count = count
                .checked_mul(axis.samples.len())
                .ok_or_else(|| Status::error("INVALID_LENGTH", id))?;
        }
    }
    if forms.len() != count {
        return Err(Status::error("INVALID_LENGTH", id));
    }
    for (mut slot, form) in forms.iter().enumerate() {
        let (keys, samples) = coordinates(form);
        if !keys.is_empty() || samples.len() != active.len() {
            return Err(Status::error("INVALID_KEY_COMBINATION", id));
        }
        for (axis, sample) in active.iter().zip(samples) {
            if axis.samples[slot % axis.samples.len()].id != *sample {
                return Err(Status::error("INVALID_KEY_COMBINATION", id));
            }
            slot /= axis.samples.len();
        }
    }
    Ok(())
}

/// Prepared numeric selection for one mesh application. Definition data stays borrowed.
pub struct PreparedMeshGrid<'a> {
    id: &'a str,
    grid: &'a MeshGrid,
    inputs: Vec<Parameter>,
    axes: Vec<SelectionAxis>,
    mesh: &'a crate::Mesh,
    base_order: f32,
}

impl<'a> PreparedMeshGrid<'a> {
    pub(crate) fn bind(
        id: &'a str,
        grid: &'a MeshGrid,
        inputs: Vec<Parameter>,
        mesh: &'a crate::Mesh,
        base_order: f32,
    ) -> Result<Self, Status> {
        let mut axes = Vec::with_capacity(inputs.len());
        let mut controls = HashSet::new();
        for (i, (axis, input)) in grid
            .axes
            .iter()
            .filter(|a| !a.unassigned)
            .zip(&inputs)
            .enumerate()
        {
            if input.kind != ParameterKind::Normal || !controls.insert(&input.id) {
                return Err(Status::error("INVALID_GRID_INPUT", &input.id));
            }
            let keys = axis.samples.iter().map(|s| s.value).collect::<Vec<_>>();
            crate::model_validation::conversion::check_keys(input, &keys)?;
            axes.push(SelectionAxis {
                parameter: i,
                keys,
                epsilon: 0.1f32.powi(input.decimal_places),
            });
        }
        Ok(Self {
            id,
            grid,
            inputs,
            axes,
            mesh,
            base_order,
        })
    }

    fn values(&self, preview: &PreviewValues) -> Result<Vec<f32>, Status> {
        self.inputs
            .iter()
            .map(|p| {
                let v = preview.get(&p.id).copied().unwrap_or(p.default_value);
                if !v.is_finite() {
                    return Err(Status::error("NON_FINITE", &p.id));
                }
                Ok(parameters::normalize(&p.into(), v).0)
            })
            .collect()
    }

    pub fn sample(&self, preview: &PreviewValues) -> Result<MeshSample, Status> {
        let values = self.values(preview)?;
        if self.axes.is_empty() {
            return Ok(MeshSample {
                positions: self.mesh.base_positions.clone(),
                appearance: self.mesh.appearance,
                draw_order: self.base_order,
                enabled: true,
            });
        }
        let mut selected = selection::Selection::default();
        selection::select_prepared_with(&self.axes, &mut selected, |i| values[i]);
        let forms = &self.grid.keyforms;
        let mut positions = Vec::new();
        selection::blend_positions(&selected, |i| &forms[i].positions, &mut positions)?;
        Ok(MeshSample {
            positions,
            appearance: selection::blend_appearance(&selected, |i| forms[i].appearance),
            draw_order: selected
                .indices
                .iter()
                .zip(&selected.weights)
                .map(|(&i, w)| forms[i].draw_order.unwrap_or(self.base_order) * w)
                .sum(),
            enabled: selected.enabled,
        })
    }

    /// Interpolated and ambiguous locations have no implicit write target.
    pub fn locate(&self, preview: &PreviewValues) -> Result<Option<GridPoint>, Status> {
        let values = self.values(preview)?;
        if self.axes.is_empty() {
            return Ok(None);
        }
        let mut samples = BTreeMap::new();
        for (axis, prepared) in self
            .grid
            .axes
            .iter()
            .filter(|a| !a.unassigned)
            .zip(&self.axes)
        {
            let Some(index) = selection::stored_axis_index(
                &prepared.keys,
                values[prepared.parameter],
                prepared.epsilon,
            ) else {
                return Ok(None);
            };
            samples.insert(axis.id.clone(), axis.samples[index].id.clone());
        }
        Ok(Some(GridPoint {
            function_id: self.id.to_owned(),
            output_id: self.grid.output_id.clone(),
            samples,
        }))
    }

    pub fn insert_sample(
        &self,
        axis_id: &str,
        sample: BindingSample,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<MeshGrid, Status> {
        self.convert(
            GridOperation::InsertSample {
                axis_id: axis_id.to_owned(),
                id: sample.id,
                value: sample.value,
            },
            limits,
            control,
        )
    }

    pub fn reorder_axes(
        &self,
        axis_ids: Vec<String>,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<MeshGrid, Status> {
        self.convert(GridOperation::ReorderAxes { axis_ids }, limits, control)
    }

    // Structural resampling deliberately uses the same unsnapped interpolation
    // and admission limits as existing binding edits, not playback selection.
    fn convert(
        &self,
        op: GridOperation,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<MeshGrid, Status> {
        let mut inputs = self.inputs.iter();
        let old = self
            .grid
            .axes
            .iter()
            .map(|axis| BindingAxis {
                id: axis.id.clone(),
                parameter_id: if axis.unassigned {
                    String::new()
                } else {
                    inputs.next().unwrap().id.clone()
                },
                keys: axis.samples.iter().map(|s| s.value).collect(),
                samples: axis.samples.clone(),
            })
            .collect::<Vec<_>>();
        let bytes = self
            .grid
            .vertex_ids
            .len()
            .checked_mul(16)
            .and_then(|n| n.checked_add(1024))
            .ok_or_else(|| Status::error("AUTHORING_CAPACITY_OVERFLOW", self.id))?;
        let lattice = Lattice::convert(
            |id| self.inputs.iter().find(|p| p.id == id),
            &old,
            op,
            bytes,
            limits,
            control,
        )?;
        let keyforms = if self.axes.is_empty() {
            Vec::new()
        } else {
            lattice.mesh_forms(|i| &self.grid.keyforms[i], self.base_order, control)?
        };
        let grid = MeshGrid {
            output_id: self.grid.output_id.clone(),
            vertex_ids: self.grid.vertex_ids.clone(),
            axes: lattice
                .axes
                .into_iter()
                .map(|a| GridAxis {
                    unassigned: a.parameter_id.is_empty(),
                    id: a.id,
                    samples: a.samples,
                })
                .collect(),
            keyforms,
        };
        validate_grid(self.id, &grid)?;
        Ok(grid)
    }
}
