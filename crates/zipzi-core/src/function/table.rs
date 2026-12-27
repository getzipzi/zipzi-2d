//! A table edit resolves a cell against its definition-local sample IDs.
//! Structural edits reuse the same plan for every column.
use super::*;
use crate::{
    document::{validate_draw_order, AxisReduction, GridOperation},
    model_validation::conversion::{
        grid_plan::{edit_axes, Change, GridEditPlan},
        lattice::{bezier, points},
    },
    skeleton::MeshVertexOffset,
    state::{ConversionControl, ConversionLimits},
    Vec2,
};
use std::sync::Arc;

pub fn validate_table(id: &str, table: &SampleTable) -> Result<(), Status> {
    let count = GridLayout::new(&table.axes).validate(id)?;
    if table.sampling == Sampling::Exact
        && count > crate::evaluation::function_grid::MAX_SCALAR_CELLS
    {
        return Err(Status::error("RESOURCE_LIMIT", id));
    }
    for (port, column) in &table.outputs {
        if port.is_empty() || port == SampleTable::DOMAIN {
            return Err(Status::error("INVALID_FUNCTION_OUTPUT", id));
        }
        if column.cells() != count {
            return Err(Status::error("INVALID_LENGTH", port));
        }
        match column {
            Column::Coordinate { values } => {
                if table.sampling != Sampling::Ordinary
                    || values.iter().any(|&v| !(v as f32).is_finite())
                {
                    return Err(Status::error("INVALID_COORDINATE", port));
                }
            }
            Column::Reflection { .. } => {
                if table.sampling != Sampling::Ordinary {
                    return Err(Status::error("INVALID_SAMPLING", port));
                }
            }
            Column::WarpPoints {
                rows,
                columns,
                values,
            } => {
                if table.sampling != Sampling::Ordinary
                    || !(1..=1024).contains(rows)
                    || !(1..=1024).contains(columns)
                {
                    return Err(Status::error("INVALID_WARP_LAYOUT", port));
                }
                let count = ((rows + 1) * (columns + 1)) as usize;
                for shape in values.iter() {
                    if shape.positions.len() != count {
                        return Err(Status::error("INCOMPATIBLE_WARP_LAYOUT", port));
                    }
                    crate::geometry::validate_positions(&shape.positions).into_result()?;
                    if let Some(b) = &shape.bezier {
                        b.validate().into_result()?;
                    }
                }
            }
            Column::Scalar { unit, values } => {
                if values.iter().any(|&v| !unit.accepts(v)) {
                    return Err(Status::error("INVALID_GRID_VALUE", port));
                }
            }
            Column::Positions { vertex_ids, values } => {
                if vertex_ids.iter().collect::<HashSet<_>>().len() != vertex_ids.len() {
                    return Err(Status::error("INVALID_VERTEX_IDS", port));
                }
                for cell in values.iter() {
                    if cell.len() != vertex_ids.len() {
                        return Err(Status::error("INVALID_LENGTH", port));
                    }
                    crate::geometry::validate_positions(cell).into_result()?;
                }
            }
            Column::VertexOffsets { values } => {
                let mut ids = HashSet::new();
                for cell in values.iter() {
                    ids.clear();
                    if cell.iter().any(|o| {
                        !ids.insert(o.vertex_id)
                            || !o.offset.x.is_finite()
                            || !o.offset.y.is_finite()
                    }) {
                        return Err(Status::error("INVALID_DEFORM_OFFSET", port));
                    }
                }
            }
            Column::OptionalOrder { values } => {
                for &order in values.iter().flatten() {
                    validate_draw_order(order, port).into_result()?;
                }
            }
        }
    }
    Ok(())
}

/// Edit an admitted table without materializing any other output.
pub fn set_table_scalar(
    table: &mut SampleTable,
    port: &str,
    samples: &BTreeMap<String, String>,
    value: f64,
) -> Result<(), Status> {
    let column = table
        .outputs
        .get_mut(port)
        .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", port))?;
    let slot = GridLayout::new(&table.axes).resolve_address(samples, column.cells())?;
    let next = match column {
        Column::Coordinate { .. } => ShapeValue::Coordinate { value },
        Column::Scalar { .. } => ShapeValue::Scalar {
            value: value as f32,
        },
        Column::Reflection { .. } if matches!(value, 0. | 1.) => {
            ShapeValue::Reflection { value: value == 1. }
        }
        Column::Reflection { .. } => return Err(Status::error("INVALID_GRID_VALUE", port)),
        _ => return Err(Status::error("INCOMPATIBLE_FUNCTION_OUTPUT", port)),
    };
    if column.shape_value(slot) != Some(next.clone()) {
        column.set_shape_value(slot, next)?;
    }
    Ok(())
}

