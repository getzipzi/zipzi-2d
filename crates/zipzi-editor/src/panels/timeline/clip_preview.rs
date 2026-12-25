//! Temporary motion and parameter input selection. The key rows remain editable at raw values.
use super::*;
use zipzi_contract::kernel_tasks::{ClipSelectionItem, ClipSelectionMode};

const BUTTON_SIZE: f32 = 18.;

pub(super) fn column(cx: &App) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .h_full()
        .w(compact::rem(2. * BUTTON_SIZE + 6.))
        .border_r_1()
        .border_color(cx.theme().border)
}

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

    pub(super) fn clip_column(
        &self,
        id: String,
        name: &str,
        items: Option<Arc<[ClipSelectionItem]>>,
        cx: &Context<Self>,
    ) -> Option<(Div, bool)> {
        let owner = self.owner.upgrade()?;
        let editor = &owner.read(cx).editor;
        if !editor.can_preview_tracks() {
            return None;
        }
        // Keep the tree origin stable even on rows without previewable tracks.
        let Some(items) = items else {
            return Some((column(cx), false));
        };
        let filter = editor.animation()?.clip_filter();
        let selection = filter.map(|f| f.selection());
        let count = filter.map_or(0, |f| items.iter().filter(|item| f.selects(item)).count());
        self.preview_column(
            id,
            name,
            selection.map(|s| s.mode),
            count,
            items.len(),
            move |e, doc, mode| e.toggle_clip_items(doc, mode, &items),
            cx,
        )
    }

    pub(super) fn parameter_column(
        &self,
        id: String,
        name: &str,
        source: zipzi_editor_core::ParameterTimelineSource,
        items: Arc<[zipzi_editor_core::ParameterRowId]>,
        cx: &Context<Self>,
    ) -> Option<(Div, bool)> {
        let owner = self.owner.upgrade()?;
        let selection = owner
            .read(cx)
            .editor
            .document()?
            .parameter_preview()
            .filter(|p| !p.bypassed);
        let count = selection.map_or(0, |p| {
            items.iter().filter(|item| p.items.contains(item)).count()
        });
        self.preview_column(
            id,
            name,
            selection.map(|p| p.mode),
            count,
            items.len(),
            move |e, doc, mode| e.toggle_parameter_items(doc, source, mode, &items),
            cx,
        )
    }

    fn preview_column(
        &self,
        id: String,
        name: &str,
        selection: Option<ClipSelectionMode>,
        count: usize,
        total: usize,
        toggle: impl Fn(
            &mut zipzi_editor_core::Editor,
            DocumentId,
            ClipSelectionMode,
        ) -> anyhow::Result<()>
        + Clone
        + 'static,
        cx: &Context<Self>,
    ) -> Option<(Div, bool)> {
        let target = self.target(cx)?;
        let muted = selection.is_some_and(|mode| match mode {
            ClipSelectionMode::Only => count == 0,
            ClipSelectionMode::Exclude => count == total,
        });
        let mut controls = column(cx);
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
            let active = selection == Some(mode) && count == total;
            let hint = format!("{name} · {hint}");
            let button = compact::toggle(
                Button::new(SharedString::from(format!("timeline-{key}-{id}"))),
                active,
            )
            .when(!active, |button| button.ghost())
            .w(compact::rem(BUTTON_SIZE))
            .h(compact::rem(BUTTON_SIZE))
            .px_0()
            .label(label)
            .accessibility_label(hint.clone())
            .tooltip(hint);
            let toggle = toggle.clone();
            controls = controls.child(self.preview_button(
                button,
                target.clone(),
                move |e, doc| toggle(e, doc, mode),
                cx,
            ));
        }
        Some((controls, muted))
    }

    pub(super) fn preview_status(&self, cx: &Context<Self>) -> Option<Div> {
        use zipzi_editor_core::{EditTarget, Editor};
        type Action = fn(&mut Editor, DocumentId) -> anyhow::Result<()>;
        let owner = self.owner.upgrade()?;
        let editor = &owner.read(cx).editor;
        let target = self.target(cx)?;
        let (mode, count, filtered, compare_action, clear_action): (_, _, _, Action, Action) =
            if editor.edit_target() == EditTarget::Character {
                let p = editor.document()?.parameter_preview()?;
                (
                    p.mode,
                    p.items.len(),
                    !p.bypassed,
                    Editor::toggle_parameter_comparison,
                    Editor::clear_parameter_selection_preview,
                )
            } else if editor.can_preview_tracks() {
                let animation = editor.animation()?;
                let selection = animation.clip_selection()?;
                (
                    selection.mode,
                    selection.items.len(),
                    animation.clip_filter().is_some(),
                    Editor::toggle_clip_comparison,
                    Editor::clear_clip_selection,
                )
            } else {
                return None;
            };
        let label = if filtered {
            let mode = match mode {
                ClipSelectionMode::Only => "S",
                ClipSelectionMode::Exclude => "M",
            };
            format!("{mode} · {count}")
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
                .child(self.preview_button(compare, target.clone(), compare_action, cx))
                .child(self.preview_button(clear, target, clear_action, cx)),
        )
    }
}
