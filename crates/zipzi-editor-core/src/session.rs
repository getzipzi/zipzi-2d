use crate::{
    CanvasFrame, CanvasScene, Document, EditorCommand, OverlaySnapshot, SceneSnapshot, ViewportId,
    ViewportMetrics, ViewportState,
};
use anyhow::{Result, ensure};
use std::{collections::HashMap, sync::Arc};

use crate::editing_context::{AnimationContext, ModelingContext};

pub struct DocumentSession {
    pub(crate) modeling: ModelingContext,
    pub(crate) animation: AnimationContext,
    pub(crate) document: Document,
    pub(crate) views: HashMap<ViewportId, ViewportState>,
    manual_view: Option<(String, u32, u32, ViewportState)>,
    pub scene_revision: u64,
    /// Earliest scene in the current run of parameter-only pose changes.
    pub(crate) parameter_preview_floor: Option<u64>,
    cache: Option<SceneSnapshot>,
    geometry: Option<Arc<CanvasScene>>,
    previous_geometry: Option<Arc<CanvasScene>>,
    appearance_geometry: Option<Arc<CanvasScene>>,
    pub evaluations: u64,
}
impl DocumentSession {
    pub fn from_document(document: Document) -> Self {
        Self {
            animation: AnimationContext {
                selection_tool: crate::ToolId::Select,
                selection_target: Default::default(),
                playback: crate::AnimationSession::new(&document),
                timeline: Default::default(),
            },
            modeling: Default::default(),
            document,
            views: HashMap::new(),
            manual_view: None,
            scene_revision: 1,
            parameter_preview_floor: None,
            cache: None,
            geometry: None,
            previous_geometry: None,
            appearance_geometry: None,
            evaluations: 0,
        }
    }
    pub fn document(&self) -> &Document {
        &self.document
    }
    pub(crate) fn reconcile_animation(&mut self) {
        if self
            .animation
            .timeline
            .edit
            .as_ref()
            .is_some_and(|edit| edit.base_version.revision != self.document.model_generation())
        {
            self.cancel_timeline_edit();
        }
        if let Some(selection) = self.document.take_pasted_animation_selection() {
            self.animation.playback.selection = selection;
        }
        self.animation.playback.reconcile(&self.document);
        self.animation.timeline.reconcile(
            &self.document,
            self.animation
                .playback
                .motion
                .as_ref()
                .map(|motion| motion.clip_id.as_str()),
        );
    }
    pub fn evaluated_frame(&self) -> Option<Arc<zipzi_core::DrawableFrame>> {
        self.cache
            .as_ref()
            .map(|scene| scene.viewport_frame.clone())
    }
    pub(crate) fn fit_default_view(
        &mut self,
        viewport: ViewportId,
        metrics: ViewportMetrics,
    ) -> Result<()> {
        self.modeling.tools.bind_manual_viewport(viewport);
        if self.modeling.tools.manual_uv_plane(viewport) {
            let target = self.modeling.tools.manual_target().unwrap();
            let identity = (
                target.texture.cache_key.clone(),
                target.texture.width,
                target.texture.height,
            );
            if self.manual_view.as_ref().is_none_or(|v| {
                (v.0.as_str(), v.1, v.2) != (identity.0.as_str(), identity.1, identity.2)
            }) {
                self.manual_view =
                    Some((identity.0, identity.1, identity.2, ViewportState::default()));
            }
        }
        if self.view_state_mut(viewport).default_fit {
            self.fit_view(viewport, metrics)?;
        }
        Ok(())
    }
    pub(crate) fn fit_view(
        &mut self,
        viewport: ViewportId,
        metrics: ViewportMetrics,
    ) -> Result<()> {
        if !metrics.visible() || self.modeling.tools.dragging() {
            return Ok(());
        }
        // Resolve the current scene before fitting, including the first preview
        // and scenes invalidated by an edit. Never fit stale cached geometry.
        let bounds = if self.modeling.tools.manual_uv_plane(viewport) {
            let t = self.modeling.tools.manual_target().unwrap();
            Some([0., 0., t.texture.width as f32, t.texture.height as f32])
        } else {
            self.scene()?.1.content_bounds()
        };
        self.view_state_mut(viewport).fit(bounds, metrics);
        Ok(())
    }
    pub(crate) fn view_state(&self, viewport: ViewportId) -> ViewportState {
        let state = self.views[&viewport];
        if self.modeling.tools.manual_uv_plane(viewport) {
            return ViewportState {
                display: state.display,
                isolation_display: state.isolation_display,
                ..self
                    .manual_view
                    .as_ref()
                    .map_or_else(ViewportState::default, |view| view.3)
            };
        }
        state
    }
    pub(crate) fn view_state_mut(&mut self, viewport: ViewportId) -> &mut ViewportState {
        if self.modeling.tools.manual_uv_plane(viewport) {
            if self.manual_view.is_none() {
                let t = self.modeling.tools.manual_target().unwrap();
                self.manual_view = Some((
                    t.texture.cache_key.clone(),
                    t.texture.width,
                    t.texture.height,
                    ViewportState::default(),
                ));
            }
            return &mut self.manual_view.as_mut().unwrap().3;
        }
        self.views.entry(viewport).or_default()
    }
    pub fn active_tool(&self) -> crate::ToolId {
        self.modeling.tools.active
    }
    pub(crate) fn invalidate_scene(&mut self) {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.invalidate_scene");
        self.scene_revision += 1;
        self.parameter_preview_floor = None;
        self.cache = None;
        self.previous_geometry = self
            .geometry
            .take()
            .or_else(|| self.previous_geometry.take());
        self.appearance_geometry = None;
        self.modeling.tools.reconcile(&mut self.document);
    }
    pub(crate) fn invalidate_scene_appearance(&mut self) {
        let reusable = self
            .geometry
            .clone()
            .or_else(|| self.appearance_geometry.take());
        self.invalidate_scene();
        self.appearance_geometry = reusable;
    }
    pub fn cancel_gesture(&mut self) {
        if self.modeling.tools.cancel(&mut self.document) {
            self.invalidate_scene();
        }
    }
    pub(crate) fn exit_manual_mesh(&mut self) {
        if self.modeling.tools.manual_active() {
            self.modeling.tools.exit_manual(&mut self.document);
            self.manual_view = None;
            self.invalidate_scene();
        }
    }
    fn switch_manual_mesh(&mut self, mesh: &crate::ObjectRef) -> Result<()> {
        let tools = &mut self.modeling.tools;
        ensure!(!tools.dragging(), "Finish the current mesh edit first");
        if self.document.context().selections.as_slice() == std::slice::from_ref(mesh)
            && tools.manual_target().is_some_and(|t| &t.object == mesh)
        {
            return Ok(());
        }
        // Resolve the new source before releasing the old target or its point selection.
        let target = self.document.manual_mesh_target_for(mesh)?;
        let tool = tools.manual_tool().unwrap();
        let viewport = tools.manual_viewport();
        let source_view = tools.manual_source_view();
        tools.enter_manual(&mut self.document, vec![target]);
        tools.set_manual_tool(tool, &mut self.document);
        if let Some(viewport) = viewport {
            tools.bind_manual_viewport(viewport);
        }
        if source_view {
            tools.toggle_manual_source_view();
        }
        self.manual_view = None;
        self.invalidate_scene();
        Ok(())
    }
    pub fn execute(&mut self, command: EditorCommand) -> Result<()> {
        self.execute_with_parameter_revision(command, None)
    }

