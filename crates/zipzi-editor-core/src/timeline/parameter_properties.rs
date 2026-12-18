//! Resolve scalar applications on a character axis. Each contribution keeps
//! its own identity even when two applications share a property or a producer.
use super::{ParameterTimeline, ParameterTimelineSource, TimelineChannelId};
use crate::{Document, DocumentId, EditTarget, Editor, ObjectRef};
use anyhow::{Result, anyhow, ensure};
use zipzi_core::{
    document::ExpressionBlend as Blend,
    function::{
        CHARACTER_INSTANCE as ROOT, FunctionDef, FunctionEdit, FunctionValue, PropertyAddress,
        Target, Unit, constraint_input, constraint_input_unit,
    },
    skeleton::{BoneChannel, Channel, ConstraintChannel as C},
    state::DocumentState,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ParameterRowId {
    Grid(String),
    Property {
        application: String,
        call: String,
        source: String,
    },
}

#[derive(Clone, Debug)]
pub struct ParameterProperty {
    pub channel: TimelineChannelId,
    pub name: String,
    pub runtime_id: String,
    pub range: (f32, f32),
    pub address: PropertyAddress,
    pub unit: Unit,
    pub neutral: f32,
    pub overrides_rotation: bool,
}

#[derive(Clone, Debug)]
pub struct ParameterPropertyRow {
    pub axis: String,
    pub property: ParameterProperty,
    pub application: String,
    pub call: String,
    pub source: String,
    pub local: bool,
}

impl ParameterPropertyRow {
    pub fn id(&self) -> ParameterRowId {
        ParameterRowId::Property {
            application: self.application.clone(),
            call: self.call.clone(),
            source: self.source.clone(),
        }
    }
}

fn property(
    model: &DocumentState,
    channel: TimelineChannelId,
    application: Option<String>,
    blend: Blend,
) -> Option<ParameterProperty> {
    use super::projection::skeletal_channel_label;
    let (name, runtime_id, range, address, unit, neutral) = match &channel {
        TimelineChannelId::Parameter(id) => {
            let p = model.parameter(id)?;
            let (range, unit, neutral) = match blend {
                Blend::Add => (
                    (p.minimum - p.maximum, p.maximum - p.minimum),
                    Unit::Control,
                    0.,
                ),
                Blend::Multiply => ((-f32::MAX, f32::MAX), Unit::Ratio, 1.),
                Blend::Overwrite => ((p.minimum, p.maximum), Unit::Control, p.default_value),
            };
            (
                if p.name.is_empty() {
                    p.runtime_id.clone()
                } else {
                    p.name.clone()
                },
                p.runtime_id.clone(),
                range,
                PropertyAddress::Parameter {
                    parameter: id.clone(),
                    application,
                    blend,
                },
                unit,
                neutral,
            )
        }
        TimelineChannelId::MeshAppearance { mesh_id, channel } => {
            let mesh = model.mesh(mesh_id)?;
            (
                format!("{} · Δ {}", mesh.name, channel.label()),
                mesh.runtime_id.clone(),
                (-f32::MAX, f32::MAX),
                PropertyAddress::MeshAppearance {
                    mesh: mesh_id.clone(),
                    channel: *channel,
                    application,
                },
                Unit::Ratio,
                0.,
            )
        }
        TimelineChannelId::Bone { bone_id, channel } => {
            let bone = model.bone(bone_id)?;
            (
                format!(
                    "{} · {}",
                    bone.name,
                    skeletal_channel_label(Channel::Bone(*channel))
                ),
                bone_id.clone(),
                (-f32::MAX, f32::MAX),
                PropertyAddress::Bone {
                    bone: bone_id.clone(),
                    channel: *channel,
                    application,
                },
                channel.unit(),
                channel.neutral(),
            )
        }
        TimelineChannelId::SlotColor { slot, channel } => {
            let target = model.slot(slot)?;
            if !channel.available(target) {
                return None;
            }
            (
                format!(
                    "{} · {}",
                    target.name,
                    skeletal_channel_label(channel.into_channel())
                ),
                slot.clone(),
                (0., 1.),
                PropertyAddress::SlotColor {
                    slot: slot.clone(),
                    channel: *channel,
                },
                Unit::Weight,
                channel.setup_value(target),
            )
        }
        TimelineChannelId::Constraint { id, channel } => {
            let c = model.skeletal_constraint(id)?;
            let unit = constraint_input_unit(c, *channel)?;
            let range = match unit {
                Unit::Seconds => (0., model.motion(&c.target)?.duration),
                _ if *channel == C::Softness => (0., f32::MAX),
                _ if channel.minimum_key_value().is_some() => {
                    (channel.minimum_key_value().unwrap(), f32::MAX)
                }
                Unit::Weight => (0., 1.),
                _ => (-f32::MAX, f32::MAX),
            };
            let setup = c
                .setup_channels()
                .into_iter()
                .find(|(ch, _)| ch == channel)?
                .1;
            (
                format!(
                    "{} · {}",
                    c.name,
                    skeletal_channel_label(Channel::Constraint(*channel))
                ),
                id.clone(),
                range,
                PropertyAddress::Constraint {
                    constraint: id.clone(),
                    channel: *channel,
                },
                unit,
                setup,
            )
        }
        _ => return None,
    };
    Some(ParameterProperty {
        overrides_rotation: false,
        channel,
        name,
        runtime_id,
        range,
        address,
        unit,
        neutral,
    })
}

#[derive(Default)]
pub(crate) struct ParameterSources<'a> {
    pub properties: Vec<ParameterPropertyRow>,
    pub local_calls: std::collections::HashSet<&'a str>,
}

