//! Named arrangements are local to the editor. Only opaque IDs reach the filesystem.
use super::*;
use crate::settings::Settings;
use crate::ui::form_dialog::{self, FormDialogOptions, FormDialogState, FormDialogView};
use gpui_kit::component::{
    ActiveTheme, WindowExt,
    input::{Input, InputEvent, InputState},
};

pub(crate) fn layout_name(id: LayoutId, cx: &App) -> String {
    match id {
        LayoutId::BuiltIn(LayoutTemplate::Animation) => t!("dock.default_layout").into_owned(),
        LayoutId::BuiltIn(LayoutTemplate::Modeling) => t!("dock.model_layout").into_owned(),
        LayoutId::Named { .. } => cx
            .global::<Settings>()
            .layouts
            .named
            .iter()
            .find(|(key, _)| *key == id)
            .map(|(_, name)| name.clone())
            .unwrap_or_default(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LayoutAction {
    Save,
    Rename,
    Delete,
    Restore,
}
impl LayoutAction {
    pub(crate) fn label(self) -> String {
        match self {
            Self::Save => t!("dock.save_layout"),
            Self::Rename => t!("dock.rename_layout"),
            Self::Delete => t!("dock.delete_layout"),
            Self::Restore => t!("dock.restore_layout"),
        }
        .into_owned()
    }
}

impl EditorView {
    fn edit_layout_library(
        &mut self,
        action: LayoutAction,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let current = self.editor.layout_id();
        let mut library = cx.global::<Settings>().layouts.clone();
        if matches!(action, LayoutAction::Save | LayoutAction::Rename) {
            let key = name.to_lowercase();
            let reserved = LayoutTemplate::ALL
                .into_iter()
                .any(|template| layout_name(LayoutId::BuiltIn(template), cx).to_lowercase() == key);
            let duplicate = library.named.iter().any(|(id, label)| {
                (action == LayoutAction::Save || *id != current) && label.to_lowercase() == key
            });
            anyhow::ensure!(
                !key.is_empty() && !reserved && !duplicate,
                "{}",
                t!("dock.unique_layout")
            );
        }
        match action {
            LayoutAction::Save => {
                let id = LayoutId::named(current.template());
                let dock = self.dock.as_ref().unwrap();
                let state = dock.area.read(cx).dump(cx);
                layout::validate_config(&state, current.template())?;
                let mut copy = dock.layout_config(state, cx);
                copy.id = id;
                let settings = cx.global_mut::<Settings>();
                // Publish the name only after the complete copy is durable.
                settings.store.write(&layout::config_file(id), &copy)?;
                library.named.push((id, name.to_string()));
                if let Err(error) = settings.save_layouts(library) {
                    dock.writer.remove(id)?;
                    return Err(error);
                }
                self.switch_layout(id, window, cx);
            }
            LayoutAction::Rename => {
                let entry = library
                    .named
                    .iter_mut()
                    .find(|(id, _)| *id == current)
                    .ok_or_else(|| anyhow::anyhow!("Layout no longer exists"))?;
                entry.1 = name.to_string();
                cx.global_mut::<Settings>().save_layouts(library)?;
            }
            LayoutAction::Delete => {
                anyhow::ensure!(matches!(current, LayoutId::Named { .. }), "Built-in layout");
                self.switch_layout(LayoutId::default(), window, cx);
                anyhow::ensure!(
                    self.editor.layout_id() == LayoutId::default(),
                    "Layout change cancelled"
                );
                library.active = LayoutId::default();
                library.named.retain(|(id, _)| *id != current);
                cx.global_mut::<Settings>().save_layouts(library)?;
                let dock = self.dock.as_mut().unwrap();
                dock.layouts.remove(&current);
                // Queue removal after the last coalesced write from the outgoing dock.
                dock.writer.remove(current)?;
            }
            LayoutAction::Restore => {
                self.switch_layout(LayoutId::default(), window, cx);
                anyhow::ensure!(
                    self.editor.layout_id() == LayoutId::default(),
                    "Layout change cancelled"
                );
                self.reset_layout(window, cx);
            }
        }
        cx.notify();
        Ok(())
    }
}

struct LayoutDialog {
    owner: WeakEntity<EditorView>,
    source: LayoutId,
    action: LayoutAction,
    input: Entity<InputState>,
    state: FormDialogState,
    _events: Subscription,
}

pub(crate) fn show_layout_dialog(
    owner: WeakEntity<EditorView>,
    source: LayoutId,
    action: LayoutAction,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx)
        || !owner
            .update(cx, |view, cx| {
                view.editor.layout_id() == source
                    && view
                        .editor
                        .active_id()
                        .is_none_or(|document| view.prepare_property_inputs(document, window, cx))
            })
            .unwrap_or(false)
    {
        return;
    }
    let value = if action == LayoutAction::Rename {
        layout_name(source, cx)
    } else {
        String::new()
    };
    let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
    let dialog = cx.new(|cx: &mut Context<LayoutDialog>| {
        let mut state = FormDialogState::new(cx);
        state.set_validation(true, true);
        let events = cx.subscribe_in(&input, window, |this, _, event, w, cx| {
            if matches!(event, InputEvent::Change) {
                this.state.edited();
                cx.notify();
            }
            form_dialog::input_enter(event, w, cx);
        });
        LayoutDialog {
            owner,
            source,
            action,
            input,
            state,
            _events: events,
        }
    });
    let d = dialog.read(cx);
    let initial_focus = if matches!(action, LayoutAction::Save | LayoutAction::Rename) {
        d.input.read(cx).focus_handle(cx)
    } else {
        d.state.cancel_focus.clone()
    };
    let submit_label = match action {
        LayoutAction::Save => t!("dock.save_name"),
        LayoutAction::Rename => t!("dock.rename_name"),
        LayoutAction::Delete => t!("dock.delete_name"),
        LayoutAction::Restore => t!("dock.restore_name"),
    }
    .into_owned()
    .into();
    form_dialog::open(
        dialog,
        FormDialogOptions {
            title: action.label().trim_end_matches('…').to_string(),
            initial_focus,
            submit_label,
            footer_id: "layout-footer",
            cancel_id: "layout-cancel",
            submit_id: "layout-submit",
        },
        window,
        cx,
    );
}

impl FormDialogView for LayoutDialog {
    fn dialog(&self) -> &FormDialogState {
        &self.state
    }
    fn dialog_mut(&mut self) -> &mut FormDialogState {
        &mut self.state
    }
    fn error_message(error: &anyhow::Error) -> String {
        error.to_string()
    }
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let value = self.input.read(cx).value();
        self.owner.update(cx, |owner, cx| {
            anyhow::ensure!(owner.editor.layout_id() == self.source, "Layout changed");
            owner.edit_layout_library(self.action, value.trim(), window, cx)
        })?
    }
}
impl Render for LayoutDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = div()
            .track_focus(&self.state.focus)
            .flex()
            .flex_col()
            .gap_2();
        let body = match self.action {
            LayoutAction::Save | LayoutAction::Rename => body
                .child(t!("dock.layout_name"))
                .child(Input::new(&self.input).id("layout-name")),
            LayoutAction::Delete => body.child(t!(
                "dock.confirm_delete_layout",
                name = layout_name(self.source, cx)
            )),
            LayoutAction::Restore => body.child(t!("dock.confirm_restore_layout")),
        };
        body.when_some(self.state.error.clone(), |body, error| {
            body.child(div().text_color(cx.theme().red).child(error))
        })
    }
}
