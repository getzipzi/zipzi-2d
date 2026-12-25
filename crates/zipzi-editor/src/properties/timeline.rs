//! Timeline selections describe ordinary inspector fields; only the value and
//! command adapters know about curves, keys and events.
use super::*;
use crate::curve_authoring as curves;
use zipzi_contract::kernel_commands::MotionInterpolation;
use zipzi_contract::motion_curve::{MotionEasingPreset, MotionFrameStep};
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_editor_core::{
    Inspection, InspectionSource, TimelineChannelId, TimelineCommand, TimelineKeyRef,
    TimelineMixed, TimelineRowId,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TimelineTarget {
    Channel {
        row: TimelineRowId,
        time: Option<u32>,
    },
    MeshDeform {
        mesh: String,
        vertex: zipzi_core::VertexId,
        influence: Option<u32>,
        key: Option<TimelineKeyRef>,
        time: Option<u32>,
    },
    Keys(Vec<TimelineKeyRef>),
    Events(Vec<String>),
    Rows(Vec<TimelineRowId>),
    Mixed {
        keys: usize,
        events: usize,
    },
}

const fn field(name: &'static str, kind: PropertyType) -> PropertySpec {
    PropertySpec::new(ObjectKind::Motion, name, name, kind)
}
pub(crate) const TIME: PropertySpec = field("selection_time", PropertyType::Float)
    .range(0., 1e6, 0.01)
    .timeline_preview();
pub(crate) const VALUE: PropertySpec =
    field("selection_value", PropertyType::Float).timeline_preview();
pub(crate) const MESH_VERTEX: PropertySpec = field("mesh_vertex", PropertyType::Text);
pub(crate) const MESH_INFLUENCE: PropertySpec = field("mesh_influence", PropertyType::Text);
pub(crate) const MESH_X: PropertySpec =
    field("mesh_local_x", PropertyType::Float).timeline_preview();
pub(crate) const MESH_Y: PropertySpec =
    field("mesh_local_y", PropertyType::Float).timeline_preview();
pub(crate) const LOCAL_VALUE: PropertySpec =
    field("independent_value", PropertyType::Float).timeline_preview();
pub(crate) const CURVE_SOURCE: PropertySpec = field("curve_source", PropertyType::Text);
const INDEPENDENT: &str = "independent";
pub(crate) const INTERPOLATION: PropertySpec = field("interpolation", PropertyType::Text);
pub(crate) const PRESET: PropertySpec = field("easing_preset", PropertyType::Text);
pub(crate) const FRAME_STEP: PropertySpec = field("frame_step", PropertyType::Double)
    .range(1., u32::MAX as f64, 1.)
    .timeline_preview();
const C1_TIME: PropertySpec = field("control1_time", PropertyType::Double).timeline_preview();
const C1_VALUE: PropertySpec = field("control1_value", PropertyType::Float).timeline_preview();
const C2_TIME: PropertySpec = field("control2_time", PropertyType::Double).timeline_preview();
const C2_VALUE: PropertySpec = field("control2_value", PropertyType::Float).timeline_preview();
pub(crate) const EVENT: PropertySpec = field("event_value", PropertyType::Text)
    .allow_empty()
    .timeline_preview();

pub(super) fn target(editor: &Editor, inspection: &Inspection) -> Option<TimelineTarget> {
    let InspectionSource::Animation {
        object,
        channels,
        keys,
        events,
        ..
    } = &inspection.source
    else {
        return None;
    };
    let mesh_target = |mesh: &str, key: Option<TimelineKeyRef>| {
        let projection = editor.timeline_baseline_projection()?;
        projection.channel(&TimelineChannelId::Property(StateProperty::MeshGeometry {
            mesh: mesh.into(),
        }))?;
        let (vertex, influence) = editor.mesh_deform_target(mesh, key.as_ref())?;
        let animation = editor.animation()?;
        let time = (!animation.playing && key.is_none()).then_some(animation.edit_time.to_bits());
        Some(TimelineTarget::MeshDeform {
            mesh: mesh.into(),
            vertex,
            influence,
            key,
            time,
        })
    };
    if let Some(object) = object {
        let selection = editor.workspace_selection();
        return (object.kind == ObjectKind::Mesh
            && (selection.len() <= 1 || !selection.contains(object)))
        .then(|| mesh_target(&object.id, None))
        .flatten();
    }
    if !keys.is_empty() && !events.is_empty() {
        return Some(TimelineTarget::Mixed {
            keys: keys.len(),
            events: events.len(),
        });
    }
    if !keys.is_empty() {
        if let [key] = keys.as_slice()
            && let Some(projection) = editor.timeline_baseline_projection()
            && let Some(track) = projection.tracks.get(&key.track_id)
            && let TimelineChannelId::Property(StateProperty::MeshGeometry { mesh }) =
                &track.channel
        {
            return mesh_target(mesh, Some(key.clone()));
        }
        return Some(TimelineTarget::Keys(keys.clone()));
    }
    if !events.is_empty() {
        return Some(TimelineTarget::Events(events.clone()));
    }
    if channels.len() == 1 && channels[0] != TimelineRowId::Events {
        if let TimelineRowId::Channel(TimelineChannelId::Property(StateProperty::MeshGeometry {
            mesh,
        })) = &channels[0]
        {
            return mesh_target(mesh, None);
        }
        return Some(TimelineTarget::Channel {
            row: channels[0].clone(),
            // Playing samples update the same controls; paused edits retain
            // their exact time so seeking cannot redirect an old draft.
            time: (!editor.animation()?.playing).then_some(editor.animation()?.edit_time.to_bits()),
        });
    }
    (!channels.is_empty()).then(|| TimelineTarget::Rows(channels.clone()))
}

fn interpolations(supports: impl Fn(MotionInterpolation) -> bool) -> Vec<Choice> {
    curves::INTERPOLATIONS
        .into_iter()
        .filter(|(kind, _)| supports(*kind))
        .map(|(kind, value)| Choice {
            value: value.into(),
            label: curves::kind_label(kind).into(),
        })
        .collect()
}
fn presets<const RESTRICTED_ONLY: bool>(_: &Document) -> Vec<Choice> {
    MotionEasingPreset::ALL
        .into_iter()
        .filter(|preset| !RESTRICTED_ONLY || preset.supports_restricted_time())
        .map(|preset| Choice {
            value: curves::preset_id(preset),
            label: curves::preset_label(preset).into(),
        })
        .collect()
}

impl TimelineTarget {
    pub(crate) fn choices(&self, document: &Document, id: PropertyKey) -> Option<Vec<Choice>> {
        if id == CURVE_SOURCE.key {
            let Self::Keys(keys) = self else { return None };
            let [key] = keys.as_slice() else { return None };
            let state = document.skeletal_document();
            let mut choices = vec![Choice {
                value: INDEPENDENT.to_owned(),
                label: t!("timeline.independent_curve").into(),
            }];
            for id in state.motion_order() {
                let motion = state.motion_source(id)?;
                for (index, usage) in motion.tracks.standard().enumerate() {
                    if usage.call.id != key.track_id {
                        choices.push(Choice {
                            value: usage.call.id.clone(),
                            label: format!("{} · #{}", motion.name, index + 1).into(),
                        });
                    }
                }
            }
            return Some(choices);
        }
        let Self::MeshDeform { mesh, vertex, .. } = self else {
            return None;
        };
        let state = document.skeletal_document();
        if id == MESH_INFLUENCE.key {
            return Some(
                state
                    .mesh(mesh)?
                    .skinning
                    .as_ref()?
                    .vertex(*vertex)?
                    .influences
                    .iter()
                    .map(|influence| {
                        let bone = state
                            .bone(&influence.bind.bone_id)
                            .map_or(influence.bind.bone_id.as_str(), |bone| bone.name.as_str());
                        Choice {
                            value: influence.id.to_string(),
                            label: format!(
                                "{bone} · {} ({:.1}%)",
                                influence.id,
                                influence.bind.weight * 100.
                            )
                            .into(),
                        }
                    })
                    .collect(),
            );
        }
        if id != MESH_VERTEX.key {
            return None;
        }
        Some(
            state
                .mesh(mesh)?
                .vertex_ids
                .iter()
                .map(|id| {
                    let value = id.to_string();
                    Choice {
                        label: value.clone().into(),
                        value,
                    }
                })
                .collect(),
        )
    }

    fn projection(
        &self,
        editor: &Editor,
    ) -> Option<std::sync::Arc<zipzi_editor_core::TimelineProjection>> {
        editor.timeline_baseline_projection()
    }
    pub(super) fn definition(&self, editor: &Editor) -> FormDefinition {
        let mut fields = Vec::new();
        let Some(projection) = self.projection(editor) else {
            return FormDefinition::default();
        };
        match self {
            Self::MeshDeform {
                mesh,
                key,
                influence,
                ..
            } => {
                let editable = projection
                    .channel(&TimelineChannelId::Property(StateProperty::MeshGeometry {
                        mesh: mesh.clone(),
                    }))
                    .is_some_and(|channel| channel.editable);
                if let Some(key) = key.as_ref().and_then(|key| projection.key(key)) {
                    let mut time =
                        TIME.range(0., projection.duration, 1. / f64::from(projection.fps));
                    time.readonly = !key.time_editable;
                    fields.push(FieldSpec::new(time, "timeline.time", FieldEditor::Number));
                }
                let mut vertex =
                    FieldSpec::new(MESH_VERTEX, "timeline.mesh_vertex", FieldEditor::Select);
                vertex.searchable = true;
                fields.push(vertex);
                let labels = if influence.is_some() {
                    let mut influence = FieldSpec::new(
                        MESH_INFLUENCE,
                        "timeline.mesh_influence",
                        FieldEditor::Select,
                    );
                    influence.searchable = true;
                    fields.push(influence);
                    ["timeline.mesh_bind_x", "timeline.mesh_bind_y"]
                } else {
                    ["timeline.mesh_local_x", "timeline.mesh_local_y"]
                };
                for (mut spec, label) in [MESH_X, MESH_Y].into_iter().zip(labels) {
                    spec.readonly = !editable
                        || key
                            .as_ref()
                            .and_then(|key| projection.key(key))
                            .is_some_and(|key| !key.time_editable);
                    fields.push(FieldSpec::new(spec, label, FieldEditor::Number));
                }
            }
            Self::Keys(keys) => {
                if keys.len() == 1
                    && let Some(key) = projection.key(&keys[0])
                {
                    let mut time =
                        TIME.range(0., projection.duration, 1. / f64::from(projection.fps));
                    time.readonly = !key.time_editable;
                    fields.push(FieldSpec::new(time, "timeline.time", FieldEditor::Number));
                    let track = &projection.tracks[&key.reference.track_id];
                    if track.curve().is_some() {
                        let mut source = CURVE_SOURCE;
                        source.readonly = !track.editable;
                        let mut field =
                            FieldSpec::new(source, "timeline.curve_source", FieldEditor::Select);
                        field.searchable = true;
                        fields.push(field);
                    }
                    let skeletal = track.bone_curve().is_some();
                    if track.curve().is_some() || skeletal {
                        let mut value = VALUE;
                        value.readonly = !track.editable || (skeletal && !key.time_editable);
                        if let Some((min, max)) = projection
                            .channel(&track.channel)
                            .and_then(|channel| channel.input_range())
                        {
                            value = value.range(min.into(), max.into(), 0.001);
                        }
                        fields.push(FieldSpec::new(value, "timeline.value", FieldEditor::Number));
                        if track.curve().is_some()
                            && editor
                                .document()
                                .unwrap()
                                .skeletal_document()
                                .motion_curve_peer(&key.reference.track_id)
                                .is_some()
                        {
                            let mut local = LOCAL_VALUE;
                            local.readonly = value.readonly;
                            if let Some((min, max)) = projection
                                .channel(&track.channel)
                                .and_then(|c| c.input_range())
                            {
                                local = local.range(min.into(), max.into(), 0.001);
                            }
                            fields.push(FieldSpec::new(
                                local,
                                "timeline.independent_value",
                                FieldEditor::Number,
                            ));
                        }
                    }
                }
                let settings = projection.curve_settings(keys, false);
                use zipzi_sdk::MotionIntervalCapabilities as C;
                let choices: fn(&Document) -> Vec<Choice> = match settings.capabilities {
                    C::Curve => |_| interpolations(|kind| C::Curve.supports_interpolation(kind)),
                    C::ManualBezier => {
                        |_| interpolations(|kind| C::ManualBezier.supports_interpolation(kind))
                    }
                    C::LinearStepped => {
                        |_| interpolations(|kind| C::LinearStepped.supports_interpolation(kind))
                    }
                    C::Stepped => {
                        |_| interpolations(|kind| C::Stepped.supports_interpolation(kind))
                    }
                    C::ReadOnly => |_| Vec::new(),
                };
                let mut specs = vec![
                    FieldSpec::new(INTERPOLATION, "timeline.interpolation", FieldEditor::Select)
                        .choices(false, choices),
                ];
                if settings.easing_presets() {
                    let choices = if settings.restricted_conversion_locked {
                        presets::<true>
                    } else {
                        presets::<false>
                    };
                    specs.push(
                        FieldSpec::new(PRESET, "timeline.easing", FieldEditor::Select)
                            .choices(false, choices),
                    );
                }
                if settings.supports_frame_step() {
                    specs.push(FieldSpec::new(
                        FRAME_STEP,
                        "timeline.frame_step_n",
                        FieldEditor::Number,
                    ));
                }
                if settings.keys.len() == 1 {
                    let track = &projection.tracks[&settings.keys[0].track_id];
                    if let Some(index) = track
                        .keys
                        .iter()
                        .position(|k| k.reference == settings.keys[0])
                    {
                        let end = &track.keys[index + 1].reference;
                        if let Some(handles) = projection.display_handles(end) {
                            let bone = matches!(
                                track.channel,
                                TimelineChannelId::Property(StateProperty::Bone { .. })
                            );
                            for (mut spec, label, horizontal) in [
                                (C1_TIME, "timeline.control1_time", true),
                                (
                                    C1_VALUE,
                                    if bone {
                                        "timeline.control1_contribution"
                                    } else {
                                        "timeline.control1_value"
                                    },
                                    false,
                                ),
                                (C2_TIME, "timeline.control2_time", true),
                                (
                                    C2_VALUE,
                                    if bone {
                                        "timeline.control2_contribution"
                                    } else {
                                        "timeline.control2_value"
                                    },
                                    false,
                                ),
                            ] {
                                spec.readonly = if horizontal {
                                    !handles.horizontal_editable
                                } else {
                                    !handles.value_editable
                                };
                                specs.push(FieldSpec::new(spec, label, FieldEditor::Number));
                            }
                        }
                    }
                }
                for mut spec in specs {
                    spec.binding.readonly |= !settings.enabled();
                    spec.section = Some("timeline.interval_curve");
                    fields.push(spec);
                }
            }
            Self::Events(events) if events.len() == 1 => {
                fields.push(FieldSpec::new(
                    TIME.range(0., projection.duration, 1. / f64::from(projection.fps)),
                    "timeline.time",
                    FieldEditor::Number,
                ));
                fields.push(FieldSpec::new(
                    EVENT,
                    "timeline.event_value",
                    FieldEditor::Text,
                ));
            }
            Self::Channel { row, .. } => {
                if let Some(row) = projection.rows.iter().find(|r| &r.id == row)
                    && let Some(channel) =
                        row.channel.as_ref().and_then(|id| projection.channel(id))
                    && channel.id.has_scalar_value()
                    && (row.track_id.is_some() || channel.tracks.len() <= 1)
                {
                    let (min, max) = channel.input_range().unwrap_or((-1e9, 1e9));
                    let mut spec = VALUE.range(min.into(), max.into(), 0.001);
                    spec.readonly = !channel.editable;
                    fields.push(FieldSpec::new(
                        spec,
                        "timeline.raw_value",
                        FieldEditor::Number,
                    ));
                }
            }
            _ => {}
        }
        for field in &mut fields {
            if matches!(field.editor, FieldEditor::Number | FieldEditor::Text) {
                *field = field.with_live_text();
            }
            if field.binding.key == VALUE.key && field.binding.max - field.binding.min < 1e6 {
                field.drag_distance = Some(400.);
            }
        }
        let navigation = (!matches!(self, Self::MeshDeform { .. })
            && !projection.events.is_empty())
        .then(|| NavigationSpec {
            label: "timeline.event_list",
            choices: projection
                .events
                .iter()
                .enumerate()
                .map(|(index, event)| Choice {
                    value: event.id.clone(),
                    label: format!("{} · {:.6}s · {}", index + 1, event.time, event.value).into(),
                })
                .collect(),
            select: select_event,
        });
        FormDefinition { fields, navigation }
    }
    pub(super) fn values(&self, editor: &Editor) -> anyhow::Result<PropertyValues> {
        let projection = self
            .projection(editor)
            .ok_or_else(|| anyhow::anyhow!("Motion no longer exists"))?;
        let mut values = PropertyValues::new();
        match self {
            Self::MeshDeform {
                mesh,
                vertex,
                influence,
                key,
                time,
            } => {
                let time = if let Some(reference) = key {
                    let key = projection
                        .key(reference)
                        .ok_or_else(|| anyhow::anyhow!("Key no longer exists"))?;
                    values.insert(TIME.key, PropertyValue::Float(key.time as f32));
                    key.time as f32
                } else {
                    let time = time
                        .map(f32::from_bits)
                        .unwrap_or_else(|| editor.animation().map_or(0., |a| a.edit_time));
                    zipzi_editor_core::timeline_time(
                        f64::from(time),
                        projection.fps,
                        editor.timeline_view().is_some_and(|view| view.snap),
                    )?
                };
                let position = editor.mesh_deform_position(mesh, *vertex, *influence, time)?;
                if let Some(influence) = influence {
                    values.insert(
                        MESH_INFLUENCE.key,
                        PropertyValue::Text(influence.to_string()),
                    );
                }
                values.insert(MESH_VERTEX.key, PropertyValue::Text(vertex.to_string()));
                values.insert(MESH_X.key, PropertyValue::Float(position.x));
                values.insert(MESH_Y.key, PropertyValue::Float(position.y));
            }
            Self::Keys(keys) => {
                anyhow::ensure!(
                    keys.iter().all(|key| projection.key(key).is_some()),
                    "Keys no longer exist"
                );
                if keys.len() == 1 {
                    let key = projection.key(&keys[0]).unwrap();
                    let track = &key.reference.track_id;
                    if projection.tracks[track].curve().is_some() {
                        let state = editor.document().unwrap().skeletal_document();
                        let source = state.motion_curve_peer(track).unwrap_or(INDEPENDENT);
                        values.insert(CURVE_SOURCE.key, PropertyValue::Text(source.into()));
                        if source != INDEPENDENT {
                            values.insert(
                                LOCAL_VALUE.key,
                                PropertyValue::Float(projection.key_input_value(key)?),
                            );
                        }
                    }
                    values.insert(TIME.key, PropertyValue::Float(key.time as f32));
                    values.insert(
                        VALUE.key,
                        PropertyValue::Float(projection.key_input_value(key)?),
                    );
                }
                let settings = projection.curve_settings(keys, false);
                values.insert(
                    INTERPOLATION.key,
                    PropertyValue::Text(match settings.interpolation {
                        TimelineMixed::Uniform(kind) => curves::kind_id(kind).into(),
                        TimelineMixed::Mixed => t!("properties.mixed").into_owned(),
                        TimelineMixed::Empty if settings.sampled => {
                            t!("timeline.sampled_curve").into_owned()
                        }
                        TimelineMixed::Empty => "—".into(),
                    }),
                );
                values.insert(
                    PRESET.key,
                    PropertyValue::Text(match settings.preset {
                        TimelineMixed::Uniform(Some(preset)) => curves::preset_id(preset),
                        TimelineMixed::Uniform(None) => t!("timeline.custom_curve").into_owned(),
                        _ => t!("properties.mixed").into_owned(),
                    }),
                );
                values.insert(
                    FRAME_STEP.key,
                    match settings.frame_step {
                        TimelineMixed::Uniform(MotionFrameStep::EveryFrames { frames }) => {
                            PropertyValue::Double(frames as f64)
                        }
                        TimelineMixed::Uniform(MotionFrameStep::Off {}) => {
                            PropertyValue::Double(1.)
                        }
                        _ => PropertyValue::Text(t!("properties.mixed").into_owned()),
                    },
                );
                if settings.keys.len() == 1 {
                    let track = &projection.tracks[&settings.keys[0].track_id];
                    if let Some(index) = track
                        .keys
                        .iter()
                        .position(|k| k.reference == settings.keys[0])
                        && let Some(handles) = editor.timeline_projection().and_then(|current| {
                            current.display_handles(&track.keys[index + 1].reference)
                        })
                    {
                        values.insert(
                            C1_TIME.key,
                            PropertyValue::Double(handles.control1.time.into()),
                        );
                        values.insert(C1_VALUE.key, PropertyValue::Float(handles.control1.value));
                        values.insert(
                            C2_TIME.key,
                            PropertyValue::Double(handles.control2.time.into()),
                        );
                        values.insert(C2_VALUE.key, PropertyValue::Float(handles.control2.value));
                    }
                }
            }
            Self::Events(events) if events.len() == 1 => {
                let event = projection
                    .events
                    .iter()
                    .find(|event| event.id == events[0])
                    .ok_or_else(|| anyhow::anyhow!("Event no longer exists"))?;
                values.insert(TIME.key, PropertyValue::Float(event.time));
                values.insert(EVENT.key, PropertyValue::Text(event.value.clone()));
            }
            Self::Channel { row, time } => {
                let row = projection
                    .rows
                    .iter()
                    .find(|r| &r.id == row)
                    .ok_or_else(|| anyhow::anyhow!("Channel no longer exists"))?;
                if let Some(channel) = row.channel.as_ref().and_then(|id| projection.channel(id))
                    && channel.id.has_scalar_value()
                {
                    let value =
                        projection
                            .raw_value(
                                &channel.id,
                                row.track_id.as_deref(),
                                f64::from(time.map(f32::from_bits).unwrap_or_else(|| {
                                    editor.animation().map_or(0., |a| a.edit_time)
                                })),
                            )
                            .unwrap_or(channel.default_value);
                    values.insert(VALUE.key, PropertyValue::Float(value));
                }
            }
            _ => {}
        }
        Ok(values)
    }
    pub(super) fn command(
        &self,
        editor: &Editor,
        changes: &PropertyValues,
    ) -> anyhow::Result<TimelineCommand> {
        let projection = self
            .projection(editor)
            .ok_or_else(|| anyhow::anyhow!("Motion no longer exists"))?;
        let (&id, value) = changes
            .first_key_value()
            .ok_or_else(|| anyhow::anyhow!("No property change"))?;
        anyhow::ensure!(changes.len() == 1, "Edit one property at a time");
        let definition = self.definition(editor);
        let spec = definition
            .field(id)
            .ok_or_else(|| anyhow::anyhow!("Property no longer exists"))?;
        anyhow::ensure!(!spec.binding.readonly, "This property is read only");
        spec.binding.validate(value)?;
        Ok(match self {
            Self::MeshDeform { key: Some(key), .. } if id == TIME.key => TimelineCommand::SetKey {
                key: key.clone(),
                time: value.number().unwrap(),
                value: 0.,
            },
            Self::MeshDeform {
                mesh,
                vertex,
                influence,
                key,
                ..
            } if [MESH_X.key, MESH_Y.key].contains(&id) => editor.mesh_deform_field_command(
                mesh,
                *vertex,
                *influence,
                key.as_ref(),
                changes
                    .get(&MESH_X.key)
                    .and_then(PropertyValue::number)
                    .map(|v| v as f32),
                changes
                    .get(&MESH_Y.key)
                    .and_then(PropertyValue::number)
                    .map(|v| v as f32),
            )?,
            Self::Keys(keys) if id == LOCAL_VALUE.key => {
                let key = &keys[0];
                TimelineCommand::WriteSelection(vec![
                    TimelineCommand::CurveSource {
                        track: key.track_id.clone(),
                        source_track: None,
                    },
                    TimelineCommand::SetKey {
                        key: key.clone(),
                        time: projection.key(key).unwrap().time,
                        value: value.number().unwrap() as f32,
                    },
                ])
            }
            Self::Keys(keys) if id == CURVE_SOURCE.key => {
                let PropertyValue::Text(source) = value else {
                    anyhow::bail!("Choose a curve source")
                };
                TimelineCommand::CurveSource {
                    track: keys[0].track_id.clone(),
                    source_track: (source != INDEPENDENT).then(|| source.clone()),
                }
            }
            Self::Keys(keys) if id == INTERPOLATION.key => {
                let PropertyValue::Text(kind) = value else {
                    anyhow::bail!("Invalid interpolation")
                };
                let kind = match kind.as_str() {
                    "linear" => MotionInterpolation::Linear,
                    "auto_smooth" => MotionInterpolation::AutoSmooth,
                    "bezier" => MotionInterpolation::Bezier,
                    "stepped" => MotionInterpolation::Stepped,
                    "inverse" => MotionInterpolation::InverseStepped,
                    _ => anyhow::bail!("Choose an interpolation"),
                };
                TimelineCommand::Interpolation {
                    keys: keys.clone(),
                    kind,
                }
            }
            Self::Keys(keys) if id == PRESET.key => {
                let PropertyValue::Text(value) = value else {
                    anyhow::bail!("Choose a preset")
                };
                let preset = serde_json::from_value(serde_json::Value::String(value.clone()))?;
                TimelineCommand::EasingPreset {
                    keys: keys.clone(),
                    preset,
                }
            }
            Self::Keys(keys) if id == FRAME_STEP.key => {
                let n = value
                    .number()
                    .ok_or_else(|| anyhow::anyhow!("Enter a positive integer"))?;
                anyhow::ensure!(
                    n.fract() == 0. && (1. ..=u32::MAX as f64).contains(&n),
                    "Enter a positive integer"
                );
                TimelineCommand::FrameStep {
                    keys: keys.clone(),
                    frame_step: MotionFrameStep::from_frames(n as u32).unwrap(),
                }
            }
            Self::Keys(keys)
                if [C1_TIME.key, C1_VALUE.key, C2_TIME.key, C2_VALUE.key].contains(&id) =>
            {
                let settings = projection.curve_settings(keys, false);
                anyhow::ensure!(
                    settings.enabled() && settings.keys.len() == 1,
                    "Select one editable interval"
                );
                let track = &projection.tracks[&settings.keys[0].track_id];
                let index = track
                    .keys
                    .iter()
                    .position(|k| k.reference == settings.keys[0])
                    .unwrap();
                let end = track.keys[index + 1].reference.clone();
                let handles = projection
                    .display_handles(&end)
                    .ok_or_else(|| anyhow::anyhow!("No handles"))?;
                let first = id == C1_TIME.key || id == C1_VALUE.key;
                let point = if first {
                    handles.control1
                } else {
                    handles.control2
                };
                let handle = if first {
                    zipzi_sdk::MotionBezierHandle::Control1
                } else {
                    zipzi_sdk::MotionBezierHandle::Control2
                };
                let time = if id == C1_TIME.key || id == C2_TIME.key {
                    value.number().unwrap()
                } else {
                    point.time.into()
                };
                let value = if id == C1_VALUE.key || id == C2_VALUE.key {
                    value.number().unwrap() as f32
                } else {
                    point.value
                };
                if handles.supports_alignment
                    && editor
                        .timeline_view()
                        .is_some_and(|view| view.aligned_handles)
                {
                    TimelineCommand::AlignedHandle {
                        end,
                        handle,
                        time,
                        value,
                    }
                } else {
                    TimelineCommand::Handle {
                        end,
                        handle,
                        time,
                        value,
                    }
                }
            }
            Self::Keys(keys) if keys.len() == 1 => {
                let key = projection
                    .key(&keys[0])
                    .ok_or_else(|| anyhow::anyhow!("Key no longer exists"))?;
                TimelineCommand::SetKey {
                    key: keys[0].clone(),
                    time: if id == TIME.key {
                        value.number().unwrap()
                    } else {
                        key.time
                    },
                    value: if id == VALUE.key {
                        let track = &projection.tracks[&key.reference.track_id];
                        projection.bone_contribution(
                            projection.channel(&track.channel).unwrap(),
                            key.time as f32,
                            value.number().unwrap() as f32,
                        )?
                    } else {
                        key.value
                    },
                }
            }
            Self::Events(events) if events.len() == 1 => {
                let event = projection
                    .events
                    .iter()
                    .find(|event| event.id == events[0])
                    .ok_or_else(|| anyhow::anyhow!("Event no longer exists"))?;
                TimelineCommand::Event {
                    id: event.id.clone(),
                    time: if id == TIME.key {
                        value.number().unwrap()
                    } else {
                        event.time.into()
                    },
                    value: if let PropertyValue::Text(text) = value {
                        text.clone()
                    } else {
                        event.value.clone()
                    },
                }
            }
            Self::Channel { row, time } => {
                anyhow::ensure!(
                    editor
                        .animation()
                        .is_some_and(|a| Some(a.edit_time.to_bits()) == *time),
                    "Editing time changed"
                );
                let row = projection
                    .rows
                    .iter()
                    .find(|r| &r.id == row)
                    .ok_or_else(|| anyhow::anyhow!("Channel no longer exists"))?;
                TimelineCommand::WriteValue {
                    channel: row
                        .channel
                        .clone()
                        .ok_or_else(|| anyhow::anyhow!("Select a channel"))?,
                    track_id: row.track_id.clone(),
                    selected_key: editor
                        .timeline_view()
                        .and_then(|state| {
                            state.keys.iter().find(|key| {
                                row.keys.contains(key)
                                    && projection.key(key).is_some_and(|key| {
                                        key.time
                                            == f64::from(time.map(f32::from_bits).unwrap_or_else(
                                                || editor.animation().map_or(0., |a| a.edit_time),
                                            ))
                                    })
                            })
                        })
                        .cloned(),
                    value: value.number().unwrap() as f32,
                }
            }
            _ => anyhow::bail!("Select one editable item"),
        })
    }
    pub(crate) fn title(&self, editor: &Editor) -> SharedString {
        match self {
            Self::MeshDeform { mesh, key, .. } => {
                let projection = self.projection(editor);
                let name = projection
                    .as_ref()
                    .and_then(|p| {
                        p.channel(&TimelineChannelId::Property(StateProperty::MeshGeometry {
                            mesh: mesh.clone(),
                        }))
                    })
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| t!("timeline.mesh_deforms").into_owned());
                if let Some((p, key)) = projection.as_ref().zip(key.as_ref())
                    && let Some(point) = p.key(key)
                {
                    format!(
                        "{name} · {} {}",
                        t!("timeline.frame"),
                        (point.time * f64::from(p.fps)).round()
                    )
                    .into()
                } else {
                    name.into()
                }
            }
            Self::Keys(keys) => {
                let Some(p) = self.projection(editor) else {
                    return t!("timeline.selected_keys", count = keys.len()).into();
                };
                let mut fields = keys
                    .iter()
                    .filter_map(|k| p.tracks.get(&k.track_id))
                    .filter_map(|track| p.channel(&track.channel))
                    .map(|c| c.name.as_str())
                    .collect::<Vec<_>>();
                fields.sort_unstable();
                fields.dedup();
                if let [key] = keys.as_slice()
                    && let Some(point) = p.key(key)
                {
                    format!(
                        "{} · {} {}",
                        fields.join(", "),
                        t!("timeline.frame"),
                        (point.time * f64::from(p.fps)).round()
                    )
                    .into()
                } else {
                    format!(
                        "{} · {}",
                        t!("timeline.selected_keys", count = keys.len()),
                        fields.join(", ")
                    )
                    .into()
                }
            }
            Self::Events(events) => t!("properties.selected_events", count = events.len()).into(),
            Self::Channel { row, .. } => self
                .projection(editor)
                .and_then(|p| {
                    p.rows
                        .iter()
                        .find(|r| &r.id == row)
                        .map(|row| row.name.clone())
                })
                .unwrap_or_else(|| t!("timeline.raw_value").into_owned())
                .into(),
            Self::Rows(rows) => t!("properties.selected_channels", count = rows.len()).into(),
            Self::Mixed { keys, events } => {
                t!("properties.selected_items", count = keys + events).into()
            }
        }
    }
}

