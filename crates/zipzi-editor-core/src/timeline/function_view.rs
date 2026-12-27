//! One coordinate system per view. Moving a cursor never mutates an argument.
//! Calls and ports are local to a definition, so a write also carries its path.
use crate::{Document, ObjectKind, ObjectRef};
use anyhow::Result;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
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
    linked_preview: bool,
    pub(super) preview: Option<super::ParameterPreview>,
    rows: Mutex<Option<GridRows>>,
}

struct GridRows {
    groups: Arc<[super::ParameterGroup]>,
    shared: Arc<[super::SharedSampleRow]>,
    properties: Arc<[super::ParameterPropertyRow]>,
    other_bone_curves: Arc<HashSet<String>>,
    revision: u64,
    rows: Arc<[GridRow]>,
    by_target: HashMap<ObjectRef, Vec<usize>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeshColumn {
    Geometry,
    DrawOrder,
    Appearance(zipzi_core::document::MeshAppearanceChannel),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParameterGridKind {
    Ordinary,
    Column(MeshColumn),
    Steps,
    Deform,
    Appearance(zipzi_core::document::MeshAppearanceChannel),
}
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeMember {
    pub application: String,
    pub label: String,
    pub property: zipzi_core::function::PropertyKey,
    pub output: String,
    pub shared: bool,
    /// Compatible destination binding IDs and labels on this object.
    pub destinations: Vec<(String, String)>,
}

mod rows;

#[derive(Debug, Clone, PartialEq)]
pub struct GridRow {
    pub members: Vec<ShapeMember>,
    pub(super) layout_impact: Option<Arc<str>>,
    pub target: ObjectRef,
    pub label: String,
    pub binding: String,
    pub kind: ParameterGridKind,
    pub extracted: bool,
    pub can_rejoin: bool,
    pub call: String,
    pub definition: String,
    pub output: String,
    pub axes: Vec<BindingAxis>,
    pub horizontal: usize,
    pub size: usize,
}

impl GridRow {
    pub fn editable_grid(&self) -> bool {
        !self.extracted
            || self.kind == ParameterGridKind::Ordinary
                && matches!(self.target.kind, ObjectKind::Bone | ObjectKind::Deformer)
    }
    pub fn can_remove_sample(&self) -> bool {
        self.editable_grid()
            && (self.axes[self.horizontal].samples.len() > 1
                || (self.kind == ParameterGridKind::Ordinary
                    && self.size == 1
                    && !self.has_external_readers()
                    && matches!(
                        self.target.kind,
                        ObjectKind::Mesh | ObjectKind::Deformer | ObjectKind::Bone
                    )))
    }

    /// An automatic canvas preview may insert a whole local slice. Other
    /// objects or graph readers need the explicit shared-layout review.
    pub fn has_external_readers(&self) -> bool {
        self.layout_impact.is_some()
            || self.target.kind == ObjectKind::Mesh && self.members.iter().any(|m| m.shared)
    }

    pub fn shared_layout(&self) -> bool {
        match self.target.kind {
            ObjectKind::Mesh => {
                self.layout_impact.is_some() || self.members.iter().any(|m| m.shared)
            }
            ObjectKind::Bone | ObjectKind::Deformer => {
                self.members.len() > 1
                    || self.layout_impact.is_some()
                    || self.members.iter().any(|m| m.shared)
            }
            _ => false,
        }
    }
    pub fn member_names(&self) -> String {
        self.members
            .iter()
            .map(|m| m.label.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
    pub fn disconnect(&self) -> Option<zipzi_core::function::FunctionEdit> {
        use zipzi_core::function::FunctionEdit as E;
        let id = self.binding.clone();
        match self.kind {
            ParameterGridKind::Steps => Some(E::RemoveDiscrete { id }),
            ParameterGridKind::Ordinary => None,
            ParameterGridKind::Column(_) => Some(E::DisconnectColumn { application: id }),
            ParameterGridKind::Deform => Some(E::RemoveDeformGrid { id }),
            ParameterGridKind::Appearance(_) => Some(E::RemoveMeshAppearance { id }),
        }
    }
    pub fn binding_ref(&self) -> ObjectRef {
        if self.kind != ParameterGridKind::Ordinary {
            return self.target.clone();
        }
        ObjectRef::new(
            if self.target.kind == ObjectKind::Glue {
                ObjectKind::GlueBinding
            } else if self.target.kind == ObjectKind::Mesh {
                ObjectKind::MeshBinding
            } else {
                ObjectKind::SceneBinding
            },
            &self.binding,
        )
    }
}

/// Borrow only the addressing metadata. Keep the typed shape payload with
/// the model, including when checking a freshly resampled cell in a draft.
pub(crate) struct OrdinaryGridSource<'a> {
    pub call: &'a zipzi_core::function::Call,
    pub output: &'a str,
    pub size: usize,
    pub slot: Option<usize>,
}

impl<'a> OrdinaryGridSource<'a> {
    pub fn resolve(
        model: &'a zipzi_core::state::DocumentState,
        binding: &ObjectRef,
        samples: Option<&BTreeMap<String, String>>,
    ) -> Option<Self> {
        use zipzi_core::state::SceneFunction;
        fn from_table<'a>(
            call: &'a zipzi_core::function::Call,
            output: &'a str,
            table: &'a zipzi_core::function::Grid<impl zipzi_core::function::GridRow>,
            samples: Option<&BTreeMap<String, String>>,
        ) -> Option<OrdinaryGridSource<'a>> {
            let slot = samples
                .map(|address| {
                    zipzi_core::function::GridLayout::new(&table.axes).resolve(address, &table.rows)
                })
                .transpose()
                .ok()?;
            Some(OrdinaryGridSource {
                call,
                output,
                size: table.rows.len(),
                slot,
            })
        }
        match binding.kind {
            ObjectKind::MeshBinding | ObjectKind::SceneBinding
                if let Some(f) = model.property_table(&binding.id) =>
            {
                let layout = zipzi_core::function::GridLayout::new(&f.definition.axes);
                let size = layout.row_count().ok()?;
                let slot = samples
                    .map(|addr| layout.resolve_address(addr, size))
                    .transpose()
                    .ok()?;
                Some(OrdinaryGridSource {
                    call: &f.call,
                    output: zipzi_core::function::SampleTable::DOMAIN,
                    size,
                    slot,
                })
            }
            ObjectKind::GlueBinding => {
                let f = model.glue_grid(&binding.id)?;
                from_table(
                    &f.call,
                    &f.definition.output_id,
                    &f.definition.table,
                    samples,
                )
            }
            ObjectKind::SceneBinding => match model.scene_function(&binding.id)? {
                SceneFunction::Part(f) => from_table(
                    &f.call,
                    &f.definition.output_id,
                    &f.definition.table,
                    samples,
                ),
                SceneFunction::Properties(_) => unreachable!(),
            },
            _ => None,
        }
    }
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
impl CellCoordinate {
    pub(crate) fn insertion(&self) -> Option<zipzi_core::document::GridOperation> {
        self.insert
            .then(|| zipzi_core::document::GridOperation::InsertSample {
                axis_id: self.axis.clone(),
                id: self.sample.clone(),
                value: self.value,
            })
    }
}
#[derive(Debug, Clone)]
pub struct GridCellEdit {
    pub(crate) source: ParameterTimelineSource,
    pub(crate) row: GridRow,
    pub(crate) coordinates: Vec<CellCoordinate>,
    pub(crate) new_size: usize,
    pub new_dimensions: Vec<usize>,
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

/// A stored scalar and its stable edit address. Absolute columns are owned by
/// their application, while an additive table is addressed by definition and port.
#[derive(Clone)]
pub struct GridScalar {
    pub value: f32,
    samples: BTreeMap<String, String>,
    target: ScalarTarget,
}

#[derive(Clone)]
enum ScalarTarget {
    Column(String),
    Appearance { function: String, output: String },
}

impl GridScalar {
    pub fn is_absolute(&self) -> bool {
        matches!(self.target, ScalarTarget::Column(_))
    }

    pub fn edit(&self, value: f32) -> zipzi_core::function::FunctionEdit {
        use zipzi_core::function::FunctionEdit;
        let samples = self.samples.clone();
        match &self.target {
            ScalarTarget::Column(application) => FunctionEdit::SetColumnScalar {
                application: application.clone(),
                samples,
                value: value.into(),
            },
            ScalarTarget::Appearance { function, output } => FunctionEdit::SetScalarCell {
                function: function.clone(),
                output: output.clone(),
                samples,
                value,
            },
        }
    }
}

#[derive(Debug, Clone)]
pub struct ParameterTimeline {
    pub groups: Arc<[super::ParameterGroup]>,
    pub shared: Arc<[super::SharedSampleRow]>,
    pub context: FunctionView,
    pub linked_preview: bool,
    pub isolated: bool,
    /// Public input and linked result remain independent of the grid cursor.
    pub linked_cursor: f32,
    pub input_cursor: f32,
    /// Resolved value before restoring the editable endpoint of a repeat axis.
    pub evaluated_cursor: f32,
    pub controls: Option<Arc<zipzi_core::function::ControlFrame>>,
    pub cursor: f32,
    pub rows: Arc<[GridRow]>,
    pub properties: Arc<[super::ParameterPropertyRow]>,
    pub(crate) other_bone_curves: Arc<HashSet<String>>,
    pub(super) selected_properties: Vec<super::ParameterRowId>,
    pub selected: Option<usize>,
    pub(crate) selected_rows: Vec<usize>,
    pub fixed_names: BTreeMap<String, String>,
    pub(super) inputs: zipzi_core::PreviewValues,
    source: ParameterTimelineSource,
    // One entry for each active dimension, in row order; no mesh data.
    samples: Vec<Vec<Option<usize>>>,
}

/// Also distinguishes Undo back to identical content and reopening the same tab.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParameterTimelineSource {
    view: Uuid,
    pub(crate) version: zipzi_sdk::Version,
    preview_revision: u64,
    selection_revision: u64,
    row_revision: u64,
    linked: bool,
}
impl ParameterTimeline {
    pub fn source(&self) -> ParameterTimelineSource {
        self.source
    }
    /// A horizontal sample alone is not a stored shape on an interpolated slice.
    pub fn has_keyform(&self, row: usize) -> bool {
        self.samples[row].iter().all(Option::is_some)
    }

    pub fn interpolated_slice(&self, row: usize) -> bool {
        self.samples[row]
            .iter()
            .enumerate()
            .any(|(i, s)| i != self.rows[row].horizontal && s.is_none())
    }

    pub fn stored_scalar(
        &self,
        model: &zipzi_core::state::DocumentState,
        index: usize,
    ) -> Option<GridScalar> {
        use zipzi_core::function::{FunctionDef, GridLayout};
        let row = self.rows.get(index)?;
        if self.linked_preview || !self.has_keyform(index) {
            return None;
        }
        let target = match row.kind {
            ParameterGridKind::Column(MeshColumn::Appearance(_)) => {
                ScalarTarget::Column(row.binding.clone())
            }
            ParameterGridKind::Appearance(_) => ScalarTarget::Appearance {
                function: row.definition.clone(),
                output: row.output.clone(),
            },
            _ => return None,
        };
        let FunctionDef::Table(table) = model.function_definition(&row.definition)? else {
            return None;
        };
        let (_, values) = table.scalar(&row.output)?;
        let samples = row
            .axes
            .iter()
            .zip(&self.samples[index])
            .map(|(axis, slot)| Some((axis.id.clone(), axis.samples.get((*slot)?)?.id.clone())))
            .collect::<Option<BTreeMap<_, _>>>()?;
        let slot = GridLayout::new(&table.axes)
            .resolve_address(&samples, values.len())
            .ok()?;
        Some(GridScalar {
            value: values[slot],
            samples,
            target,
        })
    }

    pub fn cell(&self, index: usize) -> Option<GridCellEdit> {
        if self.linked_preview {
            return None;
        }
        let row = self.rows.get(index)?;
        let mut coordinates = vec![];
        for (n, axis) in row.axes.iter().enumerate() {
            let stored = self.samples[index][n].map(|i| &axis.samples[i]);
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
        let (new_dimensions, size) = zipzi_core::function::GridLayout::new(&row.axes)
            .preview_insertions(coordinates.iter().filter_map(CellCoordinate::insertion))
            .ok()?;
        Some(GridCellEdit {
            new_dimensions,
            source: self.source,
            row: row.clone(),
            coordinates,
            new_size: size,
        })
    }

    pub fn row_selected(&self, index: usize) -> bool {
        self.selected_rows.binary_search(&index).is_ok()
    }

    pub(crate) fn selected_cell_edits(&self) -> Result<Vec<GridCellEdit>> {
        self.missing_selected_rows()
            .map(|index| {
                self.cell(index)
                    .ok_or_else(|| anyhow::anyhow!("Invalid grid coordinate"))
            })
            .collect()
    }

    pub fn missing_selected_rows(&self) -> impl Iterator<Item = usize> + '_ {
        self.selected_rows
            .iter()
            .copied()
            .filter(|&index| !self.has_keyform(index))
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
        self.clear_parameter_preview();
        self.clear_shape_slice();
        self.parameter_timeline = Some(ParameterAxis {
            id: Uuid::new_v4(),
            parameter: id.to_owned(),
            linked_preview: false,
            preview: None,
            rows: Default::default(),
        });
        self.set_linked_preview(false)
    }

    pub(crate) fn linked_preview(&self) -> bool {
        self.parameter_timeline
            .as_ref()
            .is_some_and(|s| s.linked_preview)
    }
    pub fn shape_slice(&self) -> &zipzi_core::PreviewValues {
        self.session.preview.shape_slice()
    }
    pub(crate) fn clear_shape_slice(&mut self) {
        if !self.shape_slice().is_empty() {
            self.replace_shape_slice(Default::default());
        }
        if let Some(axis) = self.parameter_timeline.as_mut() {
            axis.linked_preview = false;
        }
    }

    pub fn set_linked_preview(&mut self, linked: bool) -> Result<()> {
        anyhow::ensure!(!self.has_pending_edit(), "Finish the pending edit");
        let view = self
            .parameter_timeline()
            .ok_or_else(|| anyhow::anyhow!("No parameter axis"))?;
        let axis = view.context.axis.id;
        let driven = view
            .controls
            .as_ref()
            .is_some_and(|f| f.contributions.iter().any(|c| c.parameter == axis));
        let mut slice = zipzi_core::PreviewValues::new();
        if driven && !linked {
            slice.insert(axis, view.linked_cursor);
            for id in view.fixed_names.keys() {
                slice.insert(id.clone(), view.context.fixed[id]);
            }
        }
        let session = self.parameter_timeline.as_mut().unwrap();
        session.linked_preview = linked && driven;
        self.replace_shape_slice(slice);
        Ok(())
    }

    pub(crate) fn locate_shape(&mut self, axis: &str, value: f32) -> Result<()> {
        anyhow::ensure!(
            self.parameter_timeline
                .as_ref()
                .is_some_and(|a| a.parameter == axis)
                && self.shape_slice().contains_key(axis)
                && !self.has_pending_edit(),
            "Shape axis changed"
        );
        anyhow::ensure!(
            self.model()
                .parameter(axis)
                .is_some_and(|p| (p.minimum..=p.maximum).contains(&value)),
            "Invalid shape coordinate"
        );
        let mut slice = self.shape_slice().clone();
        if slice.insert(axis.to_owned(), value) != Some(value) {
            self.replace_shape_slice(slice);
        }
        Ok(())
    }

    pub(crate) fn parameter_timeline_id(&self) -> Option<Uuid> {
        self.parameter_timeline.as_ref().map(|a| a.id)
    }

    pub(crate) fn parameter_timeline_source(&self) -> Option<ParameterTimelineSource> {
        let session = self.parameter_timeline.as_ref()?;
        Some(ParameterTimelineSource {
            view: session.id,
            version: self.session.version(),
            preview_revision: self.preview_revision(),
            selection_revision: self.context().selection_revision,
            row_revision: self
                .tabs
                .parameter_rows
                .get(&session.parameter)
                .map_or(0, |r| r.revision),
            linked: session.linked_preview,
        })
    }

    pub(crate) fn keyform_grid_selection(
        &self,
        parameter: &str,
    ) -> Option<crate::ParameterTimeline> {
        if !self.character_axis_active() || self.parameter_timeline.as_ref()?.parameter != parameter
        {
            return None;
        }
        self.parameter_timeline()
    }

    pub fn parameter_timeline(&self) -> Option<ParameterTimeline> {
        let session = self.parameter_timeline.as_ref()?;
        let source = self.parameter_timeline_source()?;
        let snapshot = self.view();
        let model = snapshot.model();
        let parameter = model.parameter(&session.parameter)?;
        let input_cursor = self.parameter_edit_input(parameter);
        let (mut values, controls) = self.authoring_parameters(model).ok()?;
        let evaluated_cursor = values[&session.parameter];
        // A fixed axis is just as much part of the authored cell address as
        // the horizontal one. Do not replace a linked result with its input.
        if !session.linked_preview {
            for (id, value) in &mut values {
                let p = model.parameter(id)?;
                if p.repeat
                    && !self.shape_slice().contains_key(id)
                    && !controls
                        .as_ref()
                        .is_some_and(|f| f.contributions.iter().any(|c| c.parameter == *id))
                {
                    *value = self.parameter_edit_input(p);
                }
            }
        }
        let mut cache = session.rows.lock().ok()?;
        if cache
            .as_ref()
            .is_none_or(|cached| cached.revision != source.version.revision)
        {
            *cache = Some(GridRows::build(
                &snapshot,
                &session.parameter,
                source.version.revision,
            )?);
        }
        let cached = cache.as_ref()?;
        let rows = cached.rows.clone();
        let selection = &self.context().selections;
        let mut selected_rows: Vec<_> = selection
            .iter()
            .filter_map(|target| {
                // Selecting a bone with independent curves cannot implicitly key its pose.
                if cached
                    .properties
                    .iter()
                    .any(|p| &p.property.target == target)
                {
                    return None;
                }
                // Multiple rows for one object require an explicit binding.
                match cached.by_target.get(target)?.as_slice() {
                    [index] => Some(*index),
                    indices => {
                        let binding = self.context().active_binding.as_ref()?;
                        indices
                            .iter()
                            .copied()
                            .find(|&index| rows[index].binding_ref() == *binding)
                    }
                }
            })
            .collect();
        let groups = cached.groups.clone();
        let properties = cached.properties.clone();
        let other_bone_curves = cached.other_bone_curves.clone();
        let shared = cached.shared.clone();
        let mut selected_properties = Vec::new();
        if let Some(selected) = self.tabs.parameter_rows.get(&session.parameter)
            && selected.selection_revision == source.selection_revision
        {
            selected_rows = rows
                .iter()
                .enumerate()
                .filter_map(|(i, r)| {
                    selected
                        .ids
                        .contains(&super::ParameterRowId::Grid(r.binding.clone()))
                        .then_some(i)
                })
                .collect();
            selected_properties = properties
                .iter()
                .map(|r| r.id())
                .filter(|id| selected.ids.contains(id))
                .collect();
        }
        selected_rows.sort_unstable();
        let selected = selected_rows
            .first()
            .copied()
            .filter(|_| selection.len() == 1);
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
                        if matches!(
                            row.kind,
                            ParameterGridKind::Ordinary | ParameterGridKind::Column(_)
                        ) {
                            stored_keyform_slot(&*model, &values, std::slice::from_ref(axis))
                        } else {
                            // Direct tracks and grids do not snap to slider precision.
                            let value = values[id];
                            let i = axis.keys.partition_point(|&key| key < value);
                            (axis.keys.get(i) == Some(&value)).then_some(i)
                        }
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
        Some(ParameterTimeline {
            groups,
            shared,
            context: FunctionView {
                instance: Some(CHARACTER_INSTANCE.into()),
                path: vec![],
                definition: CHARACTER_INSTANCE.into(),
                axis: Input::from_parameter(parameter.clone()).0,
                fixed,
            },
            input_cursor,
            evaluated_cursor,
            linked_preview: session.linked_preview,
            isolated: self.shape_slice().contains_key(&session.parameter),
            linked_cursor: controls
                .as_ref()
                .and_then(|frame| {
                    frame
                        .contributions
                        .iter()
                        .rev()
                        .find(|c| c.parameter == session.parameter)
                })
                .map_or(input_cursor, |c| c.after),
            controls,
            cursor: values[&session.parameter],
            inputs: values,
            rows,
            selected,
            selected_rows,
            properties,
            other_bone_curves,
            selected_properties,
            fixed_names,
            source,
            samples,
        })
    }
}

/// A removal is a horizontal axis sample, never the cell under the playhead.
/// Keep the exact sample IDs and the entire originating selection for review.
#[derive(Debug, Clone, PartialEq)]
pub struct GridSampleRemoval {
    pub(crate) source: ParameterTimelineSource,
    pub(crate) rows: Vec<GridSampleChange>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GridSampleChange {
    pub(crate) target: ObjectRef,
    pub(crate) binding: ObjectRef,
    pub(crate) independent: Option<(ParameterGridKind, String)>,
    pub(crate) shared_layout: bool,
    pub(crate) sample: String,
    pub label: String,
    pub before: usize,
    pub after: usize,
}

impl GridSampleRemoval {
    pub fn changes(&self) -> &[GridSampleChange] {
        &self.rows
    }

    pub fn removed_count(&self) -> usize {
        self.rows.iter().map(|row| row.before - row.after).sum()
    }
}

impl ParameterTimeline {
    pub fn removal_at_cursor(&self) -> Option<GridSampleRemoval> {
        if self.linked_preview || self.selected_rows.is_empty() {
            return None;
        }
        let mut seen = std::collections::HashSet::new();
        let mut rows = Vec::new();
        for &i in &self.selected_rows {
            let row = &self.rows[i];
            let axis = &row.axes[row.horizontal];
            if !row.can_remove_sample() {
                return None;
            }
            let sample = axis.samples.iter().find(|s| s.value == self.cursor)?;
            // A multi-selection may reference the very same axis sample
            // via two different bindings. Count and delete it just once.
            if row.shared_layout() && !seen.insert((&row.definition, &sample.id)) {
                continue;
            }
            rows.push(GridSampleChange {
                target: row.target.clone(),
                binding: row.binding_ref(),
                independent: match row.kind {
                    ParameterGridKind::Ordinary => None,
                    ParameterGridKind::Column(_)
                    | ParameterGridKind::Steps
                    | ParameterGridKind::Deform => Some((row.kind, row.binding.clone())),
                    ParameterGridKind::Appearance(_) => Some((row.kind, row.definition.clone())),
                },
                shared_layout: row.shared_layout(),
                sample: sample.id.clone(),
                label: if let Some(impact) = &row.layout_impact {
                    impact.to_string()
                } else if row.shared_layout() {
                    format!("{} · {}", row.label, row.member_names())
                } else {
                    row.label.clone()
                },
                before: row.size,
                after: row.size - row.size / axis.samples.len(),
            });
        }
        Some(GridSampleRemoval {
            source: self.source,
            rows,
        })
    }
}
