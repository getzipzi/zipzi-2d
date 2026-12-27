//! Runtime viewport registration and binding identity, independent of GPUI.
use crate::{DocumentId, Editor, LayoutTemplate, ViewportInteractionKind};
use anyhow::{Result, ensure};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ViewportId(Uuid);
impl ViewportId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}
impl Default for ViewportId {
    fn default() -> Self {
        Self::new()
    }
}

/// Content currently presented by a viewport. This follows the document's
/// editing target and may change without replacing the viewport or its camera.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewportKind {
    Modeling,
    Animation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewportBinding {
    pub viewport: ViewportId,
    pub kind: ViewportKind,
    pub document: DocumentId,
    pub generation: u64,
}

struct Registration {
    binding: Option<ViewportBinding>,
    transform: Option<(crate::EditTarget, crate::BoneTransform)>,
    enabled: bool,
    metrics: crate::ViewportMetrics,
    presentation: crate::ViewportPresentation,
}
#[derive(Default)]
pub(crate) struct ViewportRegistry {
    registrations: HashMap<ViewportId, Registration>,
    primary: HashMap<LayoutTemplate, ViewportId>,
    generation: u64,
}
impl ViewportRegistry {
    fn refresh(
        &mut self,
        document: Option<DocumentId>,
        presentation: Option<ViewportKind>,
        workspace: LayoutTemplate,
    ) {
        for (&viewport, entry) in &mut self.registrations {
            let target = document.zip(presentation).filter(|_| {
                entry.enabled
                    && !self
                        .primary
                        .iter()
                        .any(|(layout, id)| *id == viewport && *layout != workspace)
            });
            if entry.binding.map(|b| (b.document, b.kind)) == target {
                continue;
            }
            entry.presentation.invalidate();
            entry.transform = None;
            entry.binding = target.map(|(document, kind)| {
                self.generation += 1;
                entry.presentation.isolation.bind_document(document);
                ViewportBinding {
                    viewport,
                    kind,
                    document,
                    generation: self.generation,
                }
            });
        }
    }
}

