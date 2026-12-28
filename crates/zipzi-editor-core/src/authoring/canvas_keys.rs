//! Resolve viewport edits against the active parameter, before any draft writes.
//! The same sample address is used for the explicit shortcut and the first drag.
use super::*;
use crate::{
    EditTarget, Editor, GridCellEdit, ParameterGridKind as Kind, ParameterTimeline,
    TimelineChannelId, TimelineCommand, ViewportBinding, ViewportKind,
};
use anyhow::{Result, anyhow, ensure};
use zipzi_core::{
    function::{
        Application, CHARACTER_INSTANCE, Contribution, FunctionEdit, FunctionProgram, MixMode,
        PropertyKey,
    },
    skeleton::BoneChannel,
};

pub(crate) enum CanvasSample {
    /// A bound column can be at a stored sample on a different parameter.
    Stored {
        binding: String,
        samples: Vec<String>,
    },
    /// Initial gesture for unbound properties, limited to the moved channels.
    Properties {
        axis: String,
        value: f32,
        properties: Vec<PropertyKey>,
    },
    Create {
        axis: String,
        value: f32,
        object: ObjectRef,
    },
    Cell(Box<GridCellEdit>),
}

impl CanvasSample {
    /// Keep the affected members visible until the automatic slice
    /// insertion is either committed on release or cancelled.
    pub(crate) fn layout_preview(&self) -> Option<String> {
        let Self::Cell(cell) = self else { return None };
        let row = cell.row();
        (self.missing() && row.shared_layout()).then(|| {
            format!(
                "{}  {} → {} · {}",
                row.label,
                row.size,
                cell.new_size(),
                row.member_names()
            )
        })
    }

    pub fn missing(&self) -> bool {
        match self {
            Self::Stored { .. } => false,
            Self::Properties { .. } | Self::Create { .. } => true,
            Self::Cell(cell) => cell.coordinates().iter().any(|c| c.insert),
        }
    }

    /// Use the reserved sample IDs. A repeat axis can display its first
    /// sample while the edit cursor addresses the last one.
    pub fn ordinary_slot(&self, model: &zipzi_core::state::DocumentState) -> Result<usize> {
        let cell = match self {
            Self::Cell(cell) => cell,
            Self::Create {
                object,
                axis,
                value,
            } if object.kind == ObjectKind::Mesh => {
                return model
                    .binding_for_mesh(&object.id)
                    .and_then(|binding| binding.axes.iter().find(|a| a.parameter_id == *axis))
                    .and_then(|a| a.keys.iter().position(|key| key == value))
                    .ok_or_else(|| anyhow!("Missing initial mesh keyform"));
            }
            Self::Stored { binding, samples } => {
                let grid = model
                    .scene_binding(binding)
                    .ok_or_else(|| anyhow!("Missing property group"))?;
                return zipzi_core::function::GridLayout::new(&grid.axes)
                    .scene_slot(samples, &grid.track)
                    .ok_or_else(|| anyhow!("Missing property sample"));
            }
            Self::Properties { .. } | Self::Create { .. } => return Ok(0),
        };
        let address = cell
            .coordinates()
            .iter()
            .map(|c| (c.axis.clone(), c.sample.clone()))
            .collect();
        crate::OrdinaryGridSource::resolve(model, &cell.row().binding_ref(), Some(&address))
            .and_then(|source| source.slot)
            .ok_or_else(|| anyhow!("Missing keyform at the active coordinate"))
    }