    pub(crate) fn execute_parameter_preview_at(
        &mut self,
        values: Vec<(String, f32)>,
        model_revision: u64,
    ) -> Result<()> {
        self.execute_with_parameter_revision(
            EditorCommand::SetPreviewParameters { values },
            Some(model_revision),
        )
    }

    fn execute_with_parameter_revision(
        &mut self,
        command: EditorCommand,
        parameter_revision: Option<u64>,
    ) -> Result<()> {
        // Reject invalid property writes before releasing any current owner.
        // Keep the checked candidate through owner cancellation and publication.
        let mut command = command;
        if let EditorCommand::SetObjectProperty { object, field, .. } = &mut command
            && field == "draw_order"
        {
            *object = self.document.draw_order_owner(object);
        }
        let mut prepared_properties = None;
        match &command {
            EditorCommand::EditRig {
                expected_revision, ..
            }
            | EditorCommand::SetBoneSetup {
                expected_revision, ..
            }
            | EditorCommand::SetSetupSkins {
                expected_revision, ..
            } => {
                anyhow::ensure!(
                    self.document.model_generation() == *expected_revision,
                    "Skeleton changed"
                );
            }
            EditorCommand::ReplacePhysics {
                asset,
                expected_revision,
            } => {
                self.document
                    .validate_physics_edit(asset, *expected_revision)?;
            }
            EditorCommand::SetObjectProperties { object, patch } => {
                prepared_properties = Some((
                    patch.clone(),
                    self.document.prepare_object_properties(object, patch)?,
                ));
            }
            EditorCommand::SetObjectProperty {
                object,
                field,
                value,
            } => {
                let patch = self.document.object_property_patch(object, field, value)?;
                let prepared = self.document.prepare_object_properties(object, &patch)?;
                prepared_properties = Some((patch, prepared));
            }
            _ => {}
        }
        if self.modeling.tools.active == crate::ToolId::BoneWeights
            && !self.modeling.tools.dragging()
            && let EditorCommand::SelectObjects(objects)
            | EditorCommand::SelectCanvasObjects(objects) = &command
            && let [bone] = objects.as_slice()
            && bone.kind == crate::ObjectKind::Bone
            && self.modeling.tools.pick_weight_bone(
                &self.document,
                &bone.id,
                matches!(&command, EditorCommand::SelectObjects(_)),
            )
        {
            return Ok(());
        }
        if self.modeling.tools.manual_active()
            && let EditorCommand::SelectObjects(objects)
            | EditorCommand::SelectCanvasObjects(objects) = &command
            && let [mesh] = objects.as_slice()
            && mesh.kind == crate::ObjectKind::Mesh
        {
            return self.switch_manual_mesh(mesh);
        }
        use crate::editor::CommandEffect as E;
        let policy = command.policy();
        let effect = policy.effect;
        // Commands that leave Mesh Edit settle it before adopting another input.
        if !policy.preserves_manual_mesh {
            self.exit_manual_mesh();
        }
        if self.document.has_inspector_edit() && !matches!(effect, E::Finish | E::Cancel) {
            self.document.cancel_edit();
            self.animation.playback.property_preview_changed();
            self.invalidate_scene();
            if effect == E::History {
                return Ok(());
            }
        }
        if self.animation.timeline.edit.is_some() {
            match effect {
                E::History | E::Cancel => {
                    self.cancel_timeline_edit();
                    return Ok(());
                }
                E::Finish => self.finish_timeline_edit()?,
                _ => self.cancel_timeline_edit(),
            }
        }
        if effect == E::Finish && self.modeling.tools.manual_active() {
            if self.modeling.tools.settle_manual(&mut self.document)? {
                self.invalidate_scene();
            }
        } else if !policy.preserves_idle_gesture || self.modeling.tools.dragging() {
            // An idle brush mode switch reuses the current pointer for immediate cursor feedback.
            self.cancel_gesture();
        }
        if effect == E::Tool {
            return self.execute_modeling_tool(command);
        }

        let had_pending = self.document.has_pending_edit();
        let had_property = self.document.has_inspector_edit();
        let visibility_only = effect == E::Visibility;
        let presentation_only = match effect {
            E::AppearancePreview => true,
            E::Property {
                reusable_geometry, ..
            } => reusable_geometry,
            E::Finish | E::Cancel => self.document.previews_mesh_render_properties(),
            _ => visibility_only && !had_pending,
        };
        let reusable = if presentation_only {
            self.geometry
                .clone()
                .or_else(|| self.appearance_geometry.clone())
        } else {
            None
        };
        let display_only = match effect {
            E::Finish | E::Cancel => self.document.previews_display_color(),
            E::Property { display_color, .. } => !had_pending && display_color,
            _ => false,
        };
        let evaluation_before = self.document.evaluation_revision();
        let history_model = (effect == E::History).then(|| self.document.model());
        let preview_before = self.document.preview_revision();
        let parameter_floor = self.parameter_preview_floor;
        let model_generation = self.document.model_generation();
        let selection = effect == E::Selection;
        let is_lock = effect == E::Locks;
        let parameter_preview = effect == E::ParameterPreview;
        let is_preview = matches!(effect, E::ParameterPreview | E::PosePreview);
        let invalidate = !matches!(effect, E::Selection | E::Context | E::Finish) || had_pending;
        let mut lock_history = false;
        let result = match command {
            EditorCommand::CreateParameter(draft) => {
                self.document.create_parameter(draft).map(|_| ())
            }
            EditorCommand::CreateParameterChecked {
                draft,
                expected_version,
            } => {
                self.document.check_parameter_version(expected_version)?;
                self.document.create_parameter(draft).map(|_| ())
            }
            EditorCommand::UpdateParameter {
                id,
                draft,
                expected_version,
            } => self.document.update_parameter(&id, draft, expected_version),
            EditorCommand::DeleteParameter {
                id,
                expected_version,
            } => self.document.delete_parameter(&id, expected_version),
            EditorCommand::CreateParameterGroup {
                draft,
                expected_version,
            } => self
                .document
                .create_parameter_group(draft, expected_version)
                .map(|_| ()),
            EditorCommand::UpdateParameterGroup {
                id,
                draft,
                expected_version,
            } => self
                .document
                .update_parameter_group(&id, draft, expected_version),
            EditorCommand::DeleteParameterGroup {
                id,
                expected_version,
            } => self.document.delete_parameter_group(&id, expected_version),
            EditorCommand::ToggleWeightBinding | EditorCommand::StartWeightIslandBinding => {
                ensure!(
                    self.modeling.tools.active == crate::ToolId::BoneWeights,
                    "Select the weight tool"
                );
                let Some(pick) = &self.modeling.tools.bone_weights.binding else {
                    return self.modeling.tools.start_binding(
                        &self.document,
                        matches!(command, EditorCommand::StartWeightIslandBinding),
                    );
                };
                if pick.chosen.is_empty() {
                    self.modeling.tools.bone_weights.binding = None;
                    return Ok(());
                }
                let bones = pick.chosen.clone();
                let edit = match &pick.island_seeds {
                    Some(seeds) => {
                        crate::document::WeightBindingEdit::Islands(seeds.clone(), bones)
                    }
                    None => crate::document::WeightBindingEdit::Bind(bones),
                };
                let scene = self.scene()?.1;
                self.document.edit_weight_bindings(&scene, edit, &[])?;
                self.modeling.tools.bone_weights.binding = None;
                Ok(())
            }
            EditorCommand::UpdateWeightBindings
            | EditorCommand::AutoBoneWeights
            | EditorCommand::PruneBoneWeights { .. } => {
                ensure!(
                    self.modeling.tools.active == crate::ToolId::BoneWeights
                        && self.modeling.tools.bone_weights.binding.is_none(),
                    "Finish choosing bones first"
                );
                let edit = match command {
                    EditorCommand::UpdateWeightBindings => {
                        crate::document::WeightBindingEdit::Update
                    }
                    EditorCommand::PruneBoneWeights {
                        max_influences,
                        threshold,
                    } => crate::document::WeightBindingEdit::Prune(max_influences, threshold),
                    _ => crate::document::WeightBindingEdit::Auto,
                };
                let scene = self.scene()?.1;
                self.document
                    .edit_weight_bindings(&scene, edit, &self.modeling.tools.components)
            }
            EditorCommand::GenerateMeshGrid {
                object,
                options,
                expected_revision,
            } => {
                let result = self
                    .document
                    .generate_mesh_grid(&object, options, expected_revision);
                if result.is_ok() {
                    self.modeling.tools.clear_selection();
                }
                result
            }
            EditorCommand::ApplyMeshGeneration(preview) => {
                let manual = preview.is_manual();
                let result = self.document.apply_mesh_generation(&preview);
                if result.is_ok() {
                    if manual {
                        self.modeling
                            .tools
                            .after_manual_generation(&self.document)?;
                    } else {
                        self.modeling.tools.clear_selection();
                    }
                }
                result
            }
            EditorCommand::SetMeshConstraint {
                target,
                endpoints: [a, b],
                constrained,
            } => {
                anyhow::ensure!(
                    self.modeling.tools.manual_editable()
                        && self
                            .modeling
                            .tools
                            .manual_targets()
                            .iter()
                            .any(|current| current.object == target.object),
                    "Mesh Edit target changed"
                );
                self.document.apply_manual_mesh_once(
                    &target,
                    if constrained {
                        zipzi_contract::authoring::ManualMeshOperation::ConstrainEdge { a, b }
                    } else {
                        zipzi_contract::authoring::ManualMeshOperation::ReleaseConstraint { a, b }
                    },
                )?;
                self.modeling.tools.refresh_manual_source(&self.document)
            }
            EditorCommand::SelectObjects(objects) => self.document.select_objects(objects),
            EditorCommand::SelectCanvasObjects(objects) => {
                self.document.select_canvas_objects(objects)
            }
            EditorCommand::SetObjectsLocked { objects, locked } => {
                self.document.set_objects_locked(&objects, locked)
            }
            EditorCommand::AdjustDeformer { object, adjustment } => {
                self.document.adjust_deformer(&object, adjustment)
            }
            EditorCommand::AdjustWarp { target, adjustment } => {
                anyhow::ensure!(
                    self.modeling
                        .tools
                        .warp_transform_destination(&self.document, &target.object, target.viewport)
                        .as_ref()
                        == Some(&target),
                    "Warp transform target changed"
                );
                self.document.adjust_warp(&target, adjustment)
            }
            EditorCommand::WarpShape { target, action } => {
                anyhow::ensure!(
                    self.modeling
                        .tools
                        .warp_transform_destination(&self.document, &target.object, target.viewport)
                        .as_ref()
                        == Some(&target),
                    "Warp shaping target changed"
                );
                self.document.shape_warp(&target.object, action)
            }
            EditorCommand::DeformerOriginal { target, action } => {
                self.document.apply_deformer_original(&target, action)?;
                if matches!(action, zipzi_core::DeformerOriginalAction::Restore { .. }) {
                    self.modeling.tools.clear_selection();
                    self.modeling.tools.warp.frames.clear();
                }
                Ok(())
            }
            EditorCommand::SetObjectProperty {
                object,
                field,
                value,
            } => {
                let _ = (field, value);
                let (patch, prepared) = prepared_properties
                    .take()
                    .expect("property candidate prepared");
                self.document
                    .set_prepared_properties(&object, &patch, prepared)
            }
            EditorCommand::SetObjectProperties { object, patch } => {
                let (_, prepared) = prepared_properties
                    .take()
                    .expect("property candidate prepared");
                self.document
                    .set_prepared_properties(&object, &patch, prepared)
            }
            EditorCommand::EditRig {
                edit,
                expected_revision,
            } => self
                .document
                .edit_skeleton(expected_revision, "Edit rig", |cmd| cmd.edit_rig(edit)),
            EditorCommand::SetBoneSetup {
                bone,
                expected_revision,
            } => self
                .document
                .edit_skeleton(expected_revision, "Edit bone setup", |c| {
                    c.set_bone_definition(bone)
                }),
            EditorCommand::SetSetupSkins {
                skins,
                expected_revision,
            } => self
                .document
                .edit_skeleton(expected_revision, "Change setup skins", |c| {
                    c.set_setup_skins(skins)
                }),
            EditorCommand::ReplacePhysics {
                asset,
                expected_revision,
            } => self.document.replace_physics(asset, expected_revision),
            EditorCommand::Select(id) => self.document.select(&id),
            EditorCommand::SelectObject(r) => {
                let glue = r.kind == crate::ObjectKind::Glue;
                self.document.select_object(r)?;
                if glue {
                    self.modeling
                        .tools
                        .set_tool(crate::ToolId::Glue, &mut self.document);
                }
                Ok(())
            }
            EditorCommand::FocusParameter(id) => self.document.focus_parameter(&id),
            EditorCommand::OpenBinding(r) => self.document.open_binding(r),
            EditorCommand::Navigate(r) => {
                let glue = r.kind == crate::ObjectKind::Glue;
                self.document.navigate(r)?;
                if glue {
                    self.modeling
                        .tools
                        .set_tool(crate::ToolId::Glue, &mut self.document);
                }
                Ok(())
            }
            EditorCommand::NavigateBack => self.document.navigate_back(),
            EditorCommand::PreviewKeyform { binding, point } => {
                self.document.preview_keyform(&binding, point)
            }
            EditorCommand::PreviewName(name) => self.document.preview_name(&name),
            EditorCommand::PreviewOpacity(v) => self.document.preview_opacity(v),
            EditorCommand::SetPreviewParameter {
                parameter_id,
                value,
            } => self.document.set_preview_parameter(&parameter_id, value),
            EditorCommand::SetPreviewParameters { values } => self
                .document
                .set_preview_parameters_at(&values, parameter_revision),
            EditorCommand::EditSelectedParameterKeyforms {
                parameter_id,
                action,
            } => self
                .document
                .edit_selected_parameter_keyforms(&parameter_id, action)
                .map(|_| ()),
            EditorCommand::ToggleParameterLink { parameter_id } => self
                .document
                .toggle_parameter_link(&parameter_id)
                .map(|_| ()),
            EditorCommand::SetObjectVisible { object, visible } => {
                self.document.set_object_visible(&object, visible)
            }
            EditorCommand::SetObjectsVisible { objects, visible } => {
                self.document.set_objects_visible(&objects, visible)
            }
            EditorCommand::FinishEdit => self.document.finish_edit(),
            EditorCommand::CancelEdit => {
                self.document.cancel_edit();
                Ok(())
            }
            EditorCommand::Undo | EditorCommand::Redo => self
                .document
                .apply_history(matches!(command, EditorCommand::Redo))
                .map(|only_locks| lock_history = only_locks),
            EditorCommand::SetTool(_)
            | EditorCommand::SetBrushSelectionSettings(_)
            | EditorCommand::SetBoneBrushSettings(_)
            | EditorCommand::SetWeightBone(_)
            | EditorCommand::SetBoneWeightMode(_)
            | EditorCommand::SetGlueBrushSettings(_)
            | EditorCommand::SetGlueBrushMode(_)
            | EditorCommand::SetBrushMode(_)
            | EditorCommand::SetBrushSelectionSize(_)
            | EditorCommand::ToggleDeformers
            | EditorCommand::ToggleAncestorDeformers
            | EditorCommand::ToggleOriginalPoints
            | EditorCommand::ToggleWarpWhole
            | EditorCommand::ToggleDeformerGrid => {
                unreachable!("tool command was routed separately")
            }
        };
        // A gesture can finish back at its baseline without a new model revision.
        // Retire outstanding inspector frames even for a generic FinishEdit.
        if had_property
            && !display_only
            && matches!(effect, E::Finish | E::Cancel)
            && !self.document.has_inspector_edit()
        {
            self.animation.playback.property_preview_changed();
        }
        if selection && self.modeling.tools.original_points {
            self.invalidate_scene();
        }
        if selection || is_lock {
            self.modeling.tools.clear_selection();
        }
        if let Some(before) = history_model {
            let after = self.document.model();
            self.modeling
                .tools
                .retain_history_selection(&self.document, &before, &after);
        }
        self.modeling.tools.reconcile(&mut self.document);
        if invalidate
            && !display_only
            && (!(is_lock || lock_history)
                || had_pending
                || self.document.evaluation_revision() != evaluation_before)
            && (!is_preview || had_pending || self.document.preview_revision() != preview_before)
        {
            self.invalidate_scene();
            if parameter_preview
                && result.is_ok()
                && !had_pending
                && !had_property
                && self.document.model_generation() == model_generation
            {
                // A newer pose must not starve an already completed pose from
                // this same preview run. Other scene invalidations end the run.
                self.parameter_preview_floor = Some(parameter_floor.unwrap_or(self.scene_revision));
            }
            if result.is_ok()
                && (!visibility_only || self.document.evaluation_revision() == evaluation_before)
            {
                self.appearance_geometry = reusable;
            }
        }
        self.reconcile_animation();
        result
    }
    fn execute_modeling_tool(&mut self, command: EditorCommand) -> Result<()> {
        match command {
            EditorCommand::SetTool(tool) => {
                self.modeling.tools.set_tool(tool, &mut self.document);
                Ok(())
            }
            EditorCommand::SetBrushSelectionSettings(settings) => {
                self.modeling.tools.brush_tools.presets.selection = settings.validate()?;
                Ok(())
            }
            EditorCommand::SetBoneBrushSettings(settings) => {
                self.modeling.tools.brush_tools.presets.bone = settings.validate()?;
                Ok(())
            }
            EditorCommand::SetWeightBone(id) => {
                ensure!(
                    self.modeling
                        .tools
                        .pick_weight_bone(&self.document, &id, false),
                    "Choose a bone bound to this mesh"
                );
                Ok(())
            }
            EditorCommand::SetBoneWeightMode(mode) => {
                self.modeling.tools.bone_weights.mode = mode;
                Ok(())
            }
            EditorCommand::SetGlueBrushSettings(settings) => {
                self.modeling.tools.brush_tools.presets.glue = settings.validate()?;
                Ok(())
            }
            EditorCommand::SetGlueBrushMode(mode) => {
                self.modeling.tools.brush_tools.glue_mode = mode;
                Ok(())
            }
            EditorCommand::SetBrushMode(mode) => {
                if self.modeling.tools.brush_tools.selection_mode != mode {
                    if self.modeling.tools.cancel(&mut self.document) {
                        self.invalidate_scene();
                    }
                    self.modeling.tools.brush_tools.selection_mode = mode;
                }
                Ok(())
            }
            EditorCommand::SetBrushSelectionSize(diameter) => {
                self.modeling
                    .tools
                    .brush_tools
                    .presets
                    .selection
                    .set_diameter(diameter)?;
                Ok(())
            }
            EditorCommand::ToggleDeformers => {
                self.modeling.tools.deformer_visibility.all =
                    !self.modeling.tools.deformer_visibility.all;
                Ok(())
            }
            EditorCommand::ToggleAncestorDeformers => {
                self.modeling.tools.deformer_visibility.ancestors =
                    !self.modeling.tools.deformer_visibility.ancestors;
                Ok(())
            }
            EditorCommand::ToggleOriginalPoints => {
                self.modeling.tools.cancel(&mut self.document);
                self.modeling.tools.original_points = !self.modeling.tools.original_points;
                self.modeling.tools.clear_selection();
                self.invalidate_scene();
                Ok(())
            }
            EditorCommand::ToggleWarpWhole => {
                self.modeling.tools.cancel(&mut self.document);
                self.modeling.tools.warp.frames.clear();
                self.modeling.tools.warp.whole = !self.modeling.tools.warp.whole;
                Ok(())
            }
            EditorCommand::ToggleDeformerGrid => {
                self.modeling.tools.warp.show_grid = !self.modeling.tools.warp.show_grid;
                Ok(())
            }
            _ => unreachable!("only tool commands reach modeling tool dispatch"),
        }
    }