fn select_event(editor: &mut Editor, target: &InspectorTarget, id: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        super::target(editor).as_ref() == Some(target)
            && editor.timeline_projection().is_some_and(|p| {
                p.clip_id == target.object.id && p.events.iter().any(|event| event.id == id)
            }),
        "Selection changed"
    );
    editor.update_timeline_view(target.document, |view| {
        view.keys.clear();
        view.events.clear();
        view.events.insert(id.to_owned());
        view.channels.clear();
        view.channels.insert(TimelineRowId::Events);
        view.curve_focus = None;
        view.reveal_row = Some(TimelineRowId::Events);
    })
}

pub(crate) fn selected_constraint(
    target: &TimelineTarget,
    projection: &zipzi_editor_core::TimelineProjection,
) -> Option<String> {
    let id = match target {
        TimelineTarget::Channel { row, .. } => projection
            .rows
            .iter()
            .find(|r| &r.id == row)?
            .channel
            .as_ref()?,
        TimelineTarget::Keys(keys)
            if !keys.is_empty() && keys.iter().all(|k| k.track_id == keys[0].track_id) =>
        {
            &projection.tracks.get(&keys[0].track_id)?.channel
        }
        _ => return None,
    };
    match id {
        TimelineChannelId::Property(StateProperty::Constraint { constraint: id, .. })
        | TimelineChannelId::PhysicsReset(id) => Some(id.clone()),
        _ => None,
    }
}

