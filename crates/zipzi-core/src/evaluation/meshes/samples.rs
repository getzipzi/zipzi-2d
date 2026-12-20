//! Character calls can override one mesh without changing the selection
//! shared by all ordinary grids. Keep only the channels supplied this frame.
use super::super::{prepared::StaticGeometry, selection::Selection, VertexTrace};
use super::{EvalContext, EvaluationModel, Status, Vec2};
use crate::function::{
    Application, Column, ControlFrame, FunctionDef, GridAxis, GridLayout, PropertyKey, SampleValue,
    Target, CHARACTER_INSTANCE,
};
use std::{collections::HashMap, sync::Arc};

#[derive(Default)]
pub(super) struct MeshSamples<'a> {
    pub(super) coordinates: HashMap<&'a str, Option<Arc<Selection>>>,
    pub(super) positions: HashMap<&'a str, (&'a [Arc<Vec<Vec2>>], Arc<Selection>)>,
    pub(super) orders: HashMap<&'a str, (&'a [Option<f32>], Arc<Selection>)>,
    pub(super) absolute: HashMap<&'a str, [Option<f32>; 7]>,
    pub(super) offsets: HashMap<&'a str, [Option<f32>; 7]>,
    pub(super) deforms: HashMap<&'a str, DeformSample<'a>>,
}

impl<'a> MeshSamples<'a> {
    pub(super) fn collect(
        doc: &'a impl EvaluationModel,
        controls: Option<&ControlFrame>,
        state: &EvalContext<'_>,
    ) -> Result<Self, Status> {
        let mut result = Self::default();
        let Some(model) = doc.character_calls() else {
            return Ok(result);
        };
        let is_mesh = |a: &Application| {
            state.exclusions.includes(a)
                && (matches!(a.target, Target::MeshDomain { .. })
                    || a.target.mesh_absolute().is_some()
                    || a.mesh_appearance().is_some()
                    || a.mesh_deform().is_some())
        };
        if !model.function_applications(CHARACTER_INSTANCE).any(is_mesh) {
            return Ok(result);
        }
        let args = state
            .frame
            .parameters
            .iter()
            .map(|v| (v.id.clone(), v.value))
            .collect();
        let calls =
            model.sample_calls_with_controls(CHARACTER_INSTANCE, &args, controls, is_mesh)?;
        for (app, sample) in calls {
            if let Target::MeshDomain { mesh_id } = &app.target {
                if sample.value == SampleValue::Shape {
                    result.coordinates.insert(mesh_id, sample.selection);
                }
                continue;
            }
            if let Some((mesh, channel)) = app.mesh_appearance() {
                if let Some(value) = sample.scalar() {
                    result.offsets.entry(mesh).or_default()[channel as usize] = Some(value);
                }
                continue;
            }
            if sample.value == SampleValue::Inactive {
                continue;
            }
            let key = app.target.mesh_absolute();
            if let Some(PropertyKey::MeshAppearance { mesh, channel }) = key {
                result.absolute.entry(mesh).or_default()[*channel as usize] = sample.scalar();
                continue;
            }
            let Some(selection) = sample.selection else {
                continue;
            };
            let program = model.function_program().unwrap();
            let (_, _, port) = program.output_source(CHARACTER_INSTANCE, &app.output_id)?;
            let Some(FunctionDef::Table(grid)) = program.definition(&sample.definition) else {
                unreachable!("validated mesh table")
            };
            match (key, &grid.outputs[port]) {
                (Some(PropertyKey::MeshGeometry { mesh }), Column::Positions { values, .. }) => {
                    result.positions.insert(mesh, (values, selection));
                }
                (Some(PropertyKey::MeshOrder { mesh }), Column::OptionalOrder { values }) => {
                    result.orders.insert(mesh, (values, selection));
                }
                (None, Column::VertexOffsets { values }) if sample.value == SampleValue::Shape => {
                    let mesh = app.mesh_deform().expect("validated mesh deform target");
                    result.deforms.insert(
                        mesh,
                        DeformSample {
                            application: &app.id,
                            axes: &grid.axes,
                            rows: values,
                            selection,
                        },
                    );
                }
                _ => unreachable!("validated mesh output"),
            }
        }
        Ok(result)
    }
}

pub(super) struct DeformSample<'a> {
    application: &'a str,
    axes: &'a [GridAxis],
    rows: &'a [Arc<Vec<crate::skeleton::MeshVertexOffset>>],
    selection: Arc<Selection>,
}

impl DeformSample<'_> {
    pub(super) fn apply(
        &self,
        mesh: &crate::Mesh,
        geometry: &StaticGeometry,
        positions: &mut [Vec2],
        trace: Option<&mut VertexTrace>,
    ) -> Result<(), Status> {
        let sel = &self.selection;
        if !sel.enabled {
            return Ok(());
        }
        super::apply_deform(
            &mesh.id,
            geometry.vertex_slots(mesh),
            self.rows,
            sel,
            positions,
        )?;
        if let Some(trace) = trace {
            let layout = GridLayout::new(self.axes);
            for (&index, &weight) in sel.indices.iter().zip(&sel.weights) {
                let samples = layout
                    .coordinates_at(index)
                    .map(|(_, s)| s.id.clone())
                    .collect::<Vec<_>>();
                trace.form("parameter_deform", self.application, &samples, weight)?;
            }
            trace.stage("parameter_deform", positions);
        }
        Ok(())
    }
}