pub(crate) fn parameter_sources<'a>(
    model: &'a DocumentState,
    axis: Option<&str>,
) -> ParameterSources<'a> {
    let Some(program) = model.function_program() else {
        return ParameterSources::default();
    };
    let Some(FunctionDef::Composite(root)) = program.definition(ROOT) else {
        return ParameterSources::default();
    };
    // Index consumers once. Sharing one call among multiple application
    // outputs or other arguments is as significant as sharing a definition.
    use std::collections::HashMap;
    use zipzi_core::function::Argument;
    let exports = root
        .outputs
        .iter()
        .map(|e| (&e.id, e))
        .collect::<HashMap<_, _>>();
    let calls = root
        .calls
        .iter()
        .map(|c| (&c.id, c))
        .collect::<HashMap<_, _>>();
    let mut uses = HashMap::<&str, usize>::new();
    for app in model.function_applications(ROOT) {
        if let Some(export) = exports.get(&app.output_id) {
            *uses.entry(&export.call_id).or_default() += 1;
        }
        if let Some(Argument::Output { call_id, .. }) = app.weight() {
            *uses.entry(call_id).or_default() += 1;
        }
    }
    for arg in root.calls.iter().flat_map(|c| c.arguments.values()) {
        if let Argument::Output { call_id, .. } = arg {
            *uses.entry(call_id).or_default() += 1;
        }
    }
    let mut sources = ParameterSources::default();
    for call in &root.calls {
        if program.caller_count(&call.function_id) == 1 && uses.get(call.id.as_str()) == Some(&1) {
            sources.local_calls.insert(&call.id);
        }
    }
    for app in model.function_applications(ROOT) {
        let channel = if let Target::Control { input_id, .. } = &app.target {
            TimelineChannelId::Parameter(input_id.clone())
        } else if let Some((mesh, channel)) = app.mesh_appearance() {
            TimelineChannelId::MeshAppearance {
                mesh_id: mesh.into(),
                channel,
            }
        } else if let Some((bone, channel)) = app.bone_channel() {
            TimelineChannelId::Bone {
                bone_id: bone.into(),
                channel,
            }
        } else if let Some((slot, channel)) = app.slot_color() {
            TimelineChannelId::SlotColor {
                slot: slot.into(),
                channel,
            }
        } else if let Some((id, channel)) = constraint_input(app) {
            TimelineChannelId::Constraint {
                id: id.into(),
                channel,
            }
        } else {
            continue;
        };
        let Some(output) = exports.get(&app.output_id) else {
            continue;
        };
        let Some(call) = calls.get(&output.call_id) else {
            continue;
        };
        let Some(FunctionDef::Curve(curve)) = program.definition(&call.function_id) else {
            continue;
        };
        let Some(input) = call
            .arguments
            .get(&curve.input_id)
            .and_then(|arg| arg.input())
        else {
            continue;
        };
        if curve.signature.is_none() || axis.is_some_and(|axis| axis != input) {
            continue;
        }
        let Some(property) = property(
            model,
            channel,
            Some(app.id.clone()),
            app.control.as_ref().map_or(Blend::Overwrite, |m| m.blend),
        ) else {
            continue;
        };
        sources.properties.push(ParameterPropertyRow {
            axis: input.into(),
            property,
            application: app.id.clone(),
            call: call.id.clone(),
            source: call.function_id.clone(),
            local: sources.local_calls.contains(call.id.as_str()),
        });
    }
    sources
}

