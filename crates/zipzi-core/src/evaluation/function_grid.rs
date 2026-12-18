//! A grid use binds definition-local axes to the controls of a particular
//! character. Only the derived numeric keys and sampling precision are cached.
use super::{parameters, prepared::SelectionAxis, selection, PreviewValues};
use crate::document::GridOperation;
use crate::function::{validate_cells, Grid, GridLayout, GridRow};
use crate::model_validation::{
    bindings::validate_mesh_keyform_payload,
    conversion::grid_plan::{edit_axes, GridEditPlan},
};
use crate::state::{ConversionControl, ConversionLimits};
use crate::{Appearance, BindingSample, Parameter, ParameterKind, Status, Vec2};
pub(crate) use selection::Selection as GridScratch;
use std::collections::{BTreeMap, HashSet};
use zipzi_contract::function::{FunctionDef, FunctionGraph, MeshGrid, ScalarCell, ScalarGrid};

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
                self.slot(&$grid.output_id, &$grid.table)
            };
        }
        match graph.functions.get(&self.function_id) {
            Some(FunctionDef::Table(t)) => {
                let c = t
                    .outputs
                    .get(&self.output_id)
                    .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", &self.output_id))?;
                GridLayout::new(&t.axes).resolve_address(&self.samples, c.cells())
            }
            Some(FunctionDef::ScalarGrid(grid)) => self.slot(ScalarGrid::OUTPUT, &grid.table),
            Some(FunctionDef::DeformGrid(grid)) => resolve!(grid),
            Some(FunctionDef::MeshGrid(grid)) => resolve!(grid),
            Some(FunctionDef::PartGrid(grid)) => resolve!(grid),
            Some(FunctionDef::GlueGrid(grid)) => resolve!(grid),
            Some(FunctionDef::WarpGrid(grid)) => resolve!(grid),
            Some(FunctionDef::RotationGrid(grid)) => resolve!(grid),
            Some(FunctionDef::BoneGrid(grid)) => resolve!(grid),
            _ => Err(Status::error("MISSING_FUNCTION", &self.function_id)),
        }
    }

    pub fn row_mut<'a, R: GridRow>(
        &self,
        function: &str,
        output: &str,
        table: &'a mut Grid<R>,
    ) -> Result<&'a mut R, Status> {
        if self.function_id != function {
            return Err(Status::error("MISSING_FUNCTION", &self.function_id));
        }
        let slot = self.slot(output, table)?;
        Ok(&mut table.rows[slot])
    }

    fn slot(&self, output: &str, table: &Grid<impl GridRow>) -> Result<usize, Status> {
        if output != self.output_id {
            return Err(Status::error("INVALID_GRID_ADDRESS", &self.output_id));
        }
        GridLayout::new(&table.axes).resolve(&self.samples, &table.rows)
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
    if grid.table.rows.len() > MAX_SCALAR_CELLS {
        return Err(Status::error("RESOURCE_LIMIT", id));
    }
    validate_cells(id, &grid.table)?;
    if grid.table.rows.iter().any(|c| !grid.unit.accepts(c.value)) {
        return Err(Status::error("INVALID_GRID_VALUE", id));
    }
    Ok(())
}