fn remap<T: Clone>(
    plan: &GridEditPlan<impl GridDimension>,
    values: &[T],
    control: &ConversionControl,
    mut interpolate: impl FnMut(&[(usize, f32)]) -> Result<T, Status>,
) -> Result<Arc<Vec<T>>, Status> {
    let mut result = Vec::with_capacity(plan.count);
    for source in plan.sources() {
        control.checkpoint()?;
        let weights = source.weights();
        let w = weights.slice();
        result.push(if w.len() == 1 {
            values[w[0].0].clone()
        } else {
            interpolate(w)?
        });
    }
    Ok(Arc::new(result))
}

fn offsets(
    values: &[Arc<Vec<MeshVertexOffset>>],
    weights: &[(usize, f32)],
) -> Arc<Vec<MeshVertexOffset>> {
    let mut sums = BTreeMap::<_, (f64, f64)>::new();
    for &(i, w) in weights {
        for o in values[i].iter() {
            let xy = sums.entry(o.vertex_id).or_default();
            xy.0 += f64::from(o.offset.x) * f64::from(w);
            xy.1 += f64::from(o.offset.y) * f64::from(w);
        }
    }
    Arc::new(
        sums.into_iter()
            .map(|(vertex_id, (x, y))| MeshVertexOffset {
                vertex_id,
                offset: Vec2::new(x as f32, y as f32),
            })
            .collect(),
    )
}

/// The caller owns input arguments, so adding an axis supplies only the
/// definition-local axis here. Removing the last axis needs a host base edit.
pub fn edit_table(
    table: &SampleTable,
    op: GridOperation,
    base_order: f32,
    limits: ConversionLimits,
    control: &ConversionControl,
) -> Result<SampleTable, Status> {
    edit_table_with_orders(table, op, |_| Some(base_order), limits, control)
}

pub(crate) fn edit_table_with_orders(
    table: &SampleTable,
    op: GridOperation,
    base_order: impl Fn(&str) -> Option<f32>,
    limits: ConversionLimits,
    control: &ConversionControl,
) -> Result<SampleTable, Status> {
    control.checkpoint()?;
    validate_table("table", table)?;
    let mut axes = table.axes.as_ref().clone();
    let mut removed = None;
    let mut neutral_slice = false;
    match op {
        GridOperation::RemoveAxis {
            axis_id,
            reduction: Some(reduction),
            keep_pending: false,
        } => {
            let i = axes
                .iter()
                .position(|a| a.id == axis_id && !a.unassigned)
                .ok_or_else(|| Status::error("MISSING_AXIS", &axis_id))?;
            let samples = &axes[i].samples;
            let v = match reduction {
                AxisReduction::Slice(v) if samples.iter().any(|s| s.value == v) => v,
                AxisReduction::Resample(v)
                    if v >= samples[0].value && v <= samples.last().unwrap().value =>
                {
                    v
                }
                _ => return Err(Status::error("INVALID_KEYS", axis_id)),
            };
            removed = Some((axis_id, v));
            axes.remove(i);
        }
        GridOperation::AddAxis { axis } => axes.push(GridAxis {
            id: axis.id,
            unassigned: axis.parameter_id.is_empty(),
            samples: axis.samples,
        }),
        other => {
            neutral_slice = matches!(
                edit_axes(&mut axes, other)?,
                Change::Insert(..) | Change::InsertMany
            );
        }
    }
    let old = GridLayout::new(&table.axes).row_count()?;
    let count = GridLayout::new(&axes).validate("table")?;
    if table.sampling == Sampling::Exact
        && count > crate::evaluation::function_grid::MAX_SCALAR_CELLS
    {
        return Err(Status::error("RESOURCE_LIMIT", "table"));
    }
    if axes == *table.axes {
        return Ok(table.clone());
    }
    if (old == 0) != (count == 0) {
        return Err(Status::error("FUNCTION_SOURCE_REQUIRED", "Base value"));
    }
    let plan = GridEditPlan::new(&table.axes, axes, removed, count)?;
    let mut bytes = 0usize;
    for c in table.outputs.values() {
        let width = match c {
            Column::Coordinate { .. } => size_of::<f64>(),
            Column::Reflection { .. } => size_of::<bool>(),
            Column::WarpPoints {
                rows,
                columns,
                values,
            } => {
                let points = ((rows + 1) * (columns + 1)) as usize;
                let nodes = values
                    .iter()
                    .filter_map(|v| v.bezier.as_ref())
                    .map(|b| b.nodes.len())
                    .max()
                    .unwrap_or(0);
                size_of::<WarpShape>()
                    + points * size_of::<Vec2>()
                    + nodes * size_of::<zipzi_contract::warp_bezier::WarpBezierNode>()
            }
            Column::Scalar { .. } => size_of::<f32>(),
            Column::OptionalOrder { .. } => size_of::<Option<f32>>(),
            Column::Positions { vertex_ids, .. } => {
                size_of::<Vec<Vec2>>() + vertex_ids.len() * size_of::<Vec2>()
            }
            Column::VertexOffsets { values } => {
                size_of::<Vec<MeshVertexOffset>>()
                    + values
                        .iter()
                        .map(|cell| cell.len())
                        .max()
                        .unwrap_or(0)
                        .saturating_mul(plan.max_contributors())
                        .saturating_mul(size_of::<MeshVertexOffset>())
            }
        };
        bytes = bytes.saturating_add(width);
    }
    limits.check_conversion(count, bytes.saturating_mul(count.max(old)))?;
    let outputs = resample_columns(table, &plan, neutral_slice, base_order, control)?;
    let result = SampleTable {
        axes: Arc::new(plan.axes),
        sampling: table.sampling,
        outputs,
    };
    validate_table("table", &result)?;
    control.check()?;
    Ok(result)
}

