//! One coordinate system per view. Moving a cursor never mutates an argument.
//! Calls and ports are local to a definition, so a write also carries its path.
use crate::{Document, ObjectKind, ObjectRef};
use anyhow::Result;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use uuid::Uuid;
use zipzi_core::{
    BindingAxis,
    evaluation::stored_keyform_slot,
    function::{CHARACTER_INSTANCE, Domain, Input},
};

#[derive(Clone, Debug, PartialEq)]
pub struct FunctionView {
    pub instance: Option<String>,
    pub path: Vec<String>,
    pub definition: String,
    pub axis: Input,
    pub fixed: BTreeMap<String, f32>,
}

/// A parameter tab has its own lifetime even if X is opened, Y is opened,
/// and X is opened again without any model or pose changes.
pub(crate) struct ParameterAxis {
    id: Uuid,
    pub(super) parameter: String,
    rows: Mutex<Option<(u64, Arc<[GridRow]>)>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GridRow {
    pub mesh: ObjectRef,
    pub label: String,
    pub binding: String,
    pub extracted: bool,
    pub call: String,
    pub definition: String,
    pub output: String,
    pub axes: Vec<BindingAxis>,
    pub horizontal: usize,
    pub size: usize,
}

/// Capture the stored identity where available and reserve new sample IDs
/// before publishing the complete coordinate. Axis order is grid order.
#[derive(Debug, Clone, PartialEq)]
pub struct CellCoordinate {
    pub axis: String,
    pub sample: String,
    pub parameter: String,
    pub value: f32,
    pub insert: bool,
}
#[derive(Debug, Clone)]
pub struct GridCellEdit {
    pub(crate) view: Uuid,
    pub(crate) version: zipzi_sdk::Version,
    pub(crate) preview_revision: u64,
    pub(crate) row: GridRow,
    pub(crate) coordinates: Vec<CellCoordinate>,
    pub(crate) new_size: usize,
}
impl GridCellEdit {
    pub fn row(&self) -> &GridRow {
        &self.row
    }
    pub fn coordinates(&self) -> &[CellCoordinate] {
        &self.coordinates
    }
    pub fn new_size(&self) -> usize {
        self.new_size
    }
    pub fn interpolated_slice(&self) -> bool {
        self.coordinates
            .iter()
            .enumerate()
            .any(|(i, c)| i != self.row.horizontal && c.insert)
    }
}

#[derive(Debug, Clone)]
pub struct ParameterTimeline {
    pub context: FunctionView,
    /// The ruler edits the incoming value. Grid coordinates and Call arguments
    /// always use the resolved cursor, including when a link overrides it.
    pub input_cursor: f32,
    pub controls: Option<Arc<zipzi_core::function::ControlFrame>>,
    pub cursor: f32,
    pub rows: Arc<[GridRow]>,
    pub selected: Option<usize>,
    pub fixed_names: BTreeMap<String, String>,
    view: Uuid,
    version: zipzi_sdk::Version,
    preview_revision: u64,
    // One entry for each active dimension, in row order; no mesh data.
    samples: Vec<Vec<Option<usize>>>,
}

impl ParameterTimeline {
    pub fn interpolated_slice(&self, row: usize) -> bool {
        self.samples[row]
            .iter()
            .enumerate()
            .any(|(i, s)| i != self.rows[row].horizontal && s.is_none())
    }

    pub fn cell(&self, index: usize) -> Option<GridCellEdit> {
        let row = self.rows.get(index)?;
        let mut size = 1usize;
        let mut coordinates = vec![];
        for (n, axis) in row.axes.iter().enumerate() {
            let stored = self.samples[index][n].map(|i| &axis.samples[i]);
            size = size.checked_mul(axis.samples.len() + usize::from(stored.is_none()))?;
            let value = if n == row.horizontal {
                self.cursor
            } else {
                self.context.fixed[&axis.parameter_id]
            };
            coordinates.push(CellCoordinate {
                axis: axis.id.clone(),
                parameter: axis.parameter_id.clone(),
                sample: stored.map_or_else(|| Uuid::new_v4().to_string(), |s| s.id.clone()),
                value: stored.map_or(value, |s| s.value),
                insert: stored.is_none(),
            });
        }
        Some(GridCellEdit {
            view: self.view,
            version: self.version,
            preview_revision: self.preview_revision,
            row: row.clone(),
            coordinates,
            new_size: size,
        })
    }

