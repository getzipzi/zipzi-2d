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
pub(crate) use selection::Selection as GridScratch;
use std::collections::{BTreeMap, HashSet};
use zipzi_contract::function::{FunctionDef, FunctionGraph, GridAxis, MeshGrid, ScalarGrid, Unit};

/// A source address is independent of the currently displayed axis order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridPoint {
    pub function_id: String,
    pub output_id: String,
    pub samples: BTreeMap<String, String>,
}

impl GridPoint {
    /// Resolve a stable address against this exact graph. Never retain the
    /// resulting slot across an axis reorder or a sample insertion.
    pub fn resolve_slot(&self, graph: &FunctionGraph) -> Result<usize, Status> {
        macro_rules! resolve {
            ($grid:expr) => {
                self.slot(&$grid.output_id, &$grid.axes, &$grid.keyforms, |form| {
                    &form.samples
                })
            };
        }
        match graph.functions.get(&self.function_id) {
            Some(FunctionDef::ScalarGrid(grid)) => {
                self.slot(ScalarGrid::OUTPUT, &grid.axes, &grid.cells, |c| &c.samples)
            }
            Some(FunctionDef::MeshGrid(grid)) => resolve!(grid),
            Some(FunctionDef::PartGrid(grid)) => resolve!(grid),
            Some(FunctionDef::GlueGrid(grid)) => resolve!(grid),
            Some(FunctionDef::WarpGrid(grid)) => resolve!(grid),
            Some(FunctionDef::RotationGrid(grid)) => resolve!(grid),
            Some(FunctionDef::BoneGrid(grid)) => resolve!(grid),
            _ => Err(Status::error("MISSING_FUNCTION", &self.function_id)),
        }
    }