pub(super) fn exact_segment<T>(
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

pub(super) fn deform_selection(
    grid: &crate::function::OrdinaryGrid<crate::function::DeformCell>,
    args: &crate::function::Arguments,
) -> GridScratch {
    let mut sel = GridScratch::default();
    selection::expand_grid(
        grid.table
            .axes
            .iter()
            .map(|a| exact_segment(&a.samples, args[&a.id], |s| s.value)),
        &mut sel,
    );
    sel
}

#[derive(Debug)]
pub(crate) struct ScalarSelection(Vec<(usize, Vec<f32>)>);

impl ScalarSelection {
    pub(crate) fn new(grid: &ScalarGrid) -> Self {
        Self(
            GridLayout::new(&grid.table.axes)
                .active_indexed()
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
                let value = input(&grid.table.axes[*i].id);
                exact_segment(keys, value, |x| *x)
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
            sum += f64::from(w) * f64::from(grid.table.rows[i].value);
            total += f64::from(w);
        }
        Some((sum / total) as f32)
    }
}

/// Scalar calls have no host parameter or base shape. Only an interior
/// insertion can synthesize a value. All other rows retain their payload.
pub(crate) fn edit_scalar_grid(
    control: &ConversionControl,
    id: &str,
    grid: &mut ScalarGrid,
    op: GridOperation,
) -> Result<(), Status> {
    validate_scalar_grid(id, grid)?;
    let old = &mut grid.table;
    let layout = GridLayout::new(&old.axes);
    match &op {
        GridOperation::InsertSample { axis_id, value, .. } => {
            let a = layout
                .active()
                .find(|a| a.id == *axis_id)
                .ok_or_else(|| Status::error("MISSING_AXIS", axis_id))?;
            if *value <= a.samples[0].value
                || *value >= a.samples.last().unwrap().value
                || a.samples.iter().any(|s| s.value == *value)
            {
                return Err(Status::error("INVALID_KEYS", axis_id));
            }
        }
        GridOperation::DeleteSample { sample_id } | GridOperation::MoveSample { sample_id, .. } => {
            if !layout
                .active()
                .any(|a| a.samples.iter().any(|s| s.id == *sample_id))
            {
                return Err(Status::error("MISSING_SAMPLE", sample_id));
            }
        }
        GridOperation::ReorderAxes { .. } => {}
        _ => return Err(Status::error("INVALID_GRID_OPERATION", id)),
    }
    let mut axes = old.axes.clone();
    edit_axes(&mut axes, op)?;
    let count = GridLayout::new(&axes).validate(id)?;
    if count > MAX_SCALAR_CELLS {
        return Err(Status::error("RESOURCE_LIMIT", id));
    }
    if axes == old.axes {
        return Ok(());
    }
    let plan = GridEditPlan::new(&old.axes, axes, None, count)?;
    let rows = plan.relocate(
        &old.axes,
        &mut old.rows,
        control,
        |row| ScalarCell {
            samples: std::mem::take(&mut row.samples),
            value: row.value,
        },
        |row| &mut row.samples,
        |lo, hi, r, samples| {
            let t = (f64::from(r.value) - f64::from(r.lo)) / (f64::from(r.hi) - f64::from(r.lo));
            let v = f64::from(lo.value);
            ScalarCell {
                samples,
                value: (v + (f64::from(hi.value) - v) * t) as f32,
            }
        },
    )?;
    *old = Grid {
        axes: plan.axes,
        rows,
    };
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
    validate_cells(id, &grid.table)?;
    for form in &grid.table.rows {
        validate_mesh_keyform_payload(id, grid.vertex_ids.len(), form).into_result()?;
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
        for (i, (axis, input)) in GridLayout::new(&grid.table.axes)
            .active()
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
        let forms = &self.grid.table.rows;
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
        for (axis, prepared) in GridLayout::new(&self.grid.table.axes)
            .active()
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
        control.checkpoint()?;
        let old = &self.grid.table.axes;
        let mut axes = old.clone();
        // The existing binding was admitted at bind time. Only a new
        // coordinate needs to be checked against this call's input domain.
        if let GridOperation::InsertSample { axis_id, value, .. } = &op {
            if let Some((_, input)) = GridLayout::new(old)
                .active()
                .zip(&self.inputs)
                .find(|(a, _)| a.id == *axis_id)
            {
                if *value < input.minimum || *value > input.maximum {
                    return Err(Status::error("INVALID_KEYS", &input.id));
                }
            }
        }
        edit_axes(&mut axes, op)?;
        let bytes = self
            .grid
            .vertex_ids
            .len()
            .checked_mul(16)
            .and_then(|n| n.checked_add(1024))
            .ok_or_else(|| Status::error("AUTHORING_CAPACITY_OVERFLOW", self.id))?;
        let (plan, _) = GridEditPlan::ordinary(old, axes, None, bytes, limits)?;
        let rows = if self.axes.is_empty() {
            vec![]
        } else {
            plan.mesh_forms(|i| &self.grid.table.rows[i], self.base_order, control)?
        };
        let grid = MeshGrid {
            output_id: self.grid.output_id.clone(),
            vertex_ids: self.grid.vertex_ids.clone(),
            table: Grid {
                axes: plan.axes,
                rows,
            },
        };
        control.check()?;
        validate_grid(self.id, &grid)?;
        Ok(grid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MeshKeyform;
    use zipzi_contract::{
        function::{GridAxis, OrdinaryGrid, Unit},
        model::{BoneKeyform, GlueKeyform, PartKeyform, RotationKeyform, WarpKeyform},
    };

    #[test]
    fn seven_grid_payloads_share_addressing_and_selection() {
        let uuid = |v| uuid::Uuid::from_u128(v).to_string();
        let axis = |prefix: u128, unassigned| GridAxis {
            id: uuid(prefix),
            unassigned,
            samples: (0..=1)
                .map(|i| BindingSample {
                    id: uuid(prefix + i + 1),
                    value: i as f32,
                })
                .collect(),
        };
        let mut graph = FunctionGraph::default();
        let mut address = GridPoint {
            function_id: String::new(),
            output_id: "value".into(),
            samples: BTreeMap::from([(uuid(10), uuid(11)), (uuid(20), uuid(22))]),
        };
        for reverse in [false, true] {
            let mut axes = vec![axis(10, false), axis(30, true), axis(20, false)];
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
                parameter: usize::from(axes[i].id == uuid(20)),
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
                    vertex_ids: vec![],
                    table: Grid {
                        axes: axes.clone(),
                        rows: cells
                            .iter()
                            .map(|samples| MeshKeyform {
                                samples: samples.clone(),
                                ..Default::default()
                            })
                            .collect(),
                    },
                }),
            );
            macro_rules! ordinary {
                ($id:literal,$kind:ident,$form:ident) => {
                    insert(
                        $id,
                        FunctionDef::$kind(OrdinaryGrid {
                            output_id: "value".into(),
                            table: Grid {
                                axes: axes.clone(),
                                rows: cells
                                    .iter()
                                    .map(|samples| $form {
                                        samples: samples.clone(),
                                        ..Default::default()
                                    })
                                    .collect(),
                            },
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
                    table: Grid {
                        axes: axes.clone(),
                        rows: cells
                            .iter()
                            .map(|samples| GlueKeyform {
                                samples: samples.clone(),
                                intensity: 1.,
                            })
                            .collect(),
                    },
                }),
            );
            insert(
                "scalar",
                FunctionDef::ScalarGrid(ScalarGrid {
                    unit: Unit::Control,
                    table: Grid {
                        axes: axes.clone(),
                        rows: cells
                            .iter()
                            .map(|samples| crate::function::ScalarCell {
                                samples: samples.clone(),
                                value: 1.,
                            })
                            .collect(),
                    },
                }),
            );
            crate::function::FunctionProgram::compile(std::sync::Arc::new(graph.clone())).unwrap();
            for id in graph.functions.keys() {
                address.function_id = id.clone();
                let slot = address.resolve_slot(&graph).unwrap();
                assert_eq!(slot, if reverse { 1 } else { 2 });
                let index = selection.indices.iter().position(|s| *s == slot).unwrap();
                assert_eq!(selection.weights[index], 0.75 * 0.75);
                let mut missing = address.clone();
                missing.samples.insert(uuid(10), "deleted".into());
                assert_eq!(
                    missing.resolve_slot(&graph).unwrap_err().code,
                    "MISSING_SAMPLE"
                );
            }
        }
    }

    #[test]
    fn scalar_grid_checks_each_output_unit() {
        let mut g = scalar(&[2]);
        for unit in [
            Unit::Control,
            Unit::Degrees,
            Unit::Distance,
            Unit::Weight,
            Unit::Seconds,
            Unit::Ratio,
        ] {
            g.unit = unit;
            for value in [-1., 0., 0.5, 2., f32::NAN] {
                for cell in &mut g.table.rows {
                    cell.value = value;
                }
                assert_eq!(
                    validate_scalar_grid("grid", &g).is_ok(),
                    unit.accepts(value)
                );
            }
        }
    }

    fn scalar(dims: &[usize]) -> ScalarGrid {
        let axes = dims
            .iter()
            .enumerate()
            .map(|(n, &len)| {
                let id = |i: usize| uuid::Uuid::from_u128((n * 100 + i + 1) as u128).to_string();
                GridAxis {
                    id: id(0),
                    unassigned: len == 0,
                    samples: (0..len.max(1))
                        .map(|i| BindingSample {
                            id: id(i + 1),
                            value: i as f32,
                        })
                        .collect(),
                }
            })
            .collect::<Vec<_>>();
        let layout = GridLayout::new(&axes);
        let rows = (0..layout.row_count().unwrap())
            .map(|i| crate::function::ScalarCell {
                samples: layout
                    .coordinates(i)
                    .unwrap()
                    .map(|(_, s)| s.id.clone())
                    .collect(),
                value: if i == 0 { -0. } else { i as f32 },
            })
            .collect();
        ScalarGrid {
            unit: Unit::Control,
            table: Grid { axes, rows },
        }
    }

    #[test]
    fn grid_permutations_keep_ids_and_payload_bits_with_pending_and_singleton_axes() {
        let base = scalar(&[2, 0, 3, 4, 1]);
        let order = |axes: &[GridAxis]| GridOperation::ReorderAxes {
            axis_ids: axes.iter().map(|a| a.id.clone()).collect(),
        };
        fn permutations(axes: &mut [GridAxis], start: usize, visit: &mut impl FnMut(&[GridAxis])) {
            if start == axes.len() {
                visit(axes);
                return;
            }
            for i in start..axes.len() {
                axes.swap(start, i);
                permutations(axes, start + 1, visit);
                axes.swap(start, i);
            }
        }
        permutations(&mut base.table.axes.clone(), 0, &mut |permutation| {
            let mut g = base.clone();
            let ptrs: Vec<_> = g.table.rows.iter().map(|r| r.samples.as_ptr()).collect();
            edit_scalar_grid(
                &ConversionControl::default(),
                "g",
                &mut g,
                order(permutation),
            )
            .unwrap();
            let current = GridLayout::new(&g.table.axes);
            for (slot, row) in base.table.rows.iter().enumerate() {
                let address = GridLayout::new(&base.table.axes).address(slot).unwrap();
                let dest = current.resolve(&address, &g.table.rows).unwrap();
                assert_eq!(current.address(dest).unwrap(), address);
                assert_eq!(g.table.rows[dest].value.to_bits(), row.value.to_bits());
                assert_eq!(g.table.rows[dest].samples.as_ptr(), ptrs[slot]);
            }
            edit_scalar_grid(
                &ConversionControl::default(),
                "g",
                &mut g,
                order(&base.table.axes),
            )
            .unwrap();
            assert_eq!(g, base);
        });
    }

    #[test]
    fn grid_invalid_addresses_layouts_and_operations_are_rejected() {
        let base = scalar(&[2, 0, 3]);
        let layout = GridLayout::new(&base.table.axes);
        let address = layout.address(1).unwrap();
        for keys in [vec![], vec![0], vec![0, 1, 2], vec![0, 2]] {
            let mut invalid = BTreeMap::new();
            for i in keys {
                invalid.insert(
                    base.table.axes[i].id.clone(),
                    base.table.axes[0].samples[0].id.clone(),
                );
            }
            assert!(layout.resolve(&invalid, &base.table.rows).is_err());
        }
        assert!(layout.address(6).is_none());
        let mut bad = base.clone();
        bad.table.rows[1].samples.reverse();
        assert!(layout.resolve(&address, &bad.table.rows).is_err());
        assert!(validate_scalar_grid("g", &bad).is_err());
        for change in [
            (|g: &mut Grid<crate::function::ScalarCell>| g.axes[0].samples[0].value = 1.)
                as fn(&mut Grid<crate::function::ScalarCell>),
            |g| g.axes[2].samples[0].id = g.axes[1].id.clone(),
            |g| g.axes[0].samples.clear(),
            |g| g.axes[1].samples[0].value = f32::NAN,
            |g| g.axes[1].id = g.axes[0].id.clone(),
        ] {
            let mut g = base.clone();
            change(&mut g.table);
            assert!(validate_scalar_grid("g", &g).is_err());
        }
        let mut g = base.clone();
        for op in [
            GridOperation::ReorderAxes {
                axis_ids: vec![g.table.axes[0].id.clone(); 3],
            },
            GridOperation::ReorderAxes {
                axis_ids: vec![g.table.axes[0].id.clone(), g.table.axes[2].id.clone()],
            },
            GridOperation::MoveSample {
                sample_id: g.table.axes[0].samples[1].id.clone(),
                value: 0.,
            },
            GridOperation::DeleteSample {
                sample_id: g.table.axes[1].samples[0].id.clone(),
            },
        ] {
            assert!(edit_scalar_grid(&ConversionControl::default(), "g", &mut g, op).is_err());
            assert_eq!(g, base);
        }
    }

    #[test]
    fn scalar_grid_exact_extremes_crossing_moves_and_empty_storage() {
        let sample = |g: &ScalarGrid, x| {
            validate_scalar_grid("g", g).unwrap();
            ScalarSelection::new(g).sample(g, &mut GridScratch::default(), |_| x)
        };
        assert_eq!(sample(&scalar(&[0]), 0.), None);
        let mut g = scalar(&[0, 2]);
        g.unit = Unit::Ratio;
        g.table.axes[1].samples[0].value = 1.;
        g.table.axes[1].samples[1].value = 1f32.next_up();
        assert_eq!(sample(&g, 1.), Some(0.));
        assert_eq!(sample(&g, 1f32.next_up()), Some(1.));
        assert_eq!(sample(&g, 1f32.next_down()), None);
        let mut g = scalar(&[2, 2]);
        for r in &mut g.table.rows {
            r.value = f32::MAX;
        }
        assert_eq!(sample(&g, 0.33), Some(f32::MAX));
        let mut g = scalar(&[2]);
        g.table.axes[0].samples[0].value = -f32::MAX;
        g.table.axes[0].samples[1].value = f32::MAX;
        g.table.rows[0].value = -f32::MAX;
        g.table.rows[1].value = f32::MAX;
        let axis_id = g.table.axes[0].id.clone();
        let id = uuid::Uuid::from_u128(99).to_string();
        edit_scalar_grid(
            &ConversionControl::default(),
            "g",
            &mut g,
            GridOperation::InsertSample {
                axis_id,
                id: id.clone(),
                value: 0.,
            },
        )
        .unwrap();
        assert_eq!(g.table.rows[1].value, 0.);
        let mut g = scalar(&[3]);
        let first = g.table.axes[0].samples[0].id.clone();
        edit_scalar_grid(
            &ConversionControl::default(),
            "g",
            &mut g,
            GridOperation::MoveSample {
                sample_id: first,
                value: 3.,
            },
        )
        .unwrap();
        assert_eq!(g.table.rows[2].value.to_bits(), (-0f32).to_bits());
        for _ in 0..2 {
            let sample_id = g.table.axes[0].samples[0].id.clone();
            edit_scalar_grid(
                &ConversionControl::default(),
                "g",
                &mut g,
                GridOperation::DeleteSample { sample_id },
            )
            .unwrap();
        }
        assert_eq!(sample(&g, 3.), Some(0.));
        assert_eq!(sample(&g, 2.), None);
        let sample_id = g.table.axes[0].samples[0].id.clone();
        assert!(edit_scalar_grid(
            &ConversionControl::default(),
            "g",
            &mut g,
            GridOperation::DeleteSample { sample_id }
        )
        .is_err());
    }
}