impl Document {
    /// Build only when the picker opens. A pre-existing constraint input
    /// belongs to its current source and cannot be implicitly replaced.
    pub fn parameter_property_candidates(
        &self,
        view: &ParameterTimeline,
    ) -> Vec<ParameterProperty> {
        if view.linked_preview || self.parameter_timeline_source() != Some(view.source()) {
            return vec![];
        }
        let model = self.model();
        let parameters = model
            .parameter_order()
            .iter()
            .filter(|id| **id != view.context.axis.id)
            .map(|id| TimelineChannelId::Parameter(id.clone()));
        let driven = model
            .function_applications(ROOT)
            .filter_map(|a| a.bone_channel())
            .collect::<std::collections::HashSet<_>>();
        let bones = model.bone_order().iter().flat_map(|id| {
            let driven = &driven;
            BoneChannel::ALL.into_iter().filter_map(move |channel| {
                if channel != BoneChannel::Rotation && driven.contains(&(id.as_str(), channel)) {
                    return None;
                }
                Some(TimelineChannelId::Bone {
                    bone_id: id.clone(),
                    channel,
                })
            })
        });
        let colors = model
            .function_applications(ROOT)
            .filter_map(|a| a.slot_color())
            .collect::<std::collections::HashSet<_>>();
        let slots = model.slot_order().iter().flat_map(|id| {
            let colors = &colors;
            zipzi_core::skeleton::SlotColorChannel::ALL
                .into_iter()
                .filter_map(move |channel| {
                    if colors.contains(&(id.as_str(), channel)) {
                        return None;
                    }
                    Some(TimelineChannelId::SlotColor {
                        slot: id.clone(),
                        channel,
                    })
                })
        });
        let constraints = model.skeletal_constraint_order().iter().flat_map(|id| {
            model
                .skeletal_constraint(id)
                .into_iter()
                .flat_map(|c| c.setup_channels())
                .filter_map(|(channel, _)| {
                    if model
                        .function_applications(ROOT)
                        .any(|a| constraint_input(a) == Some((id.as_str(), channel)))
                    {
                        return None;
                    }
                    Some(TimelineChannelId::Constraint {
                        id: id.clone(),
                        channel,
                    })
                })
        });
        let occupied = model
            .function_applications(ROOT)
            .filter_map(|app| app.mesh_appearance())
            .collect::<std::collections::HashSet<_>>();
        let appearance = model.mesh_order().iter().flat_map(|id| {
            let occupied = &occupied;
            zipzi_core::document::MeshAppearanceChannel::ALL
                .into_iter()
                .filter_map(move |channel| {
                    (!occupied.contains(&(id.as_str(), channel))).then(|| {
                        TimelineChannelId::MeshAppearance {
                            mesh_id: id.clone(),
                            channel,
                        }
                    })
                })
        });
        let mut candidates = parameters
            .chain(appearance)
            .chain(bones)
            .chain(constraints)
            .chain(slots)
            .filter(|channel| {
                !view
                    .properties
                    .iter()
                    .any(|r| &r.property.channel == channel)
            })
            .filter(|channel| {
                channel
                    .object()
                    .is_some_and(|o| self.ensure_editable(&[o]).is_ok())
            })
            .filter_map(|channel| {
                let mut p = property(&model, channel, None, Blend::Add)?;
                if let TimelineChannelId::Bone {
                    bone_id,
                    channel: BoneChannel::Rotation,
                } = &p.channel
                {
                    p.overrides_rotation =
                        driven.contains(&(bone_id.as_str(), BoneChannel::Rotation));
                }
                Some(p)
            })
            .collect::<Vec<_>>();
        candidates.sort_by_key(|p| {
            !p.channel
                .object()
                .is_some_and(|o| self.context().selections.contains(&o))
        });
        candidates
    }
}

