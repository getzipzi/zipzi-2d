//! A grid use binds definition-local axes to the controls of a particular
//! character. Only the derived numeric keys and sampling precision are cached.
use super::{parameters, prepared::SelectionAxis, selection, PreviewValues};
use crate::document::GridOperation;
use crate::function::{Grid, GridLayout, GridRow, PropertyPorts};
use crate::state::{ConversionControl, ConversionLimits};
use crate::{Appearance, BindingSample, Parameter, ParameterKind, Status, Vec2};
pub(crate) use selection::Selection as GridScratch;
use std::collections::{BTreeMap, HashSet};
use zipzi_contract::function::{Column, FunctionDef, FunctionGraph, SampleTable, Sampling};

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
            Some(FunctionDef::PartGrid(grid)) => resolve!(grid),
            Some(FunctionDef::GlueGrid(grid)) => resolve!(grid),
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

pub(super) use zipzi_eval::grid::exact_segment;

/// Scalar calls have no host parameter or base shape. Only an interior
/// insertion can synthesize a value. All other rows retain their payload.
pub(crate) fn edit_scalar_grid(
    control: &ConversionControl,
    id: &str,
    grid: &mut SampleTable,
    op: GridOperation,
) -> Result<(), Status> {
    crate::function::validate_table(id, grid)?;
    if grid.sampling != Sampling::Exact
        || !grid
            .outputs
            .values()
            .all(|c| matches!(c, Column::Scalar { .. }))
    {
        return Err(Status::error("MISSING_SCALAR_GRID", id));
    }
    let layout = GridLayout::new(&grid.axes);
    let validate_insert = |axis_id: &str, value: f32| -> Result<(), Status> {
        let a = layout
            .active()
            .find(|a| a.id == axis_id)
            .ok_or_else(|| Status::error("MISSING_AXIS", axis_id))?;
        if value <= a.samples[0].value
            || value >= a.samples.last().unwrap().value
            || a.samples.iter().any(|s| s.value == value)
        {
            return Err(Status::error("INVALID_KEYS", axis_id));
        }
        Ok(())
    };
    match &op {
        GridOperation::InsertSample { axis_id, value, .. } => validate_insert(axis_id, *value)?,
        GridOperation::InsertSamples { samples } => {
            for crate::document::GridInsertion {
                axis_id: axis,
                sample,
            } in samples
            {
                validate_insert(axis, sample.value)?;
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
    *grid = crate::function::edit_table(grid, op, 0., ConversionLimits::default(), control)?;
    Ok(())
}

/// Prepared numeric selection for one mesh application. Definition data stays borrowed.
pub struct PreparedMeshGrid<'a> {
    id: &'a str,
    grid: &'a SampleTable,
    ports: PropertyPorts,
    inputs: Vec<Parameter>,
    axes: Vec<SelectionAxis>,
    mesh: &'a crate::Mesh,
    base_order: f32,
}

impl<'a> PreparedMeshGrid<'a> {
    pub(crate) fn bind(
        id: &'a str,
        grid: &'a SampleTable,
        ports: PropertyPorts,
        inputs: Vec<Parameter>,
        mesh: &'a crate::Mesh,
        base_order: f32,
    ) -> Result<Self, Status> {
        let mut axes = Vec::with_capacity(inputs.len());
        let mut controls = HashSet::new();
        for (i, (axis, input)) in GridLayout::new(&grid.axes)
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
            ports,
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
        let cols = self.ports.columns(self.grid);
        let mut positions = Vec::new();
        selection::blend_positions(
            &selected,
            |i| {
                cols.positions
                    .map_or(self.mesh.base_positions.as_slice(), |v| &v[i])
            },
            &mut positions,
        )?;
        Ok(MeshSample {
            positions,
            appearance: selection::blend_appearance(&selected, |i| {
                cols.appearance(i, self.mesh.appearance)
            }),
            draw_order: selected
                .indices
                .iter()
                .zip(&selected.weights)
                .map(|(&i, w)| cols.order.and_then(|v| v[i]).unwrap_or(self.base_order) * w)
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
        for (axis, prepared) in GridLayout::new(&self.grid.axes).active().zip(&self.axes) {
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
            output_id: self
                .ports
                .0
                .get(crate::function::POSITIONS)
                .or_else(|| self.ports.0.values().next())
                .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", self.id))?
                .clone(),
            samples,
        }))
    }

    pub fn insert_sample(
        &self,
        axis_id: &str,
        sample: BindingSample,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<SampleTable, Status> {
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
    ) -> Result<SampleTable, Status> {
        self.convert(GridOperation::ReorderAxes { axis_ids }, limits, control)
    }

    // Structural resampling deliberately uses the same unsnapped interpolation
    // and admission limits as existing binding edits, not playback selection.
    fn convert(
        &self,
        op: GridOperation,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<SampleTable, Status> {
        control.checkpoint()?;
        let old = &self.grid.axes;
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
        crate::function::edit_table(self.grid, op, self.base_order, limits, control)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::function::validate_table;
    use std::sync::Arc;
    fn values(g: &SampleTable) -> &[f32] {
        g.scalar("value").unwrap().1
    }
    fn values_mut(g: &mut SampleTable) -> &mut Vec<f32> {
        let Column::Scalar { values, .. } = g.outputs.get_mut("value").unwrap() else {
            unreachable!()
        };
        Arc::make_mut(values)
    }
    fn unit_mut(g: &mut SampleTable) -> &mut Unit {
        let Column::Scalar { unit, .. } = g.outputs.get_mut("value").unwrap() else {
            unreachable!()
        };
        unit
    }
    use zipzi_contract::{
        function::{GridAxis, OrdinaryGrid, Unit},
        model::{GlueKeyform, PartKeyform},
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
                FunctionDef::Table(SampleTable {
                    axes: axes.clone().into(),
                    sampling: crate::function::Sampling::Ordinary,
                    outputs: BTreeMap::from([(
                        "value".into(),
                        crate::function::Column::OptionalOrder {
                            values: vec![None; cells.len()].into(),
                        },
                    )]),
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
            for (id, column) in [
                (
                    "bone",
                    crate::function::Column::Coordinate {
                        values: vec![0.; cells.len()].into(),
                    },
                ),
                (
                    "reflection",
                    crate::function::Column::Reflection {
                        values: vec![false; cells.len()].into(),
                    },
                ),
                (
                    "warp",
                    crate::function::Column::WarpPoints {
                        rows: 1,
                        columns: 1,
                        values: vec![
                            std::sync::Arc::new(crate::WarpShape {
                                positions: vec![crate::Vec2::default(); 4],
                                bezier: None
                            });
                            cells.len()
                        ]
                        .into(),
                    },
                ),
            ] {
                insert(
                    id,
                    FunctionDef::Table(SampleTable {
                        axes: axes.clone().into(),
                        sampling: crate::function::Sampling::Ordinary,
                        outputs: BTreeMap::from([("value".into(), column)]),
                    }),
                );
            }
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
                FunctionDef::Table(SampleTable::scalar_table(
                    axes.clone(),
                    Unit::Control,
                    vec![1.; cells.len()],
                )),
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
            *unit_mut(&mut g) = unit;
            for value in [-1., 0., 0.5, 2., f32::NAN] {
                values_mut(&mut g).fill(value);
                assert_eq!(validate_table("grid", &g).is_ok(), unit.accepts(value));
            }
        }
    }

    fn scalar(dims: &[usize]) -> SampleTable {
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
        let values = (0..layout.row_count().unwrap())
            .map(|i| if i == 0 { -0. } else { i as f32 })
            .collect();
        SampleTable::scalar_table(axes, Unit::Control, values)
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
        permutations(&mut base.axes.as_ref().clone(), 0, &mut |permutation| {
            let mut g = base.clone();
            edit_scalar_grid(
                &ConversionControl::default(),
                "g",
                &mut g,
                order(permutation),
            )
            .unwrap();
            let current = GridLayout::new(&g.axes);
            for (slot, row) in values(&base).iter().enumerate() {
                let address = GridLayout::new(&base.axes).address(slot).unwrap();
                let dest = current.resolve_address(&address, values(&g).len()).unwrap();
                assert_eq!(current.address(dest).unwrap(), address);
                assert_eq!(values(&g)[dest].to_bits(), row.to_bits());
            }
            edit_scalar_grid(
                &ConversionControl::default(),
                "g",
                &mut g,
                order(&base.axes),
            )
            .unwrap();
            assert_eq!(g, base);
        });
    }

    #[test]
    fn grid_invalid_addresses_layouts_and_operations_are_rejected() {
        let base = scalar(&[2, 0, 3]);
        let layout = GridLayout::new(&base.axes);
        let address = layout.address(1).unwrap();
        for keys in [vec![], vec![0], vec![0, 1, 2], vec![0, 2]] {
            let mut invalid = BTreeMap::new();
            for i in keys {
                invalid.insert(base.axes[i].id.clone(), base.axes[0].samples[0].id.clone());
            }
            assert!(layout
                .resolve_address(&invalid, values(&base).len())
                .is_err());
        }
        assert!(layout.address(6).is_none());
        let mut bad = base.clone();
        values_mut(&mut bad).pop();
        assert!(layout
            .resolve_address(&address, values(&bad).len())
            .is_err());
        let mut cells = Grid {
            axes: base.axes.as_ref().clone(),
            rows: (0..6)
                .map(|slot| crate::function::ScalarCell {
                    samples: layout
                        .coordinates(slot)
                        .unwrap()
                        .map(|(_, s)| s.id.clone())
                        .collect(),
                    value: 0.,
                })
                .collect(),
        };
        cells.rows[1].samples.reverse();
        assert!(layout.resolve(&address, &cells.rows).is_err());
        assert_eq!(
            crate::function::validate_cells("g", &cells)
                .unwrap_err()
                .code,
            "INVALID_KEY_COMBINATION"
        );
        assert!(validate_table("g", &bad).is_err());
        for change in [
            (|g: &mut [GridAxis]| g[0].samples[0].value = 1.) as fn(&mut [GridAxis]),
            |g| g[2].samples[0].id = g[1].id.clone(),
            |g| g[0].samples.clear(),
            |g| g[1].samples[0].value = f32::NAN,
            |g| g[1].id = g[0].id.clone(),
        ] {
            let mut g = base.clone();
            change(Arc::make_mut(&mut g.axes).as_mut_slice());
            assert!(validate_table("g", &g).is_err());
        }
        let mut g = base.clone();
        for op in [
            GridOperation::ReorderAxes {
                axis_ids: vec![g.axes[0].id.clone(); 3],
            },
            GridOperation::ReorderAxes {
                axis_ids: vec![g.axes[0].id.clone(), g.axes[2].id.clone()],
            },
            GridOperation::MoveSample {
                sample_id: g.axes[0].samples[1].id.clone(),
                value: 0.,
            },
            GridOperation::DeleteSample {
                sample_id: g.axes[1].samples[0].id.clone(),
            },
        ] {
            assert!(edit_scalar_grid(&ConversionControl::default(), "g", &mut g, op).is_err());
            assert_eq!(g, base);
        }
    }

    #[test]
    fn scalar_grid_exact_extremes_crossing_moves_and_empty_storage() {
        let sample = |g: &SampleTable, x| {
            use crate::evaluation::table::{sample_port, TableAxes};
            validate_table("g", g).unwrap();
            let mut scratch = GridScratch::default();
            TableAxes::new(g).select(
                g,
                &Default::default(),
                &Default::default(),
                &mut scratch,
                |_| x,
            );
            match sample_port(g, "value", &scratch).unwrap() {
                crate::function::SampleValue::Scalar { value, .. } => Some(value),
                crate::function::SampleValue::Inactive => None,
                _ => panic!(),
            }
        };
        assert_eq!(sample(&scalar(&[0]), 0.), None);
        let mut g = scalar(&[0, 2]);
        *unit_mut(&mut g) = Unit::Ratio;
        Arc::make_mut(&mut g.axes)[1].samples[0].value = 1.;
        Arc::make_mut(&mut g.axes)[1].samples[1].value = 1f32.next_up();
        assert_eq!(sample(&g, 1.), Some(0.));
        assert_eq!(sample(&g, 1f32.next_up()), Some(1.));
        assert_eq!(sample(&g, 1f32.next_down()), None);
        let mut g = scalar(&[2, 2]);
        values_mut(&mut g).fill(f32::MAX);
        assert_eq!(sample(&g, 0.33), Some(f32::MAX));
        let mut g = scalar(&[2]);
        Arc::make_mut(&mut g.axes)[0].samples[0].value = -f32::MAX;
        Arc::make_mut(&mut g.axes)[0].samples[1].value = f32::MAX;
        values_mut(&mut g)[0] = -f32::MAX;
        values_mut(&mut g)[1] = f32::MAX;
        let axis_id = g.axes[0].id.clone();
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
        assert_eq!(values(&g)[1], 0.);
        let mut g = scalar(&[3]);
        let first = g.axes[0].samples[0].id.clone();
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
        assert_eq!(values(&g)[2].to_bits(), (-0f32).to_bits());
        for _ in 0..2 {
            let sample_id = g.axes[0].samples[0].id.clone();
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
        let sample_id = g.axes[0].samples[0].id.clone();
        assert!(edit_scalar_grid(
            &ConversionControl::default(),
            "g",
            &mut g,
            GridOperation::DeleteSample { sample_id }
        )
        .is_err());
    }
}
