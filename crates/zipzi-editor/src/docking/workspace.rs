//! Editor integration and measured-layout reconciliation.
use super::*;
use crate::panels::timeline::ItemColumnResized;

impl EditorView {
    pub(crate) fn switch_workspace(
        &mut self,
        workspace: LayoutTemplate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch_layout(LayoutId::BuiltIn(workspace), window, cx)
    }

    pub(crate) fn switch_layout(
        &mut self,
        id: LayoutId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor.layout_id() == id {
            return;
        }
        if let Some(id) = self.editor.active_id() {
            if !self.prepare_property_inputs(id, window, cx) {
                return;
            }
        }
        window.focus(&self.focus, cx);
        if let Some(dock) = &self.dock {
            for panel in dock.document_panels.values() {
                panel.update(cx, |panel, _| panel.cancel_drag());
            }
        }
        if let Err(error) = self.editor.set_layout(id) {
            self.set_edit_error(error.to_string(), cx);
            return;
        }
        self.sync_workspace_layout(window, cx);
        self.redraw(cx);
    }

    pub(crate) fn sync_workspace_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.editor.layout_id();
        if self.dock.as_ref().is_none_or(|dock| dock.layout_id == id) {
            return;
        }
        self.presentation.focused_viewport = None;
        self.input_router.menu_target.set(None);
        self.reset_viewport_images();
        self.presentation.animation_anchor = None;
        self.presentation.frozen_frames.clear();
        let mut switch_error = None;
        if let Some(dock) = &mut self.dock {
            if let Err(error) = dock.switch(id, window, cx) {
                switch_error = Some(error.to_string());
            }
        }
        if let Some(error) = switch_error {
            self.set_edit_error(error, cx);
        }
        self.save_layout_after_frame(window, cx);
        let save_workspace_error = cx
            .global_mut::<settings::Settings>()
            .select_layout(id)
            .err()
            .map(|e| e.to_string());
        if let Some(error) = save_workspace_error {
            self.set_edit_error(error, cx);
        }
    }

    pub(crate) fn init_dock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut dock = DockWorkspace::new(
            self.editor.layout_id(),
            cx.weak_entity(),
            self.presentation.viewport_slots,
            self.mesh_thumbnails.clone(),
            window,
            cx,
        );
        let errors = dock.errors.take().unwrap();
        cx.spawn(async move |this, cx| {
            while let Ok(error) = errors.recv().await {
                if this
                    .update(cx, |this, cx| {
                        this.set_edit_error(error, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        if let Err(error) = dock.restore(window, cx) {
            self.set_status_message(error.to_string(), cx);
            dock.reset(dock.preset, window, cx);
        }
        self.ui_subscriptions.push(cx.subscribe(
            &dock.timeline,
            |this, _, _: &ItemColumnResized, cx| {
                let Some(dock) = &this.dock else { return };
                // Include the latest accepted dock tree even when the divider
                // moves without a DockArea layout event.
                let config = dock.layout_config(dock.last_valid.clone(), cx);
                if let Err(error) = dock.writer.save(config) {
                    this.set_edit_error(error.to_string(), cx);
                }
            },
        ));
        self.ui_subscriptions.push(cx.subscribe_in(
            &dock.area,
            window,
            |this, area, event, window, cx| {
                if !matches!(event, DockEvent::LayoutChanged) {
                    return;
                }
                this.queue_window_sync(cx);
                if this.sync_viewport_visibility(window, cx) {
                    this.redraw(cx);
                }
                this.sync_timeline_visibility(window, cx);
                if let Some(dock) = &this.dock
                    && !dock.displayed(PanelKind::Parameters, cx)
                {
                    if let Some(edit) = dock.parameters.update(cx, |panel, cx| {
                        panel
                            .take_parameter_drag(window, cx)
                            .or_else(|| panel.take_number_edit(cx))
                    }) {
                        let _ = edit.end(&mut this.editor, false);
                        this.redraw(cx);
                    }
                }
                let has_empty_dock = [
                    DockPlacement::Left,
                    DockPlacement::Right,
                    DockPlacement::Bottom,
                ]
                .into_iter()
                .any(|placement| {
                    area.read(cx)
                        .layout(placement)
                        .is_some_and(|tree| tree.panels().next().is_none())
                });
                if has_empty_dock {
                    // Dragging the last panel out should release the old dock's
                    // space just like closing that panel through the menu.
                    if let Some(dock) = &this.dock {
                        let epoch = dock.layout_epoch;
                        let owner = cx.weak_entity();
                        window.defer(cx, move |window, cx| {
                            let Some(owner) = owner.upgrade() else { return };
                            let Some(dock) = &owner.read(cx).dock else {
                                return;
                            };
                            if dock.layout_epoch == epoch {
                                dock.area
                                    .clone()
                                    .update(cx, |area, cx| prune_empty_docks(area, window, cx));
                            }
                        });
                    }
                    return;
                }
                let state = area.read(cx).dump(cx);
                let Some(dock) = &mut this.dock else {
                    return;
                };
                for panel in dock.document_panels.values() {
                    panel.update(cx, |panel, _| panel.cancel_drag());
                }

                if dock.pending_layout_measurement {
                    return;
                }
                if state == dock.last_valid {
                    return;
                }
                if layout::validate_config(&state, dock.layout_id.template()).is_err() {
                    let previous = dock.last_valid.clone();
                    let _ = area.update(cx, |area, cx| area.load(previous, window, cx));
                    return;
                }
                let config = dock.layout_config(state.clone(), cx);
                dock.last_valid = state;
                let save_error = dock.writer.save(config).err().map(|e| e.to_string());
                if let Some(error) = save_error {
                    this.set_edit_error(error, cx);
                } else {
                    cx.notify();
                }
            },
        ));
        dock.pending_layout_measurement = true;
        self.dock = Some(dock);
        self.save_layout_after_frame(window, cx);
    }
    fn save_layout_after_frame(&self, window: &Window, cx: &Context<Self>) {
        let Some(dock) = &self.dock else { return };
        let id = dock.layout_id;
        let epoch = dock.layout_epoch;
        let owner = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = owner.update(cx, |view, cx| {
                let Some(dock) = &mut view.dock else { return };
                if dock.layout_id != id || dock.layout_epoch != epoch {
                    return;
                }
                let state = dock.area.read(cx).dump(cx);
                if layout::validate_config(&state, id.template()).is_err() {
                    let previous = dock.last_valid.clone();
                    dock.area
                        .update(cx, |area, cx| area.load(previous, window, cx))
                        .ok();
                    dock.pending_layout_measurement = false;
                    return;
                }
                let config = dock.layout_config(state.clone(), cx);
                dock.last_valid = state;
                dock.pending_layout_measurement = false;
                let save_error = dock.writer.save(config).err().map(|e| e.to_string());
                if let Some(error) = save_error {
                    view.set_edit_error(error, cx);
                }
            });
        });
    }
    pub(crate) fn reset_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dock) = &mut self.dock {
            dock.pending_layout_measurement = true;
            dock.layout_epoch += 1;
            dock.reset(dock.preset, window, cx);
            self.save_layout_after_frame(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn apply_layout_preset(
        &mut self,
        preset: LayoutPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.editor.layout_id(), LayoutId::Named { .. }) {
            self.switch_layout(LayoutId::default(), window, cx);
            if self.editor.layout_id() != LayoutId::default() {
                return;
            }
        }
        if let Err(error) = cx
            .global_mut::<settings::Settings>()
            .set_layout_preset(preset)
        {
            self.set_edit_error(error.to_string(), cx);
            return;
        }
        if let Some(dock) = &mut self.dock {
            if let Err(error) = dock.apply_preset(preset, window, cx) {
                self.set_edit_error(error.to_string(), cx);
            }
            self.save_layout_after_frame(window, cx);
        }
        cx.notify();
    }
}