fn joint_samples(model: &DocumentState, axis: &str, cursor: f32) -> Result<Vec<f32>> {
    let p = model
        .parameter(axis)
        .ok_or_else(|| anyhow!("Missing axis"))?;
    let mut keys = vec![p.minimum, cursor, p.maximum];
    keys.dedup();
    Ok(keys)
}

impl Editor {
    /// Create a separate two-axis table at the domain bounds and cursor. This
    /// does not convert the ordinary table or discard an existing curve.
    pub fn add_joint_appearance(
        &mut self,
        document: DocumentId,
        source: ParameterTimelineSource,
        channel: &TimelineChannelId,
        second: &str,
    ) -> Result<()> {
        use zipzi_core::function::{
            FunctionArgument, GridAxis, GridLayout, ScalarCell, ScalarGrid,
        };
        self.ensure_authoring_session(document, "Function")?;
        ensure!(
            self.edit_target() == EditTarget::Character,
            "Choose a character axis"
        );
        let doc = self.document().unwrap();
        let view = doc
            .parameter_timeline()
            .ok_or_else(|| anyhow!("Missing axis"))?;
        let TimelineChannelId::MeshAppearance { mesh_id, .. } = channel else {
            anyhow::bail!("Choose a mesh channel")
        };
        ensure!(
            source == view.source() && !view.linked_preview && second != view.context.axis.id,
            "The parameter selection changed"
        );
        doc.ensure_editable(&[ObjectRef::new(crate::ObjectKind::Mesh, mesh_id)])?;
        let model = doc.skeletal_document();
        let property = property(&model, channel.clone(), None, Blend::Overwrite)
            .ok_or_else(|| anyhow!("Missing mesh"))?;
        let slot = model.property_slot(&property.address)?;
        let uuid = || uuid::Uuid::new_v4().to_string();
        let mut axes = vec![];
        let mut arguments = vec![];
        for (input, value) in [
            (view.context.axis.id.as_str(), view.cursor),
            (
                second,
                *view
                    .context
                    .fixed
                    .get(second)
                    .ok_or_else(|| anyhow!("Missing axis"))?,
            ),
        ] {
            let port = uuid();
            let keys = joint_samples(&model, input, value)?;
            axes.push(GridAxis {
                id: port.clone(),
                unassigned: false,
                samples: keys
                    .into_iter()
                    .map(|value| zipzi_core::BindingSample { id: uuid(), value })
                    .collect(),
            });
            arguments.push(FunctionArgument {
                port,
                value: FunctionValue::Input {
                    input: input.into(),
                },
            });
        }
        let layout = GridLayout::new(&axes);
        let cells = (0..layout.row_count()?)
            .map(|i| ScalarCell {
                samples: layout
                    .coordinates(i)
                    .unwrap()
                    .map(|(_, s)| s.id.clone())
                    .collect(),
                value: 0.,
            })
            .collect();
        let call = uuid();
        let mut edits = vec![FunctionEdit::AddScalarGrid {
            owner: ROOT.into(),
            id: call.clone(),
            function: uuid(),
            arguments,
            grid: zipzi_core::function::input::ScalarGrid {
                unit: Unit::Ratio,
                axes,
                cells,
            },
        }];
        edits.extend(slot.edits(Some(FunctionValue::Output {
            call: call.clone(),
            output: ScalarGrid::OUTPUT.into(),
        }))?);
        let plan = doc.plan_functions(edits)?;
        self.execute_function(document, &plan)?;
        let v = self
            .document()
            .unwrap()
            .parameter_timeline()
            .ok_or_else(|| anyhow!("Missing axis"))?;
        let row = v
            .rows
            .iter()
            .find(|r| r.call == call)
            .ok_or_else(|| anyhow!("Missing joint table"))?;
        self.select_parameter_row(
            document,
            v.source(),
            ParameterRowId::Grid(row.binding.clone()),
            false,
        )
    }