    pub fn apply(&self, commands: &mut Commands<'_>) -> Result<()> {
        match self {
            Self::Create {
                axis,
                value,
                object,
            } => {
                let mut add = |action| {
                    commands.edit_parameter_keyforms(
                        std::slice::from_ref(&object.id),
                        axis,
                        *value,
                        action,
                        Default::default(),
                        &Default::default(),
                    )
                };
                // Start with an exact copy of the base at the cursor. Extending
                // this single sample copies it to the limits without interpolating.
                add(ParameterKeyformAction::AddCurrent)?;
                if object.kind == ObjectKind::Mesh {
                    // Ordinary grids hide the mesh outside their sampled range.
                    add(ParameterKeyformAction::AddEndpoints)?;
                }
                Ok(())
            }
            Self::Cell(cell) => cell.apply(commands, None),
            Self::Stored { .. } => Ok(()),
            Self::Properties {
                axis,
                value,
                properties,
            } => {
                use zipzi_core::BindingAxisEditing;
                super::sampling::create_property_group(
                    commands,
                    &Uuid::new_v4().to_string(),
                    properties.clone(),
                    vec![zipzi_core::BindingAxis::new(axis, vec![*value])],
                )?;
                Ok(())
            }
        }
    }
}

impl Document {
    fn canvas_cell(&self, view: &ParameterTimeline, index: usize) -> Result<CanvasSample> {
        let row = &view.rows[index];
        self.ensure_editable(&[row.binding_ref()])?;
        ensure!(
            row.editable_grid(),
            "Open the shared source to edit this shape"
        );
        ensure!(
            !row.has_external_readers() || view.has_keyform(index),
            "Review shared samples in the Function Editor first"
        );
        ensure!(
            !row.members.iter().any(|m| m.shared
                && matches!(
                    m.property,
                    PropertyKey::MeshGeometry { .. } | PropertyKey::WarpPoints { .. }
                )),
            "Open the shared geometry source"
        );
        Ok(CanvasSample::Cell(Box::new(
            view.cell(index)
                .ok_or_else(|| anyhow!("Invalid shape coordinate"))?,
        )))
    }

    fn canvas_group(
        &self,
        view: &ParameterTimeline,
        group: &crate::property::ShapeGroup,
    ) -> Result<CanvasSample> {
        if let Some(index) = view.rows.iter().position(|r| r.binding == group.binding) {
            return self.canvas_cell(view, index);
        }
        self.ensure_editable(&[ObjectRef::new(ObjectKind::SceneBinding, &group.binding)])?;
        Ok(CanvasSample::Stored {
            binding: group.binding.clone(),
            samples: group
                .samples
                .clone()
                .ok_or_else(|| anyhow!("Select a stored sample on this property's parameter"))?,
        })
    }

    pub(crate) fn warp_canvas_sample(
        &self,
        view: &ParameterTimeline,
        object: &ObjectRef,
    ) -> Result<CanvasSample> {
        ensure!(
            self.character_axis_active() && !view.linked_preview,
            "Switch to Edit Shape"
        );
        self.ensure_editable(std::slice::from_ref(object))?;
        if let Some(group) = self
            .property_scope(object)
            .group(zipzi_core::function::WARP_POINTS)
        {
            ensure!(
                !group
                    .shared
                    .iter()
                    .any(|f| f == zipzi_core::function::WARP_POINTS),
                "Review the shared lattice or isolate it in the parameter timeline"
            );
            return self.canvas_group(view, group);
        }
        let model = self.committed_model();
        if let Some(binding) = model.warp_binding(&object.id) {
            self.ensure_editable(&[ObjectRef::new(ObjectKind::SceneBinding, &binding.id)])?;
            ensure!(
                binding.axes.is_empty(),
                "Select the lattice grid on its driving parameter"
            );
        } else if !model.scene_binding_ids(&object.id).is_empty() {
            return Ok(CanvasSample::Properties {
                axis: view.context.axis.id.clone(),
                value: view.cursor,
                properties: vec![PropertyKey::WarpPoints {
                    deformer: object.id.clone(),
                }],
            });
        }
        self.canvas_sample(view, object)
    }

