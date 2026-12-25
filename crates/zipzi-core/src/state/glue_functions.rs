//! The Glue object retains its endpoints and base strength. A binding, including
//! an explicitly created empty binding, owns an independent intensity grid.
use super::shape_functions::{project_axes, split_axes};
use super::*;
use crate::evaluation::{GlueView, GridAxes};
use crate::function::{OrdinaryGrid, Target};
use crate::SceneReference;

#[derive(Debug, PartialEq)]
pub(crate) struct GlueSource {
    pub(super) id: String,
    pub(super) runtime_id: String,
    pub(super) name: String,
    pub(super) mesh_a_id: SceneReference,
    pub(super) mesh_b_id: SceneReference,
    pub(super) pairs: Vec<GlueVertexPair>,
    pub(super) intensity: f32,
    pub(super) function: Option<ShapeFunction<OrdinaryGrid<GlueKeyform>>>,
}

impl FunctionPayload for Glue {
    type Source = GlueSource;
    type Layout = Option<Arc<Self::Source>>;

    fn into_source(self, previous: Self::Layout) -> Self::Source {
        let old = previous.as_ref().and_then(|g| g.function.as_ref());
        let function = self.binding.map(|binding| {
            let (axes, arguments) = split_axes(binding.axes);
            ShapeFunction::new(
                old,
                "glue",
                self.id.clone(),
                OrdinaryGrid {
                    output_id: old
                        .map_or_else(|| "intensity".into(), |f| f.definition.output_id.clone()),
                    table: crate::function::Grid {
                        axes,
                        rows: binding.keyforms,
                    },
                },
                arguments,
                Target::Glue {
                    glue_id: self.id.clone(),
                },
            )
        });
        GlueSource {
            id: self.id,
            runtime_id: self.runtime_id,
            name: self.name,
            mesh_a_id: self.mesh_a_id,
            mesh_b_id: self.mesh_b_id,
            pairs: self.pairs,
            intensity: self.intensity,
            function,
        }
    }

    fn project(source: &Self::Source) -> Self {
        Glue {
            id: source.id.clone(),
            runtime_id: source.runtime_id.clone(),
            name: source.name.clone(),
            mesh_a_id: source.mesh_a_id.clone(),
            mesh_b_id: source.mesh_b_id.clone(),
            pairs: source.pairs.clone(),
            intensity: source.intensity,
            binding: source.function.as_ref().map(|f| GlueBinding {
                axes: project_axes(&f.definition.table.axes, &f.call),
                keyforms: f.definition.table.rows.clone(),
            }),
        }
    }
}

impl DocumentState {
    pub fn glue_grid(&self, id: &str) -> Option<&ShapeFunction<OrdinaryGrid<GlueKeyform>>> {
        self.content.glues.get(id)?.source()?.function.as_ref()
    }

    pub(crate) fn glue_view(&self, id: &str) -> Option<GlueView<'_>> {
        let source = self.content.glues.get(id)?.source()?;
        Some(GlueView {
            id: &source.id,
            mesh_a_id: &source.mesh_a_id,
            mesh_b_id: &source.mesh_b_id,
            pairs: &source.pairs,
            intensity: source.intensity,
            binding: source.function.as_ref().map(|f| {
                (
                    GridAxes::Function(&f.definition.table.axes, &f.call),
                    f.definition.table.rows.as_slice(),
                )
            }),
        })
    }
}