    pub fn add_parameter_property(
        &mut self,
        document: DocumentId,
        source: ParameterTimelineSource,
        channel: &TimelineChannelId,
    ) -> Result<()> {
        self.create_parameter_property(document, source, channel, None)
    }

    /// Only the explicit override form may start a second rotation writer.
    pub fn add_rotation_override(
        &mut self,
        document: DocumentId,
        source: ParameterTimelineSource,
        bone_id: &str,
        offset: f32,
    ) -> Result<()> {
        let channel = TimelineChannelId::Bone {
            bone_id: bone_id.into(),
            channel: BoneChannel::Rotation,
        };
        self.create_parameter_property(document, source, &channel, Some(offset))
    }

    fn create_parameter_property(
        &mut self,
        document: DocumentId,
        source: ParameterTimelineSource,
        channel: &TimelineChannelId,
        rotation_override: Option<f32>,
    ) -> Result<()> {
        self.ensure_authoring_session(document, "Function")?;
        ensure!(
            self.edit_target() == EditTarget::Character,
            "Choose an editable parameter"
        );
        let doc = self.document().unwrap();
        let view = doc
            .parameter_timeline()
            .ok_or_else(|| anyhow!("Missing parameter axis"))?;
        ensure!(source == view.source(), "The parameter selection changed");
        if let TimelineChannelId::Steps(property) = channel {
            ensure!(
                doc.parameter_step_candidates()
                    .iter()
                    .any(|(_, c)| c == channel),
                "Property already driven or unavailable"
            );
            let id = uuid::Uuid::new_v4().to_string();
            let plan = doc.plan_function(FunctionEdit::SetStep {
                id: id.clone(),
                property: property.clone(),
                axis: view.context.axis.id,
                coordinate: view.cursor,
                value: super::steps::setup(&doc.model(), property)
                    .ok_or_else(|| anyhow!("Missing setup value"))?,
            })?;
            self.execute_function(document, &plan)?;
            let view = self
                .document()
                .unwrap()
                .parameter_timeline()
                .ok_or_else(|| anyhow!("Missing parameter axis"))?;
            return self.select_parameter_row(
                document,
                view.source(),
                ParameterRowId::Grid(id),
                false,
            );
        }
        if let TimelineChannelId::MeshDeform(mesh) = channel {
            use zipzi_core::{BindingAxis, BindingAxisEditing, document::GridOperation};
            ensure!(!view.linked_preview, "Choose the source axis");
            doc.ensure_editable(&[ObjectRef::new(crate::ObjectKind::Mesh, mesh)])?;
            let model = doc.skeletal_document();
            let existing = model
                .function_applications(ROOT)
                .find(|a| a.mesh_deform() == Some(mesh))
                .map(|a| a.id.clone());
            let id = existing
                .clone()
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            if view
                .rows
                .iter()
                .any(|r| r.kind == crate::ParameterGridKind::Deform && r.binding == id)
            {
                return self.select_parameter_row(
                    document,
                    source,
                    ParameterRowId::Grid(id),
                    false,
                );
            }
            // Preserve the old slices throughout a newly added dimension.
            // A single sample would turn Deform off everywhere else.
            let edit = if existing.is_some() {
                let input = &view.context.axis.id;
                let axis = BindingAxis::new(input, joint_samples(&model, input, view.cursor)?);
                FunctionEdit::EditDeformGrid {
                    id: id.clone(),
                    operation: GridOperation::AddAxis { axis },
                }
            } else {
                FunctionEdit::AddDeformGrid {
                    id: id.clone(),
                    mesh: mesh.clone(),
                    axes: vec![BindingAxis::new(&view.context.axis.id, vec![view.cursor])],
                }
            };
            let plan = doc.plan_function(edit)?;
            self.execute_function(document, &plan)?;
            let view = self
                .document()
                .unwrap()
                .parameter_timeline()
                .ok_or_else(|| anyhow!("Missing parameter axis"))?;
            return self.select_parameter_row(
                document,
                view.source(),
                ParameterRowId::Grid(id),
                false,
            );
        }
        let p = doc
            .parameter_property_candidates(&view)
            .into_iter()
            .find(|p| &p.channel == channel)
            .ok_or_else(|| anyhow!("Property already driven or unavailable"))?;
        ensure!(
            p.overrides_rotation == rotation_override.is_some(),
            "Review the existing rotation sources before overriding them"
        );
        let model = doc.skeletal_document();
        let slot = model.property_slot(&p.address)?;
        ensure!(
            slot.unit == p.unit && slot.current.is_none(),
            "The property source changed"
        );
        let call = uuid::Uuid::new_v4().to_string();
        let mut edits = vec![FunctionEdit::ScalarKey {
            owner: ROOT.into(),
            call: call.clone(),
            axis: view.context.axis.id,
            unit: p.unit,
            coordinate: view.cursor,
            value: rotation_override.unwrap_or(p.neutral),
        }];
        edits.extend(slot.edits(Some(FunctionValue::Output {
            call: call.clone(),
            output: "value".into(),
        }))?);
        let plan = doc.plan_functions(edits)?;
        self.execute_function(document, &plan)?;
        let view = self
            .document()
            .unwrap()
            .parameter_timeline()
            .ok_or_else(|| anyhow!("Missing parameter axis"))?;
        let row = view
            .properties
            .iter()
            .find(|row| row.call == call)
            .ok_or_else(|| anyhow!("Missing property row"))?;
        self.select_parameter_row(document, view.source(), row.id(), false)
    }
}