    pub(crate) fn canvas_sample(
        &self,
        view: &ParameterTimeline,
        object: &ObjectRef,
    ) -> Result<CanvasSample> {
        ensure!(
            self.character_axis_active() && !view.linked_preview,
            "Switch to Edit Shape"
        );
        self.ensure_editable(std::slice::from_ref(object))?;
        let mut rows = view.rows.iter().enumerate().filter(|(_, r)| {
            r.target == *object && matches!(r.kind, Kind::Ordinary | Kind::Deform)
        });
        let mut selected = rows.clone().filter(|(i, _)| view.row_selected(*i));
        let choice = if let Some(row) = selected.next() {
            ensure!(selected.next().is_none(), "Select one geometry source");
            Some(row)
        } else {
            let row = rows.next();
            ensure!(
                rows.next().is_none(),
                "Select an ordinary shape or Deform row"
            );
            row
        };
        if let Some((index, _)) = choice {
            return self.canvas_cell(view, index);
        }
        let model = self.committed_model();
        ensure!(
            model
                .parameter(&view.context.axis.id)
                .is_some_and(|p| p.kind == ParameterKind::Normal),
            "Choose a normal parameter"
        );
        ensure!(
            model.scene_binding_ids(&object.id).len() <= 1,
            "Select the property group on its parameter axis"
        );
        if let Some(binding) = self.ordinary_binding(object) {
            self.ensure_editable(&[binding.reference])?;
            ensure!(
                binding.axes.is_empty(),
                "Add this axis to the existing shape with Sampling first"
            );
        }
        Ok(CanvasSample::Create {
            axis: view.context.axis.id.clone(),
            value: view.cursor,
            object: object.clone(),
        })
    }
}

fn viewport_key_target(viewport: ViewportKind, kind: ObjectKind) -> bool {
    matches!(kind, ObjectKind::Mesh | ObjectKind::Bone)
        || (viewport == ViewportKind::Modeling && kind == ObjectKind::Deformer)
}

impl Editor {
    /// With no rows yet for the selected objects, the parameter toolbar and
    /// its K shortcut can create their first shape just like the viewport.
    pub fn first_parameter_pose_binding(
        &self,
        view: &ParameterTimeline,
    ) -> Option<ViewportBinding> {
        let objects = self.workspace_selection();
        if objects.is_empty()
            || self.edit_target() != EditTarget::Character
            || view.linked_preview
            || view.has_row_selection()
            || self.call_key_selection().is_some()
            || self.viewport_interaction_active()
            || self.gesture_active()
            || self.manual_active()
        {
            return None;
        }
        let doc = self.document()?;
        let binding = self.primary_viewport_binding()?;
        // These objects have no rows yet. Match the search against their names.
        let search = self
            .function_view_state()
            .map_or("", |s| s.search.trim())
            .to_lowercase();
        (binding.kind == ViewportKind::Modeling
            && !doc.has_pending_edit()
            && objects.iter().all(|object| {
                viewport_key_target(binding.kind, object.kind)
                    && self.viewport_contains(binding, object)
                    && doc.object_state(object).visible()
                    && !view
                        .properties
                        .iter()
                        .any(|row| row.property.target == *object)
                    && !view.rows.iter().any(|row| row.target == *object)
                    && (search.is_empty()
                        || doc
                            .object_index()
                            .name(object)
                            .to_lowercase()
                            .contains(&search))
                    && doc.canvas_sample(view, object).is_ok()
            }))
        .then_some(binding)
    }

    pub(crate) fn can_key_motion_selection(&self) -> bool {
        self.motion_head_editable()
            && self
                .timeline_projection()
                .is_some_and(|projection| projection.editable)
    }

