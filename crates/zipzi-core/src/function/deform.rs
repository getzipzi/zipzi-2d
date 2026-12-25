//! Character-local geometry grids reuse ordinary slice conversion. Missing
//! vertex IDs in a sparse cell contribute zero, including when adding an axis.
use super::*;
use crate::{document::GridOperation, state::ConversionControl, BindingAxis};
use std::sync::Arc;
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
) -> Result<(SampleTable, BTreeMap<String, Argument>), Status> {
    let mut args = BTreeMap::new();
    let axes = axes
        .into_iter()
        .map(|a| bind(&mut args, a))
        .collect::<Result<Vec<_>, _>>()?;
    let n = count(id, &axes)?;
    let offsets = Column::VertexOffsets {
        values: Arc::new(vec![Arc::new(vec![]); n]),
    };
    Ok((
        SampleTable {
            axes: axes.into(),
            sampling: Sampling::Exact,
            outputs: BTreeMap::from([(SampleTable::OFFSETS.into(), offsets)]),
        },
        args,
    ))
}

pub(crate) fn edit(
    control: &ConversionControl,
    call: &mut Call,
    table: &mut SampleTable,
    op: GridOperation,
) -> Result<(), Status> {
    match &op {
        GridOperation::AddAxis { axis } => {
            bind(&mut call.arguments, axis.clone())?;
        }
        GridOperation::RemoveAxis { axis_id, .. } => {
            call.arguments.remove(axis_id);
        }
        _ => {}
    }
    *table = edit_table(table, op, 0., Default::default(), control)?;
    count(&call.id, &table.axes)?;
    Ok(())
}
