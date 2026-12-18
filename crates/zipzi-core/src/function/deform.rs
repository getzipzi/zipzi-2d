//! Character-local geometry grids reuse ordinary slice conversion. Missing
//! vertex IDs in a sparse cell contribute zero, including when adding an axis.
use super::*;
use crate::{
    document::{AxisReduction, GridOperation},
    model_validation::conversion::grid_plan::{edit_axes, Change, GridEditPlan},
    skeleton::MeshVertexOffset,
    state::ConversionControl,
    BindingAxis, Vec2,
};
type Table = OrdinaryGrid<DeformCell>;

fn count(id: &str, axes: &[GridAxis]) -> Result<usize, Status> {
    if axes.is_empty() || axes.iter().any(|a| a.unassigned) {
        return Err(Status::error("INVALID_BINDING", id));
    }
    let n = GridLayout::new(axes).validate(id)?;
    if n > crate::evaluation::function_grid::MAX_SCALAR_CELLS {
        return Err(Status::error("RESOURCE_LIMIT", id));
    }
    Ok(n)
}

pub(crate) fn validate(id: &str, grid: &Table) -> Result<(), Status> {
    count(id, &grid.table.axes)?;
    validate_cells(id, &grid.table)?;
    if grid.output_id != "offsets" {
        return Err(Status::error("INVALID_BINDING", id));
    }
    let mut seen = HashSet::new();
    for cell in &grid.table.rows {
        seen.clear();
        for o in &cell.offsets {
            if !seen.insert(o.vertex_id) || !o.offset.x.is_finite() || !o.offset.y.is_finite() {
                return Err(Status::error("INVALID_DEFORM_OFFSET", id));
            }
        }
    }
    Ok(())
}

fn bind(args: &mut BTreeMap<String, Argument>, a: BindingAxis) -> Result<GridAxis, Status> {
    if a.parameter_id.is_empty() || args.values().any(|p| p.input() == Some(&a.parameter_id)) {
        return Err(Status::error("INVALID_GRID_INPUT", a.id));
    }
    args.insert(a.id.clone(), Argument::Input(a.parameter_id));
    Ok(GridAxis {
        id: a.id,
        samples: a.samples,
        unassigned: false,
    })
}

pub(crate) fn create(
    id: &str,
    axes: Vec<BindingAxis>,
) -> Result<(Table, BTreeMap<String, Argument>), Status> {
    let mut args = BTreeMap::new();
    let axes = axes
        .into_iter()
        .map(|a| bind(&mut args, a))
        .collect::<Result<Vec<_>, _>>()?;
    let layout = GridLayout::new(&axes);
    let rows = (0..count(id, &axes)?)
        .map(|i| DeformCell {
            samples: layout
                .coordinates_at(i)
                .map(|(_, s)| s.id.clone())
                .collect(),
            offsets: vec![],
        })
        .collect();
    Ok((
        OrdinaryGrid {
            output_id: "offsets".into(),
            table: Grid { axes, rows },
        },
        args,
    ))
}

pub(crate) fn edit(
    control: &ConversionControl,
    call: &mut Call,
    grid: &mut Table,
    op: GridOperation,
) -> Result<(), Status> {
    let old = &grid.table;
    let mut axes = old.axes.clone();
    let mut removed = None;
    let mut neutral_slice = None;
    match op {
        GridOperation::AddAxis { axis } => axes.push(bind(&mut call.arguments, axis)?),
        GridOperation::RemoveAxis {
            axis_id,
            reduction: Some(reduction),
            keep_pending: false,
        } => {
            let i = axes
                .iter()
                .position(|a| a.id == axis_id)
                .ok_or_else(|| Status::error("MISSING_AXIS", &axis_id))?;
            let samples = &axes[i].samples;
            let value = match reduction {
                AxisReduction::Slice(v) if samples.iter().any(|s| s.value == v) => v,
                AxisReduction::Resample(v)
                    if v >= samples[0].value && v <= samples.last().unwrap().value =>
                {
                    v
                }
                _ => return Err(Status::error("INVALID_KEYS", axis_id)),
            };
            call.arguments.remove(&axis_id);
            removed = Some((axis_id, value));
            axes.remove(i);
        }
        _ => {
            if let Change::Insert(i, value) = edit_axes(&mut axes, op)? {
                // Deform is inactive outside its domain. Extending it must
                // not copy the endpoint offset into the newly keyed slice.
                let previous = &old.axes[i].samples;
                if value < previous[0].value || value > previous.last().unwrap().value {
                    let index = axes[i].samples.partition_point(|s| s.value < value);
                    neutral_slice = Some((i, axes[i].samples[index].id.clone()));
                }
            }
        }
    }
    let n = count(&call.id, &axes)?;
    let plan = GridEditPlan::new(&old.axes, axes, removed, n)?;
    let mut rows = Vec::with_capacity(n);
    let mut bytes = n
        * (std::mem::size_of::<DeformCell>()
            + plan.axes.len() * (std::mem::size_of::<String>() + 36));
    let limits = crate::state::ConversionLimits::default();
    limits.check_conversion(n, bytes)?;
    for (slot, source) in plan.sources().enumerate() {
        control.checkpoint()?;
        let samples = plan.coordinates(slot);
        if neutral_slice
            .as_ref()
            .is_some_and(|(i, id)| &samples[*i] == id)
        {
            rows.push(DeformCell {
                samples,
                offsets: vec![],
            });
            continue;
        }
        let mut values = BTreeMap::<u32, (f64, f64)>::new();
        for &(index, w) in source.weights().slice() {
            for o in &old.rows[index].offsets {
                let xy = values.entry(o.vertex_id).or_default();
                xy.0 += f64::from(o.offset.x) * f64::from(w);
                xy.1 += f64::from(o.offset.y) * f64::from(w);
            }
        }
        bytes = bytes.saturating_add(
            values
                .len()
                .saturating_mul(std::mem::size_of::<MeshVertexOffset>()),
        );
        limits.check_conversion(n, bytes)?;
        rows.push(DeformCell {
            samples,
            offsets: values
                .into_iter()
                .map(|(vertex_id, (x, y))| MeshVertexOffset {
                    vertex_id,
                    offset: Vec2::new(x as f32, y as f32),
                })
                .collect(),
        });
    }
    grid.table = Grid {
        axes: plan.axes,
        rows,
    };
    validate(&call.id, grid)
}