    pub(crate) fn key_motion_objects(
        &mut self,
        binding: ViewportBinding,
        objects: Vec<ObjectRef>,
        channels: &[BoneChannel],
    ) -> Result<()> {
        ensure!(
            self.can_key_motion_selection(),
            "Pause on an editable motion"
        );
        let mut writes = vec![];
        let mut key = |property| -> Result<()> {
            let channel = TimelineChannelId::Property(property);
            if self.motion_field_key_at_head(&channel) != Some(true) {
                writes.push(self.motion_field_command(&channel, None)?);
            }
            Ok(())
        };
        for object in &objects {
            if object.kind == ObjectKind::Mesh {
                key(PropertyKey::MeshGeometry {
                    mesh: object.id.clone(),
                })?;
            } else {
                for &channel in channels {
                    key(PropertyKey::Bone {
                        bone: object.id.clone(),
                        channel,
                    })?;
                }
            }
        }
        if writes.is_empty() {
            return Ok(());
        }
        self.execute_timeline(binding.document, TimelineCommand::WriteSelection(writes))
    }

    pub(crate) fn can_key_viewport_selection(&self, binding: ViewportBinding) -> bool {
        self.validate_viewport_keys(binding).is_ok()
    }

    fn validate_viewport_keys(&self, binding: ViewportBinding) -> Result<()> {
        ensure!(
            self.viewport_binding_valid(binding)
                && !self.viewport_interaction_active()
                && !self.gesture_active()
                && !self.manual_active()
                && !self.picking_weight_bones()
                && !self.cursor_physics_active(),
            "Finish the viewport gesture first"
        );
        self.ensure_authoring_session(binding.document, "Viewport")?;
        let doc = self.document().unwrap();
        ensure!(
            !doc.has_pending_edit()
                && !doc.linked_preview()
                && match (self.edit_target(), binding.kind) {
                    (EditTarget::Character, ViewportKind::Modeling) => true,
                    (EditTarget::Motion, ViewportKind::Animation) =>
                        self.can_key_motion_selection(),
                    _ => false,
                },
            "Choose an editable parameter or pause on an editable motion"
        );
        let objects = self.workspace_selection();
        ensure!(
            !objects.is_empty()
                && objects
                    .iter()
                    .all(|o| viewport_key_target(binding.kind, o.kind)
                        && self.viewport_contains(binding, o)
                        && doc.object_state(o).visible()),
            "{}",
            if binding.kind == ViewportKind::Modeling {
                "Select visible meshes, bones or deformers"
            } else {
                "Select visible meshes or bones"
            }
        );
        doc.ensure_editable(objects)
    }

    /// Key the selected pose without toggling existing keys.
    pub fn key_viewport_selection(&mut self, binding: ViewportBinding) -> Result<()> {
        self.validate_viewport_keys(binding)?;
        let doc = self.document().unwrap();
        let objects = self.workspace_selection();
        match (self.edit_target(), binding.kind) {
            (EditTarget::Motion, ViewportKind::Animation) => {
                self.key_motion_objects(binding, objects.to_vec(), &BoneChannel::TRANSFORM)
            }
            (EditTarget::Character, ViewportKind::Modeling) => {
                let view = doc
                    .parameter_timeline()
                    .ok_or_else(|| anyhow!("Missing parameter axis"))?;
                ensure!(
                    !view.linked_preview && !doc.has_pending_edit(),
                    "Choose an editable parameter"
                );
                let mut samples = vec![];
                let mut curves = vec![];
                for object in objects {
                    if object.kind == ObjectKind::Bone {
                        let properties = view
                            .properties
                            .iter()
                            .filter(|r| r.property.target == *object);
                        let explicit = properties.clone().any(|r| view.property_selected(r));
                        let ordinary = view
                            .rows
                            .iter()
                            .enumerate()
                            .any(|(i, r)| r.target == *object && view.row_selected(i));
                        if explicit || (!ordinary && properties.clone().next().is_some()) {
                            for row in properties.filter(|r| !explicit || view.property_selected(r))
                            {
                                ensure!(row.local, "Open the shared curve");
                                if let Some(edit) =
                                    self.sample_local_key(&view.context, &row.source, view.cursor)?
                                {
                                    curves.push(edit);
                                }
                            }
                            if !ordinary {
                                continue;
                            }
                        }
                    }
                    let sample = doc.canvas_sample(&view, object)?;
                    if sample.missing() {
                        samples.push(sample);
                    }
                }
                if samples.is_empty() && curves.is_empty() {
                    return Ok(());
                }
                self.active_session_mut()
                    .unwrap()
                    .execute_authoring(|doc| {
                        doc.commit_parameter_edits("Key viewport selection", |commands| {
                            for sample in samples {
                                sample.apply(commands)?;
                            }
                            if !curves.is_empty() {
                                commands.edit_function_batch(curves)?;
                            }
                            Ok(())
                        })
                    })
                    .map(|_| ())
            }
            _ => anyhow::bail!("Choose a writable parameter or motion"),
        }
    }
}

