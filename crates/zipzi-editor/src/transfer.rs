//! Per-format settings followed by the native save panel.
use super::*;
use crate::status::TaskOutcome;
use gpui_kit::component::WindowExt;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use zipzi_editor_core::{
    Command, CommandId, DocumentId, HostedExport, TransferFormat, TransferPublishOptions,
};

#[derive(Default)]
pub(super) struct SpinePreparation(Arc<AtomicBool>);

impl Drop for SpinePreparation {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

impl EditorView {
    pub(super) fn open_export(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = command.document() else { return };
        if !self.prepare_property_inputs(id, window, cx) {
            return;
        }
        if let Err(error) = self
            .editor
            .end_editing(id, zipzi_editor_core::EditingLifecycle::BlockingUi)
        {
            self.set_edit_error(error.to_string(), cx);
            return;
        }
        self.presentation.animation_anchor = None;
        self.spine_preparation = None;
        if command.id == CommandId::ExportSpine {
            match self.editor.document().unwrap().capture_export() {
                Ok(snapshot) => {
                    let preparation = SpinePreparation::default();
                    let cancel = preparation.0.clone();
                    let control = zipzi_sdk::ConversionControl::from_cancel_flag(cancel.clone());
                    self.spine_preparation = Some(preparation);
                    cx.spawn_in(window, async move |this, cx| {
                        let prepared = cx
                            .background_executor()
                            .spawn(async move { snapshot.prepare_spine(&control) })
                            .await;
                        let _ = this.update_in(cx, |view, window, cx| {
                            if !view
                                .spine_preparation
                                .as_ref()
                                .is_some_and(|current| Arc::ptr_eq(&current.0, &cancel))
                            {
                                return;
                            }
                            view.spine_preparation = None;
                            if view.editor.active_id() == Some(id) {
                                match prepared {
                                    Ok(snapshot) => {
                                        view.review_spine_export(id, snapshot, window, cx)
                                    }
                                    Err(error) => {
                                        view.set_operation_error(Some(id), error.to_string(), cx)
                                    }
                                }
                            }
                        });
                    })
                    .detach();
                }
                Err(error) => self.set_edit_error(error.to_string(), cx),
            }
            return;
        }
        let format = match command.id {
            CommandId::ExportRuntime => TransferFormat::Runtime,
            CommandId::ExportPsd => TransferFormat::Psd,
            _ => TransferFormat::Cubism,
        };
        let owner = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            if let Err(error) =
                crate::ui::export::ExportForm::open(owner.clone(), id, format, window, cx)
            {
                if let Some(owner) = owner.upgrade() {
                    owner.update(cx, |view, cx| view.set_edit_error(error.to_string(), cx));
                }
            }
        });
    }
    fn review_spine_export(
        &mut self,
        document: DocumentId,
        snapshot: HostedExport,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if snapshot.spine_issues().is_empty() {
            self.pick_export(
                document,
                TransferFormat::Spine,
                snapshot,
                Default::default(),
                window,
                cx,
            );
            return;
        }
        let index = self.editor.document().unwrap().object_index();
        let issues: Vec<_> = snapshot
            .spine_issues()
            .iter()
            .map(|issue| {
                let object = index
                    .objects
                    .iter()
                    .find(|o| o.reference.id == issue.object_id)
                    .map(|o| o.reference.clone());
                (
                    object,
                    format!("{} · {} ({})", issue.code, issue.message, issue.object_id),
                    issue.suggestion,
                )
            })
            .collect();
        let owner = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let mut list = div()
                .id("spine-export-issues")
                .test_support()
                .overflow_y_scroll()
                .max_h(crate::ui::compact::scaled(420., cx))
                .flex()
                .flex_col()
                .gap_3();
            for (i, (object, message, suggestion)) in issues.iter().enumerate() {
                let row = div()
                    .id(gpui_kit::SharedString::from(format!(
                        "spine-export-issue-{i}"
                    )))
                    .test_support()
                    .flex()
                    .flex_col()
                    .child(message.clone())
                    .child(*suggestion);
                if let Some(object) = object {
                    let object = object.clone();
                    let owner = owner.clone();
                    list = list.child(row.cursor_pointer().on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        if let Some(owner) = owner.upgrade() {
                            owner.update(cx, |view, cx| {
                                if view.editor.active_id() != Some(document) {
                                    return;
                                }
                                let result = view.inspect_authoring_object(
                                    document,
                                    object.clone(),
                                    false,
                                    window,
                                    cx,
                                );
                                if result.is_ok() {
                                    view.defer_authoring_location(
                                        document,
                                        object.clone(),
                                        None,
                                        false,
                                        true,
                                        window,
                                        cx,
                                    );
                                }
                                view.complete_edit(result, cx);
                            });
                        }
                    }));
                } else {
                    list = list.child(row);
                }
            }
            dialog
                .title(t!("transfer.spine_issues"))
                .width(crate::ui::compact::scaled(620., cx))
                .child(list)
        });
    }

    pub(crate) fn pick_export(
        &mut self,
        id: DocumentId,
        format: TransferFormat,
        snapshot: HostedExport,
        publish_options: TransferPublishOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(summary) = self.editor.documents().into_iter().find(|d| d.id == id) else {
            return;
        };
        let directory = summary
            .path
            .as_deref()
            .and_then(|p| p.parent())
            .map(PathBuf::from)
            .or_else(|| zipzi_editor_core::platform_paths::user_home().ok())
            .unwrap_or_else(|| std::env::current_dir().expect("file dialog initial directory"));
        let mut suggested = summary
            .title
            .unwrap_or_else(|| t!("project.untitled").into_owned())
            .trim_end_matches(".zipzi")
            .to_string();
        if format == TransferFormat::Psd {
            suggested.push_str(".psd");
        }
        let picker = cx.prompt_for_new_path(&directory, Some(&suggested));
        let modal = self.begin_native_modal(window, cx);
        self.redraw(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = picker.await;
            let destination = match result {
                Ok(Ok(Some(path))) => path,
                other => {
                    let _ = this.update(cx, |view, cx| {
                        modal.finish(view);
                        if !matches!(other, Ok(Ok(None))) {
                            view.set_edit_error(format!("{other:?}"), cx);
                        } else {
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            let activity = this
                .update(cx, |view, cx| {
                    modal.finish(view);
                    view.begin_operation_status(
                        t!("transfer.exporting").into_owned(),
                        Some(destination.clone()),
                        cx,
                    )
                })
                .ok();
            let output = destination.clone();
            let result = cx
                .background_executor()
                .spawn(async move { snapshot.publish(format, &destination, publish_options) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if let Some(activity) = activity {
                    view.finish_task_status(
                        activity,
                        if result.is_ok() {
                            TaskOutcome::Completed
                        } else {
                            TaskOutcome::Failed
                        },
                        cx,
                    );
                }
                match result {
                    Ok(publication) => {
                        if publication.warnings.is_empty() && publication.notices.is_empty() {
                            view.set_status_message(t!("transfer.complete").into_owned(), cx);
                        } else {
                            let warnings = publication
                                .notices
                                .into_iter()
                                .chain(publication.warnings)
                                .collect::<Vec<_>>();
                            let count = warnings.len();
                            view.record_operation_warnings(
                                Some(id),
                                &t!("status.export_warnings"),
                                Some(output),
                                warnings,
                                cx,
                            );
                            view.set_status_message(
                                format!(
                                    "{} · {}",
                                    t!("transfer.complete"),
                                    t!("status.warning_summary", count = count)
                                ),
                                cx,
                            );
                        }
                    }
                    Err(error) => view.set_operation_error(Some(id), error.to_string(), cx),
                }
            });
        })
        .detach();
    }
}