    pub fn scene(&mut self) -> Result<(SceneSnapshot, Arc<CanvasScene>)> {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.scene");
        if self.cache.is_none() {
            let view = self.document.view();
            let scene = self.document.snapshot_for(&view)?;
            if self.geometry.is_none() {
                let previous = self.previous_geometry.take();
                self.geometry = Some(if let Some(previous) = self.appearance_geometry.take() {
                    Arc::new(previous.with_appearance(&self.document, &view, scene.clone()))
                } else {
                    Arc::new(CanvasScene::build(
                        &self.document,
                        &view,
                        scene.clone(),
                        previous.as_deref(),
                    ))
                });
            }
            self.cache = Some(scene);
            self.evaluations += 1;
        }
        Ok((
            self.cache.as_ref().unwrap().clone(),
            self.geometry.as_ref().unwrap().clone(),
        ))
    }
    pub fn overlay(&self, frame: &CanvasFrame) -> OverlaySnapshot {
        self.modeling.tools.overlay(&self.document, frame)
    }
    pub fn input(
        &mut self,
        viewport: ViewportId,
        event: crate::CanvasInput,
        frame: Option<CanvasFrame>,
    ) -> Result<bool> {
        if matches!(event, crate::CanvasInput::Cancel) {
            let changed = self.modeling.tools.cancel(&mut self.document);
            if changed {
                self.invalidate_scene();
            }
            return Ok(changed);
        }
        let Some(frame) = frame else {
            ensure!(
                !matches!(
                    event,
                    crate::CanvasInput::Down { .. } | crate::CanvasInput::BrushResizeDown { .. }
                ),
                "Wait for the current model frame"
            );
            return Ok(false);
        };
        if matches!(
            event,
            crate::CanvasInput::Down { .. } | crate::CanvasInput::BrushResizeDown { .. }
        ) {
            ensure!(
                frame.version.scene == self.scene_revision
                    && frame.version.viewport == self.view_state(viewport).revision,
                "Wait for the current model frame"
            );
            self.document.finish_edit()?;
            // Once a pointer gesture begins, hold its projection steady across
            // geometry commits. Automatic fitting must not move the model at release.
            self.views.entry(viewport).or_default().default_fit = false;
        }
        if matches!(
            event,
            crate::CanvasInput::Down { .. }
                | crate::CanvasInput::BrushResizeDown { .. }
                | crate::CanvasInput::Move { .. }
        ) {
            self.modeling.active_viewport = Some(viewport);
        }
        let result = self.modeling.tools.input(&mut self.document, &frame, event);
        if result.as_ref().is_ok_and(|changed| *changed) || result.is_err() {
            self.invalidate_scene();
        }
        result
    }
}
