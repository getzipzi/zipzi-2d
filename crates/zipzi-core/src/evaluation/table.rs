//! Precompute numeric keys once. Selection scratch belongs to the caller and
//! must be filled afresh for every occurrence, even for the same definition.
use super::{function_grid::exact_segment, selection};
use crate::function::{
    Argument, Call, Column, Composite, Domain, GridLayout, SampleTable, SampleValue, Sampling,
};
use crate::Status;

#[derive(Debug)]
pub(crate) struct TableAxes(Vec<(usize, Vec<f32>)>);

impl TableAxes {
    pub fn new(table: &SampleTable) -> Self {
        Self(
            GridLayout::new(&table.axes)
                .active_indexed()
                .map(|(i, a)| (i, a.samples.iter().map(|s| s.value).collect()))
                .collect(),
        )
    }

    pub fn select(
        &self,
        table: &SampleTable,
        scope: &Composite,
        call: &Call,
        scratch: &mut selection::Selection,
        input: impl Fn(&str) -> f32,
    ) {
        selection::expand_grid(
            self.0.iter().map(|(i, keys)| {
                let axis = &table.axes[*i].id;
                let coordinate = input(axis);
                if table.sampling == Sampling::Ordinary {
                    if let Some(Argument::Input(id)) = call.arguments.get(axis) {
                        if let Some(Domain::Control(domain)) =
                            scope.inputs.iter().find(|p| p.id == *id).map(|p| p.domain)
                        {
                            let eps = 0.1f32.powi(domain.decimal_places);
                            return (
                                keys.len(),
                                crate::keyforms::find_key_segment(coordinate, keys, eps, eps * 1.5),
                            );
                        }
                    }
                }
                exact_segment(keys, coordinate, |v| *v)
            }),
            scratch,
        );
        if self.0.is_empty() {
            scratch.indices.clear();
            scratch.weights.clear();
        }
    }
}

pub(crate) fn sample_port(
    table: &SampleTable,
    port: &str,
    selection: &selection::Selection,
) -> Result<SampleValue, Status> {
    if port == SampleTable::DOMAIN && table.sampling == Sampling::Ordinary {
        return Ok(SampleValue::Shape);
    }
    let column = table
        .outputs
        .get(port)
        .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", port))?;
    if !selection.enabled || selection.indices.is_empty() {
        return Ok(SampleValue::Inactive);
    }
    let Column::Scalar { unit, values } = column else {
        return Ok(SampleValue::Shape);
    };
    let value = zipzi_eval::grid::scalar_cell(selection, values, table.sampling == Sampling::Exact);
    if !value.is_finite() {
        return Err(Status::error("NON_FINITE", port));
    }
    Ok(SampleValue::Scalar { unit: *unit, value })
}