#[derive(Clone)]
struct CurveTarget {
    call: String,
    base: f32,
    weight: f32,
}

/// Values coming from other inputs stay on their own curves. Undo their
/// contribution to the displayed pose before writing the active input.
#[derive(Clone)]
struct BoneDriver {
    curve: Option<CurveTarget>,
    contribution: f32,
}

impl BoneDriver {
    /// Resolve in evaluation order. An editable curve takes the place of
    /// the ordinary channel as the write target. Later offsets still apply.
    fn resolve<'a>(
        channel: BoneChannel,
        sources: impl Iterator<Item = &'a Application>,
        view: &ParameterTimeline,
        program: &FunctionProgram,
        samples: &std::collections::HashMap<String, (f32, f32, f32)>,
    ) -> Result<Self> {
        let mut curve = None;
        let mut contribution = channel.neutral();
        let mut initial = None;
        for app in sources {
            let row = view.properties.iter().find(|r| r.application == app.id);
            if row.is_none() {
                ensure!(
                    view.other_bone_curves.contains(&app.id),
                    "Open the source of this bone channel"
                );
            }
            let Some(&(before, value, weight)) = samples.get(&app.id) else {
                ensure!(row.is_none(), "Inactive bone driver");
                continue;
            };
            // An override starts from the ordinary pose, even if another
            // curve on this channel was evaluated earlier.
            let base = *initial.get_or_insert(before);
            let replace = program
                .character_mix(&app.output_id)
                .unwrap_or(MixMode::Override)
                .for_delta(Contribution::bone(channel))
                == MixMode::Override;
            if let Some(row) = row {
                ensure!(row.local, "Open the shared curve");
                ensure!(
                    curve.is_none(),
                    "Choose one bone driver in the Function Editor"
                );
                let base = if replace { base } else { before };
                ensure!(
                    weight > 0. && channel.contribution(base, 1.).is_some(),
                    "Bone driver has zero influence"
                );
                curve = Some(CurveTarget {
                    call: row.call.clone(),
                    base,
                    weight,
                });
                contribution = channel.neutral();
            } else if weight > 0. {
                if replace {
                    ensure!(
                        curve.is_none(),
                        "A later driver overrides this bone channel"
                    );
                    contribution = channel.neutral();
                }
                contribution = channel.compose_weighted(contribution, value, weight);
            }
        }
        ensure!(
            channel.contribution(contribution, 1.).is_some(),
            "Bone driver has zero influence"
        );
        Ok(Self {
            curve,
            contribution,
        })
    }
}

/// A handle can change two coordinates. Each writes either a local curve
/// on the current axis or the corresponding component of the ordinary pose.
pub(crate) struct ParameterBoneEdit {
    pub axis: String,
    cursor: f32,
    channels: &'static [BoneChannel],
    drivers: [Option<BoneDriver>; 2],
    shapes: Vec<(Vec<BoneChannel>, CanvasSample)>,
    pub serial: Option<Uuid>,
    mask: [bool; 2],
}