impl Editor {
    /// Register an instance independently of the primary presentation bridge.
    pub fn register_viewport(&mut self, viewport: ViewportId) {
        self.ensure_viewport_registration(viewport);
        self.refresh_viewport_bindings();
    }
    fn ensure_viewport_registration(&mut self, viewport: ViewportId) {
        self.viewports
            .registrations
            .entry(viewport)
            .or_insert_with(|| Registration {
                binding: None,
                transform: None,
                enabled: true,
                metrics: Default::default(),
                presentation: Default::default(),
            });
        self.ensure_viewport_states(viewport);
    }
    pub fn register_primary_viewport(
        &mut self,
        viewport: ViewportId,
        layout: LayoutTemplate,
    ) -> Result<()> {
        ensure!(
            !self
                .viewports
                .primary
                .iter()
                .any(|(other, id)| *id == viewport && *other != layout),
            "Viewport already belongs to another layout"
        );
        self.ensure_viewport_registration(viewport);
        let previous = self.viewports.primary.insert(layout, viewport);
        if previous != Some(viewport) {
            self.viewports
                .registrations
                .get_mut(&viewport)
                .unwrap()
                .enabled = true;
            if let Some(previous) = previous {
                self.viewports
                    .registrations
                    .get_mut(&previous)
                    .unwrap()
                    .enabled = false;
            }
        }
        self.refresh_viewport_bindings();
        Ok(())
    }
    pub fn primary_viewport_id(&self) -> Option<ViewportId> {
        self.viewports.primary.get(&self.workspace()).copied()
    }
    pub fn viewport_metrics(&self, viewport: ViewportId) -> Option<crate::ViewportMetrics> {
        self.viewports
            .registrations
            .get(&viewport)
            .map(|entry| entry.metrics)
    }
    pub fn set_viewport_metrics(&mut self, viewport: ViewportId, metrics: crate::ViewportMetrics) {
        let Some(entry) = self.viewports.registrations.get_mut(&viewport) else {
            return;
        };
        if entry.metrics == metrics {
            return;
        }
        entry.metrics = metrics;
        if let Some(token) = self.viewport_interaction.filter(|token| {
            token.binding.viewport == viewport && token.kind != ViewportInteractionKind::Navigation
        }) {
            self.cancel_viewport_interaction(token);
        }
        self.invalidate_viewport_state(viewport);
        if let Some(presentation) = self.viewport_presentation_mut(viewport) {
            presentation.requested_modeling = None;
            presentation.requested_animation = None;
        }
    }
    pub fn viewport_ids(&self) -> Vec<ViewportId> {
        self.viewports.registrations.keys().copied().collect()
    }
    pub fn unregister_viewport(&mut self, viewport: ViewportId) {
        if let Some(token) = self
            .viewport_interaction
            .filter(|token| token.binding.viewport == viewport)
        {
            self.cancel_viewport_interaction(token);
        }
        if self
            .bone_chain
            .as_ref()
            .is_some_and(|chain| chain.viewport == viewport)
        {
            self.bone_chain = None;
        }
        self.viewports.registrations.remove(&viewport);
        self.viewports.primary.retain(|_, id| *id != viewport);
    }
    pub fn set_viewport_visible(&mut self, viewport: ViewportId, visible: bool) {
        if !visible {
            if let Some(token) = self
                .viewport_interaction
                .filter(|token| token.binding.viewport == viewport)
            {
                self.cancel_viewport_interaction(token);
            }
        }
        if let Some(entry) = self.viewports.registrations.get_mut(&viewport) {
            entry.enabled = visible;
        }
        self.refresh_viewport_bindings();
    }
    pub(crate) fn viewport_presentation(
        &self,
        viewport: ViewportId,
    ) -> Option<&crate::ViewportPresentation> {
        self.viewports
            .registrations
            .get(&viewport)
            .map(|entry| &entry.presentation)
    }
    pub(crate) fn viewport_presentation_mut(
        &mut self,
        viewport: ViewportId,
    ) -> Option<&mut crate::ViewportPresentation> {
        self.viewports
            .registrations
            .get_mut(&viewport)
            .map(|entry| &mut entry.presentation)
    }
    pub fn visible_viewport_bindings(&self) -> Vec<ViewportBinding> {
        self.viewports
            .registrations
            .values()
            .filter_map(|entry| entry.binding)
            .collect()
    }
    pub fn viewport_binding(&self, viewport: ViewportId) -> Option<ViewportBinding> {
        self.viewports.registrations.get(&viewport)?.binding
    }
    pub fn bone_transform(&self, binding: ViewportBinding) -> Option<crate::BoneTransform> {
        let entry = self.viewports.registrations.get(&binding.viewport)?;
        let (target, transform) = entry.transform?;
        (entry.binding == Some(binding)
            && target == self.edit_target()
            && self.active_tool() == crate::ToolId::Select
            && !self.manual_active()
            && !self.bone_chain_active_for(binding))
        .then_some(transform)
    }
    pub(crate) fn set_bone_transform(
        &mut self,
        binding: ViewportBinding,
        mode: Option<crate::BoneTransform>,
    ) {
        let target = self.edit_target();
        if let Some(entry) = self.viewports.registrations.get_mut(&binding.viewport)
            && entry.binding == Some(binding)
        {
            entry.transform = mode.map(|mode| (target, mode));
        }
    }
    pub(crate) fn clear_bone_transforms(&mut self) {
        for entry in self.viewports.registrations.values_mut() {
            entry.transform = None;
        }
    }
    pub fn primary_viewport_binding(&self) -> Option<ViewportBinding> {
        self.viewport_binding(self.primary_viewport_id()?)
    }
    pub fn viewport_binding_valid(&self, binding: ViewportBinding) -> bool {
        self.active_id() == Some(binding.document)
            && self.viewport_binding(binding.viewport) == Some(binding)
            && !self.is_busy()
            && !self.exiting()
    }
    pub(crate) fn invalidate_viewport_bindings(&mut self) {
        self.invalidate_timeline_bindings();
        for entry in self.viewports.registrations.values_mut() {
            entry.binding = None;
            entry.presentation.invalidate();
        }
        self.refresh_viewport_bindings();
    }
    pub fn viewport_interaction_active(&self) -> bool {
        self.current_viewport_interaction().is_some()
    }
    pub fn viewport_interaction_binding(&self) -> Option<ViewportBinding> {
        self.viewport_interaction
            .filter(|token| self.viewport_interaction_valid(*token))
            .map(|token| token.binding)
    }
    pub(crate) fn refresh_viewport_bindings(&mut self) {
        self.refresh_timeline_bindings();
        let document = self
            .active_id()
            .filter(|_| !self.is_busy() && !self.exiting());
        let presentation = self.viewport_context().map(|context| match context {
            crate::EditingContext::Animation => ViewportKind::Animation,
            crate::EditingContext::Modeling => ViewportKind::Modeling,
        });
        self.viewports
            .refresh(document, presentation, self.workspace());
        let target = self.edit_target();
        for entry in self.viewports.registrations.values_mut() {
            if entry.transform.is_some_and(|(old, _)| old != target) {
                entry.transform = None;
            }
        }
        if self.bone_chain.as_ref().is_some_and(|chain| {
            Some(chain.document) != document
                || self
                    .viewport_binding(chain.viewport)
                    .is_some_and(|binding| !self.bone_chain_active_for(binding))
        }) {
            self.bone_chain = None;
        }
        if let Some(token) = self.viewport_interaction.filter(|token| {
            !self.viewport_binding_valid(token.binding)
                || (token.kind == ViewportInteractionKind::CreateBone
                    && !self.bone_chain_active_for(token.binding))
                || (token.kind == ViewportInteractionKind::Pose
                    && !self.pose_interaction_valid(*token))
        }) {
            // Context transitions cancel the domain operation before rebinding.
            self.cancel_viewport_interaction(token);
        }
    }
}