pub(crate) fn resample_columns(
    table: &SampleTable,
    plan: &GridEditPlan<impl GridDimension>,
    neutral_slice: bool,
    base_order: impl Fn(&str) -> Option<f32>,
    control: &ConversionControl,
) -> Result<BTreeMap<String, Column>, Status> {
    let count = plan.count;
    let mut outputs = BTreeMap::new();
    for (id, c) in &table.outputs {
        let next = match c {
            Column::Coordinate { values } => Column::Coordinate {
                values: remap(plan, values, control, |w| {
                    Ok(w.iter().map(|&(i, k)| values[i] * f64::from(k)).sum())
                })?,
            },
            Column::Reflection { values } => Column::Reflection {
                values: remap(plan, values, control, |w| Ok(values[w[0].0]))?,
            },
            Column::WarpPoints {
                rows,
                columns,
                values,
            } => Column::WarpPoints {
                rows: *rows,
                columns: *columns,
                values: remap(plan, values, control, |w| {
                    let positions = points(w, |i| &values[i].positions)?;
                    let bezier =
                        if neutral_slice && w.iter().any(|&(i, _)| values[i].bezier.is_none()) {
                            None
                        } else {
                            bezier(w, |i| values[i].bezier.as_ref())?
                        };
                    Ok(Arc::new(WarpShape { positions, bezier }))
                })?,
            },
            Column::Scalar { unit, values } if table.sampling == Sampling::Exact => {
                let mut next = Vec::with_capacity(count);
                for source in plan.sources() {
                    control.checkpoint()?;
                    next.push(source.scalar(values));
                }
                Column::Scalar {
                    unit: *unit,
                    values: Arc::new(next),
                }
            }
            Column::Scalar { unit, values } => Column::Scalar {
                unit: *unit,
                values: remap(plan, values, control, |w| {
                    Ok(w.iter().map(|&(i, k)| values[i] * k).sum())
                })?,
            },
            Column::OptionalOrder { values } => Column::OptionalOrder {
                values: remap(plan, values, control, |w| {
                    if w.iter().all(|&(i, _)| values[i].is_none()) {
                        return Ok(None);
                    }
                    // A mixed cell can only be materialized when every
                    // reader of this port agrees on the inherited order.
                    let mut sum = 0.;
                    for &(i, k) in w {
                        let v = values[i]
                            .or_else(|| base_order(id))
                            .ok_or_else(|| Status::error("FUNCTION_SOURCE_REQUIRED", id))?;
                        sum += v * k;
                    }
                    Ok(Some(sum))
                })?,
            },
            Column::Positions { vertex_ids, values } => Column::Positions {
                vertex_ids: vertex_ids.clone(),
                values: remap(plan, values, control, |w| {
                    points(w, |i| &values[i]).map(Arc::new)
                })?,
            },
            Column::VertexOffsets { values } => {
                let mut cells = remap(plan, values, control, |w| Ok(offsets(values, w)))?;
                if neutral_slice {
                    let mut stride = 1;
                    for (old, axis) in table.axes.iter().zip(&plan.axes) {
                        if !axis.assigned() {
                            continue;
                        }
                        let samples = axis.samples();
                        if samples.len() > old.samples.len() {
                            let lo = old.samples[0].value;
                            let hi = old.samples.last().unwrap().value;
                            if samples[0].value < lo || samples.last().unwrap().value > hi {
                                for (slot, cell) in Arc::make_mut(&mut cells).iter_mut().enumerate()
                                {
                                    let v = samples[(slot / stride) % samples.len()].value;
                                    if v < lo || v > hi {
                                        *cell = Arc::default();
                                    }
                                }
                            }
                        }
                        stride *= samples.len();
                    }
                }
                Column::VertexOffsets { values: cells }
            }
        };
        outputs.insert(id.clone(), next);
    }
    Ok(outputs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BindingSample;
    fn id(n: u128) -> String {
        uuid::Uuid::from_u128(n).to_string()
    }

    #[test]
    fn joint_samples_round_once_and_keep_sparse_exterior_slices_neutral() {
        use crate::document::GridInsertion;
        let axis = |n| GridAxis {
            id: id(n),
            unassigned: false,
            samples: vec![
                BindingSample {
                    id: id(n + 1),
                    value: 0.,
                },
                BindingSample {
                    id: id(n + 2),
                    value: 1.,
                },
            ],
        };
        let column = Column::Scalar {
            unit: Unit::Ratio,
            values: Arc::new(vec![
                1.,
                1. + f32::EPSILON,
                1. + f32::EPSILON,
                1. + f32::EPSILON,
            ]),
        };
        let offsets = Column::VertexOffsets {
            values: Arc::new(
                (1..=4)
                    .map(|vertex_id| {
                        Arc::new(vec![MeshVertexOffset {
                            vertex_id,
                            offset: Vec2::new(4., 0.),
                        }])
                    })
                    .collect(),
            ),
        };
        let table = SampleTable {
            axes: Arc::new(vec![axis(10), axis(20)]),
            sampling: Sampling::Exact,
            outputs: BTreeMap::from([("scalar".into(), column), ("deform".into(), offsets)]),
        };
        let samples = [(10, 13, 0.5), (20, 23, 0.5), (10, 14, 2.), (20, 24, -1.)]
            .into_iter()
            .map(|(a, s, value)| GridInsertion {
                axis_id: id(a),
                sample: BindingSample { id: id(s), value },
            })
            .collect();
        let edited = edit_table(
            &table,
            GridOperation::InsertSamples { samples },
            0.,
            Default::default(),
            &Default::default(),
        )
        .unwrap();
        // If the x midpoint were first rounded to f32, the central result
        // would be 1.0. All four corners must contribute before rounding.
        assert_eq!(edited.scalar("scalar").unwrap().1[9], 1. + f32::EPSILON);
        let Column::VertexOffsets { values } = &edited.outputs["deform"] else {
            unreachable!()
        };
        assert_eq!(values[9].len(), 4);
        assert!(values[9].iter().all(|o| o.offset == Vec2::new(1., 0.)));
        assert!((0..16)
            .filter(|i| *i < 4 || *i % 4 == 3)
            .all(|i| values[i].is_empty()));
    }

    #[test]
    fn empty_sparse_exact_and_invalid_columns() {
        let mut t = SampleTable {
            axes: Arc::default(),
            sampling: Sampling::Exact,
            outputs: BTreeMap::from([(
                "d".into(),
                Column::VertexOffsets {
                    values: Arc::default(),
                },
            )]),
        };
        validate_table("t", &t).unwrap();
        t.axes = Arc::new(vec![GridAxis {
            id: id(1),
            unassigned: false,
            samples: vec![
                BindingSample {
                    id: id(2),
                    value: 0.,
                },
                BindingSample {
                    id: id(3),
                    value: 0.0000001,
                },
            ],
        }]);
        assert_eq!(validate_table("t", &t).unwrap_err().code, "INVALID_LENGTH");
        let offset = MeshVertexOffset {
            vertex_id: 5,
            offset: Vec2::new(1., 2.),
        };
        t.outputs.insert(
            "d".into(),
            Column::VertexOffsets {
                values: Arc::new(vec![Arc::default(), Arc::new(vec![offset])]),
            },
        );
        t.outputs.insert(
            "s".into(),
            Column::Scalar {
                unit: Unit::Weight,
                values: Arc::new(vec![0., 1.]),
            },
        );
        let address = GridLayout::new(&t.axes).address(1).unwrap();
        assert!(set_table_scalar(&mut t, "s", &address, 1.1).is_err());
        let op = GridOperation::InsertSample {
            axis_id: id(1),
            id: id(4),
            value: 0.0000002,
        };
        let low = ConversionLimits {
            max_workspace_bytes: 1,
            ..Default::default()
        };
        assert!(edit_table(&t, op.clone(), 0., low, &Default::default()).is_err());
        let next = edit_table(&t, op, 0., Default::default(), &Default::default()).unwrap();
        let Column::VertexOffsets { values } = &next.outputs["d"] else {
            panic!()
        };
        assert!(values[2].is_empty());
        assert_eq!(values[1].len(), 1);
        let mut invalid = next.clone();
        invalid.outputs.insert(
            "g".into(),
            Column::Positions {
                vertex_ids: Arc::new(vec![7, 7]),
                values: Arc::new(vec![Arc::default(); 3]),
            },
        );
        assert_eq!(
            validate_table("t", &invalid).unwrap_err().code,
            "INVALID_VERTEX_IDS"
        );
    }
}