impl ParameterBoneEdit {
    pub(crate) fn layout_previews(&self) -> impl Iterator<Item = String> + '_ {
        self.shapes
            .iter()
            .filter(|(fields, _)| {
                self.channels
                    .iter()
                    .enumerate()
                    .any(|(i, c)| self.mask[i] && fields.contains(c))
            })
            .filter_map(|(_, sample)| sample.layout_preview())
    }

    pub fn take_serial(&mut self) -> Option<Uuid> {
        self.mask = [false; 2];
        self.serial.take()
    }
}

/// Resolve the grid and all scalar contributions once for the whole gizmo.
pub(crate) struct ParameterBoneSources {
    axis: String,
    cursor: f32,
    shapes: Vec<(Vec<BoneChannel>, Result<CanvasSample>)>,
    object: String,
    shared: Vec<BoneChannel>,
    drivers: Vec<(BoneChannel, Result<BoneDriver>)>,
}

impl ParameterBoneSources {
    fn driver(&self, channel: BoneChannel) -> Option<&Result<BoneDriver>> {
        self.drivers
            .iter()
            .find(|(c, _)| *c == channel)
            .map(|(_, driver)| driver)
    }

    pub fn check(&self, channels: &[BoneChannel]) -> Result<()> {
        ensure!(!channels.is_empty(), "Edit bone length in Setup");
        for &channel in channels {
            if let Some(driver) = self.driver(channel)
                && driver.as_ref().map_err(|e| anyhow!("{e}"))?.curve.is_some()
            {
                continue;
            }
            ensure!(
                !self.shared.contains(&channel),
                "Review the shared output or sample the property separately"
            );
            if let Some((_, shape)) = self
                .shapes
                .iter()
                .find(|(fields, _)| fields.contains(&channel))
            {
                shape.as_ref().map_err(|e| anyhow!("{e}"))?;
            }
        }
        Ok(())
    }

    pub fn into_edit(
        self,
        channels: &'static [BoneChannel],
        scope: &crate::PropertyScope,
    ) -> Result<Option<ParameterBoneEdit>> {
        self.check(channels)?;
        let drivers: [Option<BoneDriver>; 2] =
            std::array::from_fn(|i| self.driver(*channels.get(i)?)?.as_ref().ok().cloned());
        let mut needed = channels
            .iter()
            .copied()
            .zip(&drivers)
            .filter(|(_, d)| d.as_ref().is_none_or(|d| d.curve.is_none()))
            .map(|(c, _)| c)
            .collect::<Vec<_>>();
        let mut shapes = Vec::new();
        for (fields, shape) in self.shapes {
            if needed.iter().any(|c| fields.contains(c)) {
                needed.retain(|c| !fields.contains(c));
                shapes.push((fields, shape?));
            }
        }
        if !needed.is_empty() {
            let properties = needed
                .iter()
                .map(|&channel| PropertyKey::Bone {
                    bone: self.object.clone(),
                    channel,
                })
                .collect();
            shapes.push((
                needed,
                CanvasSample::Properties {
                    axis: self.axis.clone(),
                    value: self.cursor,
                    properties,
                },
            ));
        }
        // Reuse the ordinary property preview when every channel already
        // addresses its own exact cell. X and Y may be in different tables.
        if drivers.iter().all(Option::is_none)
            && shapes.iter().all(|(_, shape)| match shape {
                CanvasSample::Stored { .. } => true,
                CanvasSample::Cell(cell) => scope.groups().iter().any(|g| {
                    g.binding == cell.row().binding
                        && g.samples
                            .as_ref()
                            .is_some_and(|s| cell.coordinates().iter().map(|c| &c.sample).eq(s))
                }),
                _ => false,
            })
        {
            return Ok(None);
        }
        Ok(Some(ParameterBoneEdit {
            axis: self.axis,
            cursor: self.cursor,
            channels,
            drivers,
            shapes,
            serial: None,
            mask: [false; 2],
        }))
    }
}

