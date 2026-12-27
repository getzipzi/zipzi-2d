//! Resolve scalar applications on a character axis. Each contribution keeps
//! its own identity even when two applications share a property or a producer.
use super::{ParameterTimeline, ParameterTimelineSource, TimelineChannelId};
use crate::{Document, DocumentId, EditTarget, Editor, ObjectRef};
use anyhow::{Result, anyhow, ensure};
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_core::{
    document::ExpressionBlend as Blend,
    function::{
        CHARACTER_INSTANCE as ROOT, FunctionDef, FunctionEdit, FunctionValue, PropertyAddress,
        Unit, constraint_input_unit,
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
    pub target: ObjectRef,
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

pub(super) fn scene_property(
    model: &DocumentState,
    key: &StateProperty,
) -> Option<(String, String, Option<(f32, f32)>)> {
    let field = key.scene_scalar()?;
    let (name, runtime) = match key {
        StateProperty::PartOrder { part } => {
            let p = model.part(part)?;
            (&p.name, &p.runtime_id)
        }
        StateProperty::GlueIntensity { glue } => {
            let g = model.glue(glue)?;
            (&g.name, &g.runtime_id)
        }
        StateProperty::WarpAppearance { deformer, .. } => {
            let t = model.transform(deformer)?;
            (&t.name, &t.runtime_id)
        }
        _ => return None,
    };
    use zipzi_core::function::Contribution::*;
    let (prefix, range) = match field.contribution {
        Factor => ("× ", Some((0., f32::MAX))),
        Selection => ("", Some((0., 1.))),
        _ => ("Δ ", None),
    };
    Some((
        format!("{name} · {prefix}{}", field.label),
        runtime.clone(),
        range,
    ))
}

pub(crate) fn shape_member_label(key: &StateProperty) -> Option<String> {
    Some(match key {
        StateProperty::Bone { channel, .. } => {
            super::projection::skeletal_channel_label(Channel::Bone(*channel))
        }
        StateProperty::WarpAppearance { channel, .. }
        | StateProperty::MeshAppearance { channel, .. } => channel.label().into(),
        StateProperty::WarpPoints { .. } => "Control points".into(),
        StateProperty::MeshGeometry { .. } => "Positions".into(),
        StateProperty::MeshOrder { .. } => "Draw order".into(),
        _ => return None,
    })
}

fn property(
    model: &DocumentState,
    channel: TimelineChannelId,
    application: Option<String>,
    blend: Blend,
) -> Option<ParameterProperty> {
    use super::projection::skeletal_channel_label;
    let TimelineChannelId::Property(key) = &channel else {
        return None;
    };
    let address = PropertyAddress::State {
        key: key.clone(),
        application,
        blend: matches!(key, StateProperty::Parameter { .. }).then_some(blend),
    };
    let (name, runtime_id, range, unit, neutral) = match key {
        StateProperty::ModelOpacity => (
            "Model · Opacity".into(),
            "Opacity".into(),
            (0., 1.),
            Unit::Control,
            1.,
        ),
        k if k.scene_scalar().is_some() => {
            let field = k.scene_scalar()?;
            let (name, runtime, range) = scene_property(model, k)?;
            (
                name,
                runtime,
                range.unwrap_or((-f32::MAX, f32::MAX)),
                field.unit,
                field.neutral,
            )
        }
        StateProperty::PartOpacity { part } => {
            let p = model.real_parameter_for_part(part)?;
            (
                format!("{} · Opacity", model.part(part)?.name),
                p.runtime_id.clone(),
                (p.minimum, p.maximum),
                Unit::Control,
                p.default_value,
            )
        }
        StateProperty::Parameter { parameter: id } => {
            let p = model.parameter(id)?;
            let (range, unit, neutral) = zipzi_core::function::MixMode::from(blend)
                .parameter_domain(p.minimum, p.maximum, p.default_value);
            (
                if p.name.is_empty() {
                    p.runtime_id.clone()
                } else {
                    p.name.clone()
                },
                p.runtime_id.clone(),
                range,
                unit,
                neutral,
            )
        }
        StateProperty::MeshAppearance {
            mesh: mesh_id,
            channel,
        } => {
            let mesh = model.mesh(mesh_id)?;
            (
                format!("{} · Δ {}", mesh.name, channel.label()),
                mesh.runtime_id.clone(),
                (-f32::MAX, f32::MAX),
                Unit::Ratio,
                0.,
            )
        }
        StateProperty::Bone {
            bone: bone_id,
            channel,
        } => {
            let bone = model.bone(bone_id)?;
            (
                format!(
                    "{} · {}",
                    bone.name,
                    skeletal_channel_label(Channel::Bone(*channel))
                ),
                bone_id.clone(),
                (-f32::MAX, f32::MAX),
                channel.unit(),
                channel.neutral(),
            )
        }
        StateProperty::SlotColor { slot, channel } => {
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
                Unit::Weight,
                channel.setup_value(target),
            )
        }
        StateProperty::Constraint {
            constraint: id,
            channel,
        } => {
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
                unit,
                setup,
            )
        }
        _ => return None,
    };
    Some(ParameterProperty {
        target: channel
            .object()
            .unwrap_or_else(|| ObjectRef::new(crate::ObjectKind::Document, model.id())),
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
    pub local_applications: std::collections::HashSet<&'a str>,
    pub other_bone_curves: std::collections::HashSet<String>,
}

pub(crate) fn parameter_sources<'a>(
    model: &'a DocumentState,
    axis: Option<&str>,
    readers: &zipzi_core::function::OutputReaders<'_>,
) -> ParameterSources<'a> {
    let Some(program) = model.function_program() else {
        return ParameterSources::default();
    };
    let mut sources = ParameterSources::default();
    for app in model.function_applications(ROOT) {
        let Ok((call, port)) = program.output_call(ROOT, &app.output_id) else {
            continue;
        };
        if readers.private_to(&call.function_id, port, ROOT, &app.id) {
            sources.local_applications.insert(&app.id);
        }
        let Some(channel) = app.target.property_key().map(TimelineChannelId::from) else {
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
        if curve.signature.is_none() {
            continue;
        }
        if axis.is_some_and(|axis| axis != input) {
            // Keep off-axis offsets distinct from opaque or shared sources on this axis.
            if app.bone_channel().is_some() {
                sources.other_bone_curves.insert(app.id.clone());
            }
            continue;
        }
        let Some(property) = property(
            model,
            channel,
            Some(app.id.clone()),
            model
                .function_mix(zipzi_core::state::PropertyHost::Parameter(input))
                .map(Into::into)
                .unwrap_or_else(|| app.control_blend()),
        ) else {
            continue;
        };
        sources.properties.push(ParameterPropertyRow {
            axis: input.into(),
            property,
            application: app.id.clone(),
            call: call.id.clone(),
            source: call.function_id.clone(),
            local: sources.local_applications.contains(app.id.as_str()),
        });
    }
    sources
}

#[derive(Default)]
pub struct ParameterCandidates {
    pub scalars: Vec<ParameterProperty>,
    pub steps: Vec<(String, TimelineChannelId)>,
    pub geometry: Vec<(String, bool)>,
    pub joint_shapes: Vec<(String, String, TimelineChannelId)>,
    /// Navigation only. Never mix these with writable choices or joint axes.
    pub locked: Vec<(String, ObjectRef)>,
}

impl Document {
    /// Build only when the picker opens. A pre-existing constraint input
    /// belongs to its current source and cannot be implicitly replaced.
    pub fn parameter_property_candidates(&self, view: &ParameterTimeline) -> ParameterCandidates {
        let mut candidates = ParameterCandidates::default();
        if view.linked_preview || self.parameter_timeline_source() != Some(view.source()) {
            return candidates;
        }
        let model = self.model();
        let Ok(catalog) = model.properties(zipzi_core::state::PropertyHost::Parameter(
            &view.context.axis.id,
        )) else {
            return candidates;
        };
        let blend = model
            .function_mix_or_default(zipzi_core::state::PropertyHost::Parameter(
                &view.context.axis.id,
            ))
            .into();
        for d in catalog {
            let channel = TimelineChannelId::from(d.key);
            if d.unavailable == Some("OBJECT_LOCKED") {
                if let Some(target) = channel.object() {
                    let label = match &channel {
                        TimelineChannelId::Property(StateProperty::MeshGeometry { mesh }) => {
                            model.mesh(mesh).map(|m| format!("{} · Deform", m.name))
                        }
                        TimelineChannelId::Property(StateProperty::Selection { member }) => {
                            super::steps::step_label(&model, member)
                        }
                        _ => property(&model, channel, None, blend).map(|p| p.name),
                    };
                    if let Some(name) = label {
                        candidates.locked.push((name, target));
                    }
                }
                continue;
            }
            if channel
                .object()
                .is_some_and(|object| self.ensure_editable(&[object]).is_err())
            {
                continue;
            }
            if let TimelineChannelId::Property(key) = &channel
                && key.shape_field().is_some()
                && d.absolute_application.is_none()
                && let Some(field) = shape_member_label(key)
                && let Some(target) = channel.object()
            {
                let (name, runtime) = if let Some(b) = model.bone(&target.id) {
                    (&b.name, &b.runtime_id)
                } else if let Some(w) = model.transform(&target.id) {
                    (&w.name, &w.runtime_id)
                } else {
                    continue;
                };
                let name = if name.is_empty() { runtime } else { name };
                candidates.joint_shapes.push((
                    format!("{name} · {field}"),
                    runtime.clone(),
                    channel.clone(),
                ));
            }
            if let TimelineChannelId::Property(StateProperty::MeshGeometry { mesh }) = &channel {
                if matches!(d.unavailable, None | Some("BINDING_CONFLICT")) {
                    candidates
                        .geometry
                        .push((mesh.clone(), !d.applications.is_empty()));
                }
                continue;
            }
            if d.unavailable.is_some() {
                continue;
            }
            if let TimelineChannelId::Property(StateProperty::Selection { member }) = &channel {
                if let Some(name) = super::steps::step_label(&model, member) {
                    candidates.steps.push((name, channel));
                }
                continue;
            }
            if !view
                .properties
                .iter()
                .any(|r| r.property.channel == channel)
            {
                if let Some(mut p) = property(&model, channel, None, blend) {
                    p.overrides_rotation = d.requires_confirmation;
                    candidates.scalars.push(p);
                }
            }
        }
        candidates.joint_shapes.sort_by_key(|(_, _, channel)| {
            !channel
                .object()
                .is_some_and(|o| self.context().selections.contains(&o))
        });
        candidates.scalars.sort_by_key(|p| {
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

impl ParameterTimeline {
    /// All configured axes are eligible, including inputs which have no
    /// ordinary binding on this mesh. Reuse the evaluated snapshot so repeat
    /// endpoints and linked controls match the coordinates used for writing.
    pub fn joint_axes(&self, model: &DocumentState) -> Vec<(String, usize)> {
        if self.linked_preview {
            return vec![];
        }
        let Some(x) = model.parameter(&self.context.axis.id) else {
            return vec![];
        };
        let count =
            |p: &zipzi_core::Parameter, v: f32| 2 + usize::from(v != p.minimum && v != p.maximum);
        let n = count(x, self.cursor);
        model
            .ordered_parameter_ids()
            .into_iter()
            .filter_map(|id| {
                let p = model.parameter(&id)?;
                if id == x.id || p.kind != zipzi_core::ParameterKind::Normal {
                    return None;
                }
                let cells = n * count(p, *self.inputs.get(&id)?);
                Some((id, cells))
            })
            .collect()
    }
}

impl Editor {
    /// Create a separate two-axis table at the domain bounds and cursor. This
    /// does not convert the ordinary table or discard an existing curve.
    pub fn add_joint_property(
        &mut self,
        document: DocumentId,
        source: ParameterTimelineSource,
        channel: &TimelineChannelId,
        second: &str,
    ) -> Result<()> {
        use zipzi_core::function::{
            FunctionArgument, GridAxis, GridLayout, SampleTable, ScalarCell,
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
        ensure!(source == view.source(), "The parameter selection changed");
        let target = channel
            .object()
            .ok_or_else(|| anyhow!("Select an object property"))?;
        doc.ensure_editable(std::slice::from_ref(&target))?;
        let model = doc.skeletal_document();
        ensure!(
            view.joint_axes(&model).iter().any(|(id, _)| id == second),
            "Missing second axis"
        );
        let inputs = [
            (view.context.axis.id.as_str(), view.cursor),
            (second, view.inputs[second]),
        ];
        let TimelineChannelId::Property(key) = channel else {
            anyhow::bail!("Choose a property")
        };
        let mesh_id = &target.id;
        if matches!(key, StateProperty::MeshGeometry { .. }) || key.shape_field().is_some() {
            use zipzi_core::BindingAxisEditing;
            let id = uuid::Uuid::new_v4().to_string();
            let axes = inputs
                .into_iter()
                .map(|(input, value)| {
                    Ok(zipzi_core::BindingAxis::new(
                        input,
                        joint_samples(&model, input, value)?,
                    ))
                })
                .collect::<Result<Vec<_>>>()?;
            let plan = if key.shape_field().is_some() {
                doc.plan_property_group(&id, vec![key.clone()], axes)?
            } else {
                doc.plan_function(FunctionEdit::AddDeformGrid {
                    id: id.clone(),
                    mesh: mesh_id.clone(),
                    axes,
                })?
            };
            self.execute_function(document, &plan)?;
            let next = self
                .document()
                .unwrap()
                .parameter_timeline_source()
                .ok_or_else(|| anyhow!("Missing axis"))?;
            return self.select_parameter_row(document, next, ParameterRowId::Grid(id), false);
        }
        ensure!(
            matches!(key, StateProperty::MeshAppearance { .. }),
            "Choose a property supporting joint sampling"
        );
        let property = property(&model, channel.clone(), None, Blend::Overwrite)
            .ok_or_else(|| anyhow!("Missing mesh"))?;
        let slot = model.property_slot(&property.address)?;
        let uuid = || uuid::Uuid::new_v4().to_string();
        let mut axes = vec![];
        let mut arguments = vec![];
        for (input, value) in inputs {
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
            output: SampleTable::VALUE.into(),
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
        let channel = TimelineChannelId::Property(StateProperty::Bone {
            bone: bone_id.into(),
            channel: BoneChannel::Rotation,
        });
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
        if let TimelineChannelId::Property(StateProperty::Selection { member: property }) = channel
        {
            ensure!(
                doc.parameter_property_candidates(&view)
                    .steps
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
        if let TimelineChannelId::Property(StateProperty::MeshGeometry { mesh }) = channel {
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
            .scalars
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

    pub(crate) fn has_row_selection(&self) -> bool {
        !self.selected_rows.is_empty() || !self.selected_properties.is_empty()
    }

    pub fn selected_ids(&self) -> Vec<ParameterRowId> {
        self.selected_rows
            .iter()
            .map(|&i| ParameterRowId::Grid(self.rows[i].binding.clone()))
            .chain(self.selected_properties.iter().cloned())
            .collect()
    }

    pub(crate) fn visible_selected_ids(
        &self,
        filter: &super::ParameterRowFilter,
    ) -> Vec<ParameterRowId> {
        self.selected_rows
            .iter()
            .map(|&n| &self.rows[n])
            .filter(|r| filter.visible(&r.target, &r.label))
            .map(|r| ParameterRowId::Grid(r.binding.clone()))
            .chain(
                self.properties
                    .iter()
                    .filter(|r| {
                        self.property_selected(r)
                            && filter.visible(&r.property.target, &r.property.name)
                    })
                    .map(ParameterPropertyRow::id),
            )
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
            ParameterRowId::Property { .. } => Some(
                self.properties
                    .iter()
                    .find(|r| r.id() == *id)?
                    .property
                    .target
                    .clone(),
            ),
        }
    }
}

impl Document {
    /// Auto-following the sole grid on an object is a keying convenience,
    /// not an explicit request to hide its other contributions.
    pub(crate) fn explicit_parameter_rows(&self) -> &[ParameterRowId] {
        if self.character_axis_active()
            && let Some(axis) = self.parameter_timeline.as_ref()
            && let Some(rows) = self.tabs.parameter_rows.get(&axis.parameter)
            && rows.selection_revision == self.context().selection_revision
        {
            return &rows.ids;
        }
        &[]
    }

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
