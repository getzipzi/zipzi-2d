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
        if command.id != CommandId::PreflightSpine {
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
        }
        self.spine_preparation = None;
        if matches!(
            command.id,
            CommandId::ExportSpine | CommandId::PreflightSpine
        ) {
            let doc = self.editor.document().unwrap();
            let capture = if command.id == CommandId::PreflightSpine {
                doc.capture_preflight()
            } else {
                doc.capture_export()
            };
            match capture {
                Ok(snapshot) => {
                    let preparation = SpinePreparation::default();
                    let cancel = preparation.0.clone();
                    let control = zipzi_sdk::ConversionControl::from_cancel_flag(cancel.clone());
                    self.spine_preparation = Some(preparation);
                    cx.spawn_in(window, async move |this, cx| {
                        let prepared = cx
                            .background_executor()
                            .spawn(async move {
                                snapshot.prepare_spine(&control).map(|s| {
                                    let report = s.spine_report();
                                    (s, report)
                                })
                            })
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
                                    Ok((snapshot, report)) => view
                                        .review_spine_export(command, snapshot, report, window, cx),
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
        command: Command,
        snapshot: HostedExport,
        report: zipzi_contract::kernel_tasks::ExportPreflightReport,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_kit::component::input::{Input, InputEvent, InputState};
        let document = command.document().unwrap();
        let checking = command.id == CommandId::PreflightSpine;
        let reviewed = report.source;
        let stale = reviewed != self.editor.document().unwrap().view().source();
        if !checking && !stale && report.blocker_count == 0 {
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
        let by_id: std::collections::HashMap<_, _> = index
            .objects
            .iter()
            .map(|o| (o.reference.id.as_str(), o))
            .collect();
        let issues: Vec<_> = report
            .issues
            .iter()
            .map(|issue| {
                let object = by_id.get(issue.object_id.as_str());
                let label = issue
                    .object_name
                    .as_deref()
                    .or_else(|| object.map(|o| o.name.as_str()))
                    .unwrap_or("");
                let message = if label.is_empty() {
                    format!(
                        "{} · {} · {} ({})",
                        issue.code, issue.stage, issue.message, issue.object_id
                    )
                } else {
                    format!(
                        "{} · {} · {} · {} ({})",
                        issue.code, issue.stage, label, issue.message, issue.object_id
                    )
                };
                let mut search = vec![message.to_lowercase(), issue.severity.to_lowercase()];
                for id in &issue.related_ids {
                    search.push(id.to_lowercase());
                    if let Some(related) = by_id.get(id.as_str()) {
                        search.push(related.name.to_lowercase());
                    }
                }
                (
                    object.map(|o| o.reference.clone()),
                    message,
                    issue.suggestion.clone(),
                    search.join(" "),
                )
            })
            .collect();
        let revision = match report.source {
            zipzi_sdk::QuerySource::Published(v) => v.revision.to_string(),
            zipzi_sdk::QuerySource::Draft(d) => format!("{}+{}", d.base.revision, d.sequence),
        };
        let summary = t!(
            "transfer.spine_summary",
            version = report.target_version,
            revision = revision,
            meshes = report.mesh_count,
            clips = report.clip_count,
            count = report.blocker_count
        )
        .into_owned();
        let skipped = report
            .stages
            .iter()
            .filter(|s| s.status == "skipped")
            .map(|s| s.stage.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let filter =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("transfer.spine_filter")));
        let subscription =
            cx.subscribe_in(&filter, window, |_, _, event: &InputEvent, window, _| {
                if matches!(event, InputEvent::Change) {
                    window.refresh();
                }
            });
        let owner = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let current = owner.upgrade().is_some_and(|owner| {
                let editor = &owner.read(cx).editor;
                editor.active_id() == Some(document)
                    && editor
                        .document()
                        .is_some_and(|doc| doc.view().source() == reviewed)
            });
            let mut list = div()
                .id("spine-export-issues")
                .test_support()
                .overflow_y_scroll()
                .max_h(crate::ui::compact::scaled(420., cx))
                .flex()
                .flex_col()
                .gap_3();
            let _subscription = &subscription;
            let query = filter.read(cx).value().trim().to_lowercase();
            if !skipped.is_empty() {
                list = list
                    .child(t!("transfer.spine_skipped", stages = skipped.as_str()).into_owned());
            }
            if !issues.is_empty() {
                list = list.child(Input::new(&filter).id("spine-preflight-filter"));
            }
            if !current {
                let owner = owner.clone();
                let label = if checking || !issues.is_empty() {
                    t!("menu.preflight_spine")
                } else {
                    t!("menu.export_spine")
                };
                list = list.child(t!("transfer.spine_stale")).child(
                    gpui_kit::component::button::Button::new("spine-recheck")
                        .label(label)
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            if let Some(owner) = owner.upgrade() {
                                owner.update(cx, |view, cx| {
                                    if view.editor.active_id() == Some(document) {
                                        view.open_export(command, window, cx);
                                    }
                                });
                            }
                        }),
                );
            }
            for (i, (object, message, suggestion, search)) in issues.iter().enumerate() {
                if !search.contains(&query) {
                    continue;
                }
                let row = div()
                    .id(gpui_kit::SharedString::from(format!(
                        "spine-export-issue-{i}"
                    )))
                    .test_support()
                    .flex()
                    .flex_col()
                    .child(message.clone())
                    .child(suggestion.clone());
                if let Some(object) = object.as_ref().filter(|_| current) {
                    let object = object.clone();
                    let owner = owner.clone();
                    list = list.child(row.cursor_pointer().on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        if let Some(owner) = owner.upgrade() {
                            owner.update(cx, |view, cx| {
                                if view.editor.active_id() != Some(document)
                                    || !view
                                        .editor
                                        .document()
                                        .is_some_and(|doc| doc.view().source() == reviewed)
                                {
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
                .title(if checking || issues.is_empty() {
                    t!("menu.preflight_spine")
                } else {
                    t!("transfer.spine_issues")
                })
                .child(
                    div()
                        .id("spine-preflight-summary")
                        .test_support()
                        .child(summary.clone()),
                )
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