impl Document {
    pub(crate) fn parameter_bone_sources(
        &self,
        object: &ObjectRef,
        view: &ParameterTimeline,
        scope: &crate::PropertyScope,
    ) -> Result<ParameterBoneSources> {
        ensure!(!view.linked_preview, "Switch to Edit Shape");
        self.ensure_editable(std::slice::from_ref(object))?;
        let model = self.committed_model();
        let apps = model
            .function_applications(CHARACTER_INSTANCE)
            .filter_map(|app| {
                let (bone, channel) = app.bone_channel()?;
                (bone == object.id).then_some((channel, app))
            })
            .collect::<Vec<_>>();
        let mut drivers = Vec::with_capacity(apps.len());
        if !apps.is_empty() {
            let program = model
                .function_program()
                .ok_or_else(|| anyhow!("Missing bone sources"))?;
            let (values, controls) = self.authoring_parameters(&model)?;
            let mut samples = std::collections::HashMap::new();
            zipzi_core::evaluation::sample_preview_bone_base(
                &*model,
                |id| values.get(id).copied(),
                controls.as_deref(),
                self.session.preview.character_exclusions(),
                Some(&mut |id, before, value, weight, _| {
                    if apps.iter().any(|(_, app)| app.id == id) {
                        samples.insert(id.to_owned(), (before, value, weight));
                    }
                }),
            )?;
            for channel in BoneChannel::ALL {
                let mut sources = apps.iter().filter(|(c, _)| *c == channel).peekable();
                if sources.peek().is_none() {
                    continue;
                }
                let target = BoneDriver::resolve(
                    channel,
                    sources.map(|(_, app)| *app),
                    view,
                    program,
                    &samples,
                );
                drivers.push((channel, target));
            }
        }
        let mut shared = vec![];
        let mut shapes = vec![];
        for group in scope.groups() {
            let fields = BoneChannel::ALL
                .into_iter()
                .filter(|ch| {
                    if !group.fields.iter().any(|f| f == ch.port()) {
                        return false;
                    }
                    if group.shared.iter().any(|f| f == ch.port()) {
                        shared.push(*ch);
                    }
                    true
                })
                .collect();
            shapes.push((fields, self.canvas_group(view, group)));
        }
        Ok(ParameterBoneSources {
            axis: view.context.axis.id.clone(),
            cursor: view.cursor,
            object: object.id.clone(),
            shapes,
            shared,
            drivers,
        })
    }

    pub(crate) fn owns_parameter_bone(&self, serial: Uuid) -> bool {
        self.gesture()
            .is_some_and(|p| p.kind == Gesture::ParameterBone(serial))
    }