#[derive(Default)]
pub(super) struct ParameterRowSelection {
    pub revision: u64,
    pub selection_revision: u64,
    pub ids: Vec<ParameterRowId>,
}

impl ParameterTimeline {
    pub fn property_selected(&self, row: &ParameterPropertyRow) -> bool {
        self.selected_properties.contains(&row.id())
    }

    pub fn selected_ids(&self) -> Vec<ParameterRowId> {
        self.selected_rows
            .iter()
            .map(|&i| ParameterRowId::Grid(self.rows[i].binding.clone()))
            .chain(self.selected_properties.iter().cloned())
            .collect()
    }

    pub fn row_target(&self, id: &ParameterRowId) -> Option<ObjectRef> {
        match id {
            ParameterRowId::Grid(binding) => Some(
                self.rows
                    .iter()
                    .find(|r| &r.binding == binding)?
                    .target
                    .clone(),
            ),
            ParameterRowId::Property { .. } => self
                .properties
                .iter()
                .find(|r| r.id() == *id)?
                .property
                .channel
                .object(),
        }
    }
}

impl Document {
    pub(super) fn restore_parameter_rows(&mut self, axis: &str) -> Result<()> {
        let Some(saved) = self.tabs.parameter_rows.get(axis) else {
            return Ok(());
        };
        let Some(view) = self.parameter_timeline() else {
            return Ok(());
        };
        let targets = saved
            .ids
            .iter()
            .filter_map(|id| view.row_target(id))
            .collect::<Vec<_>>();
        if targets.len() != saved.ids.len() {
            self.tabs.parameter_rows.remove(axis);
            return Ok(());
        }
        self.select_objects(targets)?;
        let revision = self.context().selection_revision;
        let saved = self.tabs.parameter_rows.get_mut(axis).unwrap();
        saved.selection_revision = revision;
        saved.revision += 1;
        Ok(())
    }
}

