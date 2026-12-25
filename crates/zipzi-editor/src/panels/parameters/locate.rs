use super::*;

impl ParametersPanel {
    pub(super) fn current_button(&self, window: &mut Window, cx: &mut Context<Self>) -> Button {
        crate::panels::toolbar::focus_button(
            "parameters-current",
            t!("editor.show_selected_object"),
            self.navigation.target().is_none() || !self.slider_interaction_allowed(window, cx),
        )
        .on_click(cx.listener(|this, _, w, cx| {
            if !this.slider_interaction_allowed(w, cx) {
                return;
            }
            if let (Some(document), Some(object)) =
                (this.document_id, this.navigation.target().cloned())
            {
                this.locate_moved_object(document, &object, w, cx);
            }
        }))
    }

    pub(crate) fn benchmark_reveal_track(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.locate_parameter(id, window, cx);
    }

    pub(crate) fn locate_moved_object(
        &mut self,
        document: DocumentId,
        object: &zipzi_editor_core::ObjectRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_with_editor(window, cx);
        if self.document_id != Some(document) {
            return;
        }
        if object.kind == zipzi_editor_core::ObjectKind::ParameterGroup {
            if !self
                .visible_rows
                .iter()
                .any(|row| matches!(row, ListRow::Group { id: Some(g), .. } if g == &object.id))
            {
                self.only_related = false;
            }
            self.locate_parameter_group(&object.id, window, cx);
        } else {
            self.locate_parameter(&object.id, window, cx);
        }
    }

    fn locate_parameter(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.rows.iter().position(|row| row.parameter.id == id) {
            if !self.rows[index].visual.matches_filter() {
                self.only_related = false;
            }
            self.layout.reveal(index, &mut self.collapsed_groups);
            self.refresh_visible_rows(window, cx);
            if let Some(visible_index) = self.visible_rows.iter().position(|row| {
                matches!(row, ListRow::Parameter { index: row_index, .. } if *row_index == index)
            }) {
                self.scroll.scroll_to_item(visible_index, ScrollStrategy::Center);
            }
        }
        cx.notify();
    }
}