    pub(crate) fn preview_parameter_bone(
        &mut self,
        object: &ObjectRef,
        target: &mut ParameterBoneEdit,
        values: [Option<f64>; 2],
    ) -> Result<()> {
        let mask = values.map(|v| v.is_some());
        let mut keys = vec![];
        let mut pose = vec![];
        for (i, &channel) in target.channels.iter().enumerate() {
            let Some(value) = values[i] else { continue };
            let Some(driver) = &target.drivers[i] else {
                pose.push((channel, value));
                continue;
            };
            let value = channel
                .contribution(driver.contribution, value as f32)
                .ok_or_else(|| anyhow!("Invalid bone scale"))?;
            if let Some(curve) = &driver.curve {
                let scaled = channel
                    .contribution(curve.base, value)
                    .ok_or_else(|| anyhow!("Invalid bone scale"))?;
                keys.push(FunctionEdit::ScalarKey {
                    owner: CHARACTER_INSTANCE.into(),
                    call: curve.call.clone(),
                    axis: target.axis.clone(),
                    unit: channel.unit(),
                    coordinate: target.cursor,
                    value: channel.neutral() + (scaled - channel.neutral()) / curve.weight,
                });
            } else {
                pose.push((channel, f64::from(value)));
            }
        }
        if target.serial.is_none() {
            self.ensure_authoring_idle()?;
            let serial = Uuid::new_v4();
            self.active_candidate = Some(ActiveCandidate::Edit(PendingEdit {
                kind: Gesture::ParameterBone(serial),
                original: PendingOriginal::Driver(
                    object.id.clone(),
                    self.session.document().content_id(),
                ),
                edit: self.session.begin_draft("Pose bone", None)?.interactive()?,
                preview: PreviewState::with_rig_pose(),
                changed: Default::default(),
                topology_changed: false,
                draw_groups_changed: false,
                property_write: None,
            }));
            target.serial = Some(serial);
        }
        ensure!(
            self.owns_parameter_bone(target.serial.unwrap()),
            "Bone gesture changed"
        );
        let pending = self
            .active_candidate
            .as_mut()
            .and_then(ActiveCandidate::gesture_mut)
            .unwrap();
        let before = pending.edit.read_snapshot()?.snapshot;
        let initialize = mask != target.mask;
        let write = |commands: &mut Commands<'_>| -> Result<()> {
            if !pose.is_empty() {
                if initialize {
                    for (fields, shape) in &target.shapes {
                        if !shape.missing()
                            || !pose.iter().any(|(channel, _)| fields.contains(channel))
                        {
                            continue;
                        }
                        if let CanvasSample::Properties {
                            axis,
                            value,
                            properties,
                        } = shape
                        {
                            let properties = properties
                                .iter()
                                .filter(|key| {
                                    matches!(
                                        key,
                                        PropertyKey::Bone { channel, .. }
                                            if pose.iter().any(|(c, _)| c == channel)
                                    )
                                })
                                .cloned()
                                .collect();
                            CanvasSample::Properties {
                                axis: axis.clone(),
                                value: *value,
                                properties,
                            }
                            .apply(commands)?;
                        } else {
                            shape.apply(commands)?;
                        }
                    }
                }
                let sampled;
                let model = if initialize {
                    sampled = commands.read_document()?;
                    &sampled
                } else {
                    before.document()
                };
                for (channel, value) in pose {
                    let (_, shape) = target
                        .shapes
                        .iter()
                        .find(|(fields, _)| fields.contains(&channel))
                        .ok_or_else(|| anyhow!("Missing pose target"))?;
                    let slot = shape.ordinary_slot(model)?;
                    let key = PropertyKey::Bone {
                        bone: object.id.clone(),
                        channel,
                    };
                    let binding = model
                        .binding_for_property(&key)
                        .ok_or_else(|| anyhow!("Missing bone property sample"))?;
                    if let CanvasSample::Cell(cell) = shape {
                        ensure!(
                            binding.id == cell.row().binding,
                            "Selected property belongs to another table"
                        );
                    }
                    let samples = zipzi_core::function::GridLayout::new(&binding.axes)
                        .sample_ids(slot)
                        .ok_or_else(|| anyhow!("Missing bone sample"))?;
                    let mut local = zipzi_core::skeleton::BoneLocal::default();
                    match channel {
                        BoneChannel::X => local.x = value,
                        BoneChannel::Y => local.y = value,
                        _ => channel.set(&mut local, value as f32),
                    };
                    commands.set_scene_keyform(
                        &binding.id,
                        zipzi_core::SceneKeyform::Property {
                            samples,
                            key,
                            value: zipzi_core::ShapeValue::bone(channel, local),
                        },
                    )?;
                }
            }
            if !keys.is_empty() {
                commands.edit_function_batch(keys)?;
            }
            Ok(())
        };
        // Returning just one coordinate to its starting value must drop its new key.
        if initialize {
            pending.edit.preview_properties_from_baseline(
                write,
                &mut pending.preview,
                self.session.preview_values().clone(),
            )?;
        } else {
            pending.edit.apply(write)?;
        }
        target.mask = mask;
        pending.changed.take();
        let after = pending.edit.read_snapshot()?;
        self.invalidate_projection(false);
        if !initialize {
            self.update_object_index(before.content_id(), &after, |_, _| true);
        }
        Ok(())
    }
}