impl Editor {
    pub fn select_parameter_row(
        &mut self,
        document: DocumentId,
        source: ParameterTimelineSource,
        row: ParameterRowId,
        extend: bool,
    ) -> Result<()> {
        ensure!(
            self.active_id() == Some(document) && self.edit_target() == EditTarget::Character,
            "Choose a parameter tab"
        );
        let view = self
            .document()
            .and_then(Document::parameter_timeline)
            .ok_or_else(|| anyhow!("Missing axis"))?;
        ensure!(
            view.source() == source && view.row_target(&row).is_some(),
            "The parameter row changed"
        );
        let mut ids = if extend { view.selected_ids() } else { vec![] };
        if let Some(i) = ids.iter().position(|r| r == &row) {
            ids.remove(i);
        } else {
            ids.push(row);
        }
        let targets = ids.iter().filter_map(|id| view.row_target(id)).collect();
        self.select_workspace_objects(document, targets)?;
        if let Some(view) = self.function_view_mut() {
            view.function_keys = None;
            view.focused_call = None;
        }
        let doc = &mut self.active_session_mut().unwrap().document;
        let selection_revision = doc.context().selection_revision;
        let selection = doc
            .tabs
            .parameter_rows
            .entry(view.context.axis.id)
            .or_default();
        selection.revision += 1;
        selection.selection_revision = selection_revision;
        selection.ids = ids;
        Ok(())
    }
}

impl Editor {
    pub fn toggle_parameter_property_key(
        &mut self,
        document: DocumentId,
        source: ParameterTimelineSource,
        id: ParameterRowId,
    ) -> Result<()> {
        self.ensure_authoring_session(document, "Function")?;
        let doc = self.document().unwrap();
        let view = doc
            .parameter_timeline()
            .ok_or_else(|| anyhow!("Missing parameter axis"))?;
        ensure!(
            self.edit_target() == EditTarget::Character
                && view.source() == source
                && !view.linked_preview,
            "The parameter axis changed"
        );
        let row = view
            .properties
            .iter()
            .find(|r| r.id() == id)
            .ok_or_else(|| anyhow!("Property disappeared"))?;
        ensure!(row.local, "Select the shared source");
        doc.ensure_editable(&[view.row_target(&id).unwrap()])?;
        let model = doc.skeletal_document();
        let Some(FunctionDef::Curve(curve)) = model
            .function_program()
            .and_then(|p| p.definition(&row.source))
        else {
            anyhow::bail!("Missing curve");
        };
        let key = std::iter::once(&curve.initial)
            .chain(curve.segments.iter().map(|s| &s.end))
            .find(|k| k.time == view.cursor);
        if let Some(key) = key {
            ensure!(
                !curve.segments.is_empty(),
                "Disconnect the application to remove its last key"
            );
            self.edit_function_curve(
                document,
                &row.source,
                &key.id,
                crate::FunctionCurveEdit::Delete,
            )?;
        } else if let Some(edit) = self.sample_local_key(&view.context, &row.source, view.cursor)? {
            let plan = doc.plan_function(edit)?;
            self.execute_function(document, &plan)?;
        }
        Ok(())
    }
}