    pub fn value_at(&self, fraction: f32) -> f32 {
        let Domain::Control(d) = self.context.axis.domain else {
            unreachable!()
        };
        let scale = 10f64.powi(d.decimal_places);
        let x = f64::from(d.minimum)
            + f64::from(fraction.clamp(0., 1.)) * (f64::from(d.maximum) - f64::from(d.minimum));
        (((x * scale).round() / scale) as f32).clamp(d.minimum, d.maximum)
    }
}

impl Document {
    pub fn open_parameter_timeline(&mut self, id: &str) -> Result<()> {
        self.focus_parameter(id)?;
        self.parameter_timeline = Some(ParameterAxis {
            id: Uuid::new_v4(),
            parameter: id.to_owned(),
            rows: Default::default(),
        });
        Ok(())
    }
    pub(crate) fn parameter_timeline_id(&self) -> Option<Uuid> {
        self.parameter_timeline.as_ref().map(|a| a.id)
    }

    pub fn parameter_timeline(&self) -> Option<ParameterTimeline> {
        let session = self.parameter_timeline.as_ref()?;
        let version = self.session.version();
        let model = self.session.document();
        let parameter = model.parameter(&session.parameter)?;
        let input_cursor = self.authoring_input_value(parameter);
        let (values, controls) = self.authoring_parameters(&model).ok()?;
        let mut cache = session.rows.lock().ok()?;
        if cache
            .as_ref()
            .is_none_or(|(revision, _)| *revision != version.revision)
        {
            let rows = model
                .binding_order()
                .iter()
                .filter_map(|id| {
                    let source = model.mesh_grid(id)?;
                    if !source
                        .call
                        .arguments
                        .values()
                        .any(|p| p.input() == Some(&session.parameter))
                    {
                        return None;
                    }
                    let binding = model.binding(id)?;
                    // The native projection preserves the grid for its owning
                    // tools. A remapped or fixed input isn't that grid's axis.
                    let mut extracted = false;
                    if let Some(program) = model.function_program() {
                        let path = program.output_path(CHARACTER_INSTANCE, id).ok()?;
                        if path.len() > 1 {
                            extracted = true;
                            let edge = model
                                .function_calls(CHARACTER_INSTANCE)
                                .find(|a| a.id == path[0])?;
                            if source
                                .call
                                .arguments
                                .values()
                                .filter_map(|a| a.input())
                                .any(|p| edge.arguments.get(p).and_then(|v| v.input()) != Some(p))
                            {
                                return None;
                            }
                        }
                    }
                    let axes: Vec<_> = binding
                        .axes
                        .iter()
                        .filter(|a| !a.parameter_id.is_empty())
                        .cloned()
                        .collect();
                    let horizontal = axes
                        .iter()
                        .position(|a| a.parameter_id == session.parameter)?;
                    let mesh = model.mesh(&binding.mesh_id)?;
                    Some(GridRow {
                        mesh: ObjectRef::new(ObjectKind::Mesh, &mesh.id),
                        label: mesh.name.clone(),
                        binding: id.clone(),
                        extracted,
                        call: source.call.id.clone(),
                        definition: source.call.function_id.clone(),
                        output: source.definition.output_id.clone(),
                        axes,
                        horizontal,
                        size: source.definition.keyforms.len(),
                    })
                })
                .collect::<Vec<_>>();
            *cache = Some((version.revision, rows.into()));
        }
        let rows = cache.as_ref()?.1.clone();
        drop(cache);
        let mut fixed = BTreeMap::new();
        let mut fixed_names = BTreeMap::new();
        let samples = rows
            .iter()
            .map(|row| {
                row.axes
                    .iter()
                    .map(|axis| {
                        let id = &axis.parameter_id;
                        if id != &session.parameter {
                            fixed.insert(id.clone(), values[id]);
                            fixed_names
                                .entry(id.clone())
                                .or_insert_with(|| model.parameter(id).unwrap().name.clone());
                        }
                        stored_keyform_slot(&*model, &values, std::slice::from_ref(axis))
                    })
                    .collect()
            })
            .collect();
        // A call may depend on inputs outside the grid's visible axes.
        if model.function_program().is_some() {
            fixed.extend(
                values
                    .iter()
                    .filter(|(id, _)| *id != &session.parameter)
                    .map(|(id, v)| (id.clone(), *v)),
            );
        }
        let selected = rows
            .iter()
            .position(|r| self.context().selection.as_ref() == Some(&r.mesh));
        Some(ParameterTimeline {
            context: FunctionView {
                instance: Some(CHARACTER_INSTANCE.into()),
                path: vec![],
                definition: CHARACTER_INSTANCE.into(),
                axis: Input::from_parameter(parameter.clone()).0,
                fixed,
            },
            input_cursor,
            controls,
            cursor: values[&session.parameter],
            rows,
            selected,
            fixed_names,
            view: session.id,
            version,
            preview_revision: self.preview_revision(),
            samples,
        })
    }
}
