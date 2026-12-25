//! Per-motion audition. No document commands, transport seeks or history entries.
use super::*;
use std::collections::HashSet;
use zipzi_animation::ClipFilter;
use zipzi_contract::kernel_tasks::{ClipSelection, ClipSelectionItem, ClipSelectionMode};

pub(crate) struct ClipPreview {
    pub(super) filter: Arc<ClipFilter>,
    pub(super) bypassed: bool,
}

impl AnimationSession {
    pub fn clip_selection(&self) -> Option<&ClipSelection> {
        Some(self.clip_preview.as_ref()?.filter.selection())
    }

    pub fn clip_filter(&self) -> Option<&ClipFilter> {
        self.clip_preview
            .as_ref()
            .filter(|p| !p.bypassed)
            .map(|p| p.filter.as_ref())
    }

    fn change_clip_preview(&mut self, preview: Option<ClipPreview>) {
        self.clip_preview = preview;
        // Reject work already in flight, including a frame at this exact time.
        // Keep the transport, authored edit time and compiled curves intact.
        self.barrier();
        self.preview_generation += 1;
        self.presented = None;
        self.error = None;
    }
}

impl Editor {
    pub fn can_preview_tracks(&self) -> bool {
        self.edit_target() == crate::EditTarget::Motion
            && self.animation().is_some_and(|a| {
                a.motion.is_some()
                    && a.preview_mode == AnimationPreviewMode::Editing
                    && !a.physics_preview.manual
            })
            && self.parent_preview().is_none()
    }

    fn check_clip_preview(&self, document: DocumentId) -> Result<()> {
        self.ensure_animation_target(document)?;
        ensure!(self.can_preview_tracks(), "Choose a local motion preview");
        ensure!(
            self.timeline_edit().is_none()
                && !self.viewport_interaction_active()
                && !self.animation().unwrap().is_scrubbing(),
            "Finish the current gesture"
        );
        Ok(())
    }

    /// Toggle a complete row or group. Switching mode starts a new set.
    pub fn toggle_clip_items(
        &mut self,
        document: DocumentId,
        mode: ClipSelectionMode,
        items: &[ClipSelectionItem],
    ) -> Result<()> {
        self.check_clip_preview(document)?;
        ensure!(!items.is_empty(), "Select a track or call");
        let animation = self.animation().unwrap();
        let id = &animation.motion.as_ref().unwrap().clip_id;
        let mut selection = animation
            .clip_selection()
            .filter(|s| s.mode == mode)
            .cloned()
            .unwrap_or(ClipSelection {
                mode,
                items: vec![],
            });
        let current: HashSet<_> = selection.items.iter().collect();
        if items.iter().all(|item| current.contains(item)) {
            let group: HashSet<_> = items.iter().collect();
            selection.items.retain(|item| !group.contains(item));
        } else {
            let added: Vec<_> = items
                .iter()
                .filter(|item| !current.contains(item))
                .cloned()
                .collect();
            selection.items.extend(added);
        }
        let preview = if selection.items.is_empty() {
            None
        } else {
            let model = self.document().unwrap().skeletal_document();
            Some(ClipPreview {
                filter: Arc::new(ClipFilter::new(&model, id, &selection)?),
                bypassed: false,
            })
        };
        self.active_session_mut()
            .unwrap()
            .animation
            .playback
            .change_clip_preview(preview);
        Ok(())
    }

    pub fn toggle_clip_comparison(&mut self, document: DocumentId) -> Result<()> {
        self.check_clip_preview(document)?;
        let a = &mut self.active_session_mut().unwrap().animation.playback;
        let mut preview = a
            .clip_preview
            .take()
            .ok_or_else(|| anyhow::anyhow!("No clip selection"))?;
        preview.bypassed = !preview.bypassed;
        a.change_clip_preview(Some(preview));
        Ok(())
    }

    pub fn clear_clip_selection(&mut self, document: DocumentId) -> Result<()> {
        self.check_clip_preview(document)?;
        self.active_session_mut()
            .unwrap()
            .animation
            .playback
            .change_clip_preview(None);
        Ok(())
    }
}
