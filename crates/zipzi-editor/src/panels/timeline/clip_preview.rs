//! Temporary motion input selection. The key rows remain editable at raw values.
use super::*;
use zipzi_contract::kernel_tasks::{ClipSelectionItem, ClipSelectionMode};

impl FunctionEditor {
    fn preview_button(
        &self,
        button: Button,
        target: Target,
        apply: impl Fn(&mut zipzi_editor_core::Editor, DocumentId) -> anyhow::Result<()> + 'static,
        cx: &Context<Self>,
    ) -> Button {
        button.on_click(cx.listener(move |this, _, window, cx| {
            if this.target(cx).as_ref() != Some(&target) || window.has_active_dialog(cx) {
                return;
            }
            this.finish_number(cx);
            let _ = this.owner.update(cx, |owner, cx| {
                let result = apply(&mut owner.editor, target.document);
                owner.complete_edit(result, cx);
            });
        }))
    }

    pub(super) fn clip_buttons(
        &self,
        id: String,
        name: &str,
        items: Arc<[ClipSelectionItem]>,
        cx: &Context<Self>,
    ) -> Option<(Div, bool)> {
        let owner = self.owner.upgrade()?;
        let editor = &owner.read(cx).editor;
        if !editor.can_preview_tracks() {
            return None;
        }
        let target = self.target(cx)?;
        let filter = editor.animation()?.clip_filter();
        let selection = filter.map(|f| f.selection());
        let count = filter.map_or(0, |f| items.iter().filter(|item| f.selects(item)).count());
        let muted = selection.is_some_and(|s| match s.mode {
            ClipSelectionMode::Only => count == 0,
            ClipSelectionMode::Exclude => count == items.len(),
        });
        let mut controls = div().flex().flex_shrink_0().items_center();
        for (mode, key, label, hint) in [
            (
                ClipSelectionMode::Only,
                "solo",
                "S",
                t!("timeline.clip_solo"),
            ),
            (
                ClipSelectionMode::Exclude,
                "mute",
                "M",
                t!("timeline.clip_mute"),
            ),
        ] {
            let active = selection.is_some_and(|s| s.mode == mode) && count == items.len();
            let hint = format!("{name} · {hint}");
            let button = compact::toggle(
                Button::new(SharedString::from(format!("timeline-{key}-{id}"))),
                active,
            )
            .when(!active, |button| button.ghost())
            .w(compact::rem(18.))
            .h(compact::rem(18.))
            .px_0()
            .label(label)
            .accessibility_label(hint.clone())
            .tooltip(hint);
            let items = items.clone();
            controls = controls.child(self.preview_button(
                button,
                target.clone(),
                move |e, doc| e.toggle_clip_items(doc, mode, &items),
                cx,
            ));
        }
        Some((controls, muted))
    }

    pub(super) fn clip_preview_status(&self, cx: &Context<Self>) -> Option<Div> {
        let owner = self.owner.upgrade()?;
        let editor = &owner.read(cx).editor;
        if !editor.can_preview_tracks() {
            return None;
        }
        let animation = editor.animation()?;
        let selection = animation.clip_selection()?;
        let target = self.target(cx)?;
        let filtered = animation.clip_filter().is_some();
        let label = if filtered {
            let mode = match selection.mode {
                ClipSelectionMode::Only => "S",
                ClipSelectionMode::Exclude => "M",
            };
            format!("{mode} · {}", selection.items.len())
        } else {
            t!("timeline.clip_full").into_owned()
        };
        let hint = if filtered {
            t!("timeline.clip_compare")
        } else {
            t!("timeline.clip_resume")
        };
        let compare = compact::toggle(Button::new("timeline-clip-compare"), filtered)
            .label(label)
            .accessibility_label(hint.clone())
            .tooltip(hint);
        let clear = action_button(Button::new("timeline-clip-clear"), IconName::X)
            .accessibility_label(t!("timeline.clip_clear").into_owned())
            .tooltip(t!("timeline.clip_clear"));
        Some(
            div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .child(self.preview_button(
                    compare,
                    target.clone(),
                    zipzi_editor_core::Editor::toggle_clip_comparison,
                    cx,
                ))
                .child(self.preview_button(
                    clear,
                    target,
                    zipzi_editor_core::Editor::clear_clip_selection,
                    cx,
                )),
        )
    }
}
