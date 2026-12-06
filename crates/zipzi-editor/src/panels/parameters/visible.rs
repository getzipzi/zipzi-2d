//! Keep numeric controls for visible parameters and inputs still in use.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct ControlViewport {
    scroll: Pixels,
    height: Pixels,
    row_height: Pixels,
    pending: Option<usize>,
    row_count: usize,
}

impl ParametersPanel {
    fn control_viewport(&self, window: &Window, cx: &App) -> ControlViewport {
        let scroll = self.scroll.0.borrow();
        let measured = scroll.base_handle.bounds().size.height;
        ControlViewport {
            scroll: -scroll.base_handle.offset().y,
            height: if measured > px(0.) {
                measured.min(window.viewport_size().height)
            } else {
                window.viewport_size().height
            },
            row_height: crate::ui::compact::scaled(PARAMETER_ROW_HEIGHT, cx),
            pending: scroll
                .deferred_scroll_to_item
                .map(|target| target.item_index),
            row_count: self.visible_rows.len(),
        }
    }

    pub(crate) fn visible_controls_changed(&self, window: &Window, cx: &App) -> bool {
        self.prepared_scroll != Some(self.control_viewport(window, cx))
    }

    pub(crate) fn prepare_draw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(owner) = self.owner.upgrade() {
            let state = owner.read(cx);
            let animation = state.editor.workspace() == zipzi_editor_core::WorkspaceKind::Animation;
            if state.editor.active_id() != self.document_id || animation != self.animation {
                self.sync_with_editor(window, cx);
            }
        }
        let disabled = self.owner_disabled || window.has_active_dialog(cx);
        if disabled {
            self.cancel_parameter_drag(window, cx);
        }
        if self.rows_disabled != disabled {
            self.rows_disabled = disabled;
            for &index in &self.active_rows {
                if let Some(controls) = &self.rows[index].controls {
                    controls.view.update(cx, |view, cx| {
                        view.disabled = disabled;
                        cx.notify();
                    });
                }
            }
        }
        self.sorting.update(cx, |state, cx| {
            state.reconcile(self.document_id, !disabled && !self.animation, window, cx)
        });

        let viewport = self.control_viewport(window, cx);
        self.prepared_scroll = Some(viewport);
        self.sync_visible_controls(viewport, window, cx);
        if self.animation {
            self.sync_motion_values(window, cx);
        }
    }

    fn sync_visible_controls(
        &mut self,
        viewport: ControlViewport,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let row_height = viewport.row_height.as_f32();
        let count = (viewport.height.as_f32() / row_height).ceil() as usize + 2;
        let start = ((viewport.scroll.as_f32() / row_height).floor() as usize)
            .min(viewport.row_count.saturating_sub(count.saturating_sub(2)));
        let end = (start + count).min(viewport.row_count);
        let pending = viewport
            .pending
            .filter(|index| !(start..end).contains(index));
        let forthcoming = pending.map_or(0..0, |index| {
            index.saturating_sub(count)..(index + count).min(viewport.row_count)
        });
        let mut needed = HashSet::new();
        for entry in self.visible_rows[start..end]
            .iter()
            .chain(&self.visible_rows[forthcoming])
        {
            if let ListRow::Parameter { index, .. } = entry {
                needed.insert(*index);
                if let Some(&(top, bottom)) = self.linked_rows.get(index) {
                    needed.extend([top, bottom]);
                }
            }
        }
        let drag_active = self.drag.active();
        for &index in &self.active_rows {
            let row = &self.rows[index];
            let Some(controls) = &row.controls else {
                continue;
            };
            if drag_active
                || row.input_dirty
                || controls.input.read(cx).focus_handle(cx).is_focused(window)
                || controls.number_input.read(cx).is_sliding()
            {
                needed.insert(index);
            }
        }
        if needed.len() == self.active_rows.len()
            && self.active_rows.iter().all(|index| needed.contains(index))
        {
            return;
        }
        for &index in &self.active_rows {
            if !needed.contains(&index) {
                self.rows[index].controls = None;
            }
        }
        self.active_rows = needed.into_iter().collect();
        self.active_rows.sort_unstable();
        for &index in &self.active_rows {
            if self.rows[index].controls.is_none() {
                let controls = self.create_controls(&self.rows[index], window, cx);
                self.rows[index].controls = Some(controls);
            }
        }
        self.refresh_linked_rows(cx);
        self.refresh_navigation_styles(cx);
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn active_controls_in_test(&self) -> usize {
        self.active_rows.len()
    }
}