pub(crate) fn details(target: &InspectorTarget, editor: &Editor) -> Vec<DetailRow> {
    let Some(selection) = target.timeline() else {
        return vec![];
    };
    let mut rows = Vec::new();
    if let TimelineTarget::Keys(keys) = selection
        && let Some(projection) = selection.projection(editor)
    {
        if let [key] = keys.as_slice()
            && let Some(document) = editor.document()
        {
            let state = document.skeletal_document();
            if state.motion_curve_peer(&key.track_id).is_some()
                && let Some(usage) = state
                    .motion_source(&projection.clip_id)
                    .and_then(|motion| motion.tracks.get(&key.track_id))
            {
                let mut affected = Vec::new();
                for id in state.motion_order() {
                    let motion = state.motion_source(id).unwrap();
                    for (index, other) in motion.tracks.standard().enumerate() {
                        if other.call.function_id == usage.call.function_id {
                            affected.push(format!("{} · #{}", motion.name, index + 1));
                        }
                    }
                }
                rows.push(DetailRow::field(
                    "property-curve-users",
                    t!("timeline.curve_users"),
                    affected.join(", "),
                ));
            }
        }
        let settings = projection.curve_settings(keys, false);
        rows.push(DetailRow::Hint(curves::settings_hint(&settings).into()));
        if settings.restricted_conversion_locked {
            rows.push(DetailRow::Hint(
                t!("timeline.preset_conversion_locked").into(),
            ));
        }
        if let TimelineMixed::Uniform(Some(preset)) = settings.preset
            && preset.definition().approximate
        {
            rows.push(DetailRow::Hint(t!("timeline.approximate_preset").into()));
        }
        if settings.supports_frame_step() {
            rows.push(DetailRow::Hint(t!("timeline.step_semantics").into()));
        }
    }
    if matches!(selection, TimelineTarget::Mixed { .. }) {
        rows.push(DetailRow::Hint(t!("timeline.curve_events_selected").into()));
    }
    if let TimelineTarget::Channel { row, .. } = selection
        && let Some(projection) = selection.projection(editor)
        && let Some(row) = projection.rows.iter().find(|r| &r.id == row)
        && let Some(channel) = row.channel.as_ref().and_then(|id| projection.channel(id))
    {
        rows.push(DetailRow::property(
            "property-channel-target",
            t!("properties.channel_target"),
            channel.runtime_id.clone(),
        ));
        if let Some((min, max)) = channel.range {
            rows.push(DetailRow::property(
                "property-channel-range",
                t!("properties.channel_range"),
                format!("{min} … {max}"),
            ));
        }
        for diagnostic in &channel.diagnostics {
            rows.push(DetailRow::text(t!(match diagnostic {
                zipzi_editor_core::TimelineDiagnostic::OpaqueClip => "timeline.opaque",
                zipzi_editor_core::TimelineDiagnostic::UnresolvedTarget =>
                    "timeline.unresolved_hint",
                zipzi_editor_core::TimelineDiagnostic::UnsupportedModelChannel =>
                    "timeline.unsupported",
                zipzi_editor_core::TimelineDiagnostic::PartOpacityWithoutPose => "timeline.no_pose",
                zipzi_editor_core::TimelineDiagnostic::NonMonotonicBezier =>
                    "timeline.non_monotonic",
            })));
        }
    }
    if editor.animation().is_some_and(|a| a.playing) {
        rows.push(DetailRow::Hint(t!("timeline.pause_to_edit").into()));
    }
    rows
}