    pub fn resolve_mut<'a>(
        &self,
        graph: &'a mut FunctionGraph,
    ) -> Result<&'a mut MeshKeyform, Status> {
        let Some(FunctionDef::MeshGrid(grid)) = graph.functions.get_mut(&self.function_id) else {
            return Err(Status::error("MISSING_FUNCTION", &self.function_id));
        };
        let slot = self.slot(&grid.output_id, &grid.axes, &grid.keyforms, |form| {
            &form.samples
        })?;
        Ok(&mut grid.keyforms[slot])
    }

    fn slot<K>(
        &self,
        output: &str,
        axes: &[GridAxis],
        cells: &[K],
        samples: impl Fn(&K) -> &[String],
    ) -> Result<usize, Status> {
        let active = axes.iter().filter(|a| !a.unassigned).count();
        if output != self.output_id || active == 0 || self.samples.len() != active {
            return Err(Status::error("INVALID_GRID_ADDRESS", &self.output_id));
        }
        let mut slot = 0usize;
        for axis in axes.iter().rev().filter(|a| !a.unassigned) {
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
        cells
            .get(slot)
            .map(samples)
            .filter(|ids| {
                ids.len() == active
                    && axes
                        .iter()
                        .filter(|a| !a.unassigned)
                        .zip(ids.iter())
                        .all(|(axis, sample)| self.samples.get(&axis.id) == Some(sample))
            })
            .map(|_| slot)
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

pub(crate) const MAX_SCALAR_CELLS: usize = 65_536;

pub(crate) fn validate_scalar_grid(id: &str, grid: &ScalarGrid) -> Result<(), Status> {
    if !matches!(grid.unit, Unit::Control | Unit::Ratio | Unit::Weight) {
        return Err(Status::error("INCOMPATIBLE_FUNCTION_OUTPUT", id));
    }
    if grid.cells.len() > MAX_SCALAR_CELLS {
        return Err(Status::error("RESOURCE_LIMIT", id));
    }
    validate_cells(id, &grid.axes, &grid.cells, |cell| (&[], &cell.samples))?;
    if grid.cells.iter().any(|c| {
        !c.value.is_finite() || grid.unit == Unit::Weight && !(0. ..=1.).contains(&c.value)
    }) {
        return Err(Status::error("INVALID_GRID_VALUE", id));
    }
    Ok(())
}

#[derive(Debug)]
pub(crate) struct ScalarSelection(Vec<(usize, Vec<f32>)>);

impl ScalarSelection {
    pub(crate) fn new(grid: &ScalarGrid) -> Self {
        Self(
            grid.axes
                .iter()
                .enumerate()
                .filter(|(_, a)| !a.unassigned)
                .map(|(index, a)| (index, a.samples.iter().map(|s| s.value).collect()))
                .collect(),
        )
    }
    pub(crate) fn sample(
        &self,
        grid: &ScalarGrid,
        out: &mut GridScratch,
        input: impl Fn(&str) -> f32,
    ) -> Option<f32> {
        if self.0.is_empty() {
            return None;
        }
        // Pure calls have no host slider precision. Resolve exact keys even
        // at large magnitudes or when two samples are less than 1e-6 apart.
        selection::expand_grid(
            self.0.iter().map(|(i, keys)| {
                let value = input(&grid.axes[*i].id);
                let hi = keys.partition_point(|k| *k < value);
                let exact = keys.get(hi) == Some(&value);
                let outside = !exact && (hi == 0 || hi == keys.len());
                let (index, weight) = if exact {
                    (hi, 0.)
                } else if outside {
                    (0, 0.)
                } else {
                    (
                        hi - 1,
                        ((f64::from(value) - f64::from(keys[hi - 1]))
                            / (f64::from(keys[hi]) - f64::from(keys[hi - 1])))
                            as f32,
                    )
                };
                (
                    keys.len(),
                    crate::keyforms::KeySearchResult {
                        index: index as i32,
                        weight,
                        is_outside: outside,
                        needs_check: false,
                    },
                )
            }),
            out,
        );
        if !out.enabled {
            return None;
        }
        // Normalize the rounded Cartesian weights to preserve constant
        // tables and avoid a spurious overflow at the finite f32 limits.
        let mut sum = 0f64;
        let mut total = 0f64;
        for (&i, &w) in out.indices.iter().zip(&out.weights) {
            sum += f64::from(w) * f64::from(grid.cells[i].value);
            total += f64::from(w);
        }
        Some((sum / total) as f32)
    }
}

/// Validate and size before allocating. Only an interior coordinate has
/// an old interpolated value. Existing cells move without rewriting IDs.
pub(crate) fn insert_scalar_sample(
    id: &str,
    grid: &mut ScalarGrid,
    axis: &str,
    sample: BindingSample,
) -> Result<(), Status> {
    validate_scalar_grid(id, grid)?;
    let invalid = || Status::error("INVALID_KEYS", axis);
    let position = grid
        .axes
        .iter()
        .position(|a| a.id == axis && !a.unassigned)
        .ok_or_else(|| Status::error("MISSING_AXIS", axis))?;
    let keys = &grid.axes[position].samples;
    let hi = keys.partition_point(|s| s.value < sample.value);
    if !sample.value.is_finite() || hi == 0 || hi == keys.len() || keys[hi].value == sample.value {
        return Err(invalid());
    }
    let count = grid.cells.len() / keys.len();
    if grid.cells.len() + count > MAX_SCALAR_CELLS {
        return Err(Status::error("RESOURCE_LIMIT", id));
    }
    let active = grid.axes[..position].iter().filter(|a| !a.unassigned);
    let index = active.clone().count();
    let stride = active.map(|a| a.samples.len()).product::<usize>();
    let block = stride * keys.len();
    let fraction = (f64::from(sample.value) - f64::from(keys[hi - 1].value))
        / (f64::from(keys[hi].value) - f64::from(keys[hi - 1].value));
    let mut cells = Vec::with_capacity(grid.cells.len() + count);
    let mut old = std::mem::take(&mut grid.cells).into_iter();
    let split = hi * stride;
    // Finish the whole new slice before moving any cell of the upper
    // neighbor. The faster axes contribute one contiguous row each.
    while !old.as_slice().is_empty() {
        cells.extend(old.by_ref().take(split));
        let lower = cells.len() - stride;
        for (offset, cell) in old.as_slice()[..stride].iter().enumerate() {
            let mut next = cell.clone();
            next.samples[index] = sample.id.clone();
            let v = f64::from(cells[lower + offset].value);
            next.value = (v + (f64::from(cell.value) - v) * fraction) as f32;
            cells.push(next);
        }
        cells.extend(old.by_ref().take(block - split));
    }
    grid.axes[position].samples.insert(hi, sample);
    grid.cells = cells;
    validate_scalar_grid(id, grid)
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
        validate_mesh_keyform_payload(id, grid.vertex_ids.len(), form).into_result()?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use zipzi_contract::{
        function::OrdinaryGrid,
        model::{BoneKeyform, GlueKeyform, PartKeyform, RotationKeyform, WarpKeyform},
    };

    #[test]
    fn six_grid_payloads_share_addressing_and_selection() {
        let axis = |prefix: &str, unassigned| GridAxis {
            id: prefix.into(),
            unassigned,
            samples: (0..=1)
                .map(|i| BindingSample {
                    id: format!("{prefix}{i}"),
                    value: i as f32,
                })
                .collect(),
        };
        let mut graph = FunctionGraph::default();
        let mut address = GridPoint {
            function_id: String::new(),
            output_id: "value".into(),
            samples: BTreeMap::from([("x".into(), "x0".into()), ("y".into(), "y1".into())]),
        };
        for reverse in [false, true] {
            let mut axes = vec![axis("x", false), axis("pending", true), axis("y", false)];
            if reverse {
                axes.reverse();
            }
            let cells = (0..4)
                .map(|i| {
                    vec![
                        axes[0].samples[i % 2].id.clone(),
                        axes[2].samples[i / 2].id.clone(),
                    ]
                })
                .collect::<Vec<_>>();
            let prepared = [0usize, 2].map(|i| SelectionAxis {
                parameter: usize::from(axes[i].id == "y"),
                keys: vec![0., 1.],
                epsilon: 0.001,
            });
            let mut selection = selection::Selection::default();
            selection::select_prepared_with(&prepared, &mut selection, |slot| [0.25, 0.75][slot]);
            assert!(selection.enabled);
            let mut insert = |id: &str, def| {
                graph.functions.insert(id.into(), def);
            };
            insert(
                "mesh",
                FunctionDef::MeshGrid(MeshGrid {
                    output_id: "value".into(),
                    axes: axes.clone(),
                    vertex_ids: vec![],
                    keyforms: cells
                        .iter()
                        .map(|samples| MeshKeyform {
                            samples: samples.clone(),
                            ..Default::default()
                        })
                        .collect(),
                }),
            );
            macro_rules! ordinary {
                ($id:literal,$kind:ident,$form:ident) => {
                    insert(
                        $id,
                        FunctionDef::$kind(OrdinaryGrid {
                            output_id: "value".into(),
                            axes: axes.clone(),
                            keyforms: cells
                                .iter()
                                .map(|samples| $form {
                                    samples: samples.clone(),
                                    ..Default::default()
                                })
                                .collect(),
                        }),
                    );
                };
            }
            ordinary!("part", PartGrid, PartKeyform);
            ordinary!("bone", BoneGrid, BoneKeyform);
            ordinary!("warp", WarpGrid, WarpKeyform);
            ordinary!("rotation", RotationGrid, RotationKeyform);
            insert(
                "glue",
                FunctionDef::GlueGrid(OrdinaryGrid {
                    output_id: "value".into(),
                    axes: axes.clone(),
                    keyforms: cells
                        .iter()
                        .map(|samples| GlueKeyform {
                            samples: samples.clone(),
                            intensity: 1.,
                        })
                        .collect(),
                }),
            );
            for id in graph.functions.keys() {
                address.function_id = id.clone();
                let slot = address.resolve_slot(&graph).unwrap();
                assert_eq!(slot, if reverse { 1 } else { 2 });
                let index = selection.indices.iter().position(|s| *s == slot).unwrap();
                assert_eq!(selection.weights[index], 0.75 * 0.75);
                let mut missing = address.clone();
                missing.samples.insert("x".into(), "deleted".into());
                assert_eq!(
                    missing.resolve_slot(&graph).unwrap_err().code,
                    "MISSING_SAMPLE"
                );
            }
        }
    }
}
