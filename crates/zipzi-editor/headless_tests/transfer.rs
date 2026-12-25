use super::{Harness, setup};
use gpui_kit::component::WindowExt;
use gpui_kit::{TestAppContext, test::TestWindowExt};
use zipzi_editor_core::CommandId;
fn settle(cx: &mut TestAppContext) {
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(150));
    cx.run_until_parked();
}
fn open(harness: &Harness, id: CommandId, cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    harness.in_window(cx, |window, cx| {
        window.activate_window();
        harness
            .view
            .update(cx, |view, cx| view.run_command(id, window, cx));
        window.render_frame(cx);
    });
    settle(cx);
}
#[gpui_kit::test]
fn cancel_export_settings_keeps_the_project_unchanged(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let before = harness.view.read_with(cx, |view, _| {
        view.editor.document().unwrap().export_settings()
    });
    open(&harness, CommandId::ExportRuntime, cx);
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx));
        assert!(window.find("export-settings").visible());
        window.click("export-ppu", cx);
        window.press("cmd-a", cx);
        window.input("64", cx);
    });
    settle(cx);
    harness.in_window(cx, |window, cx| {
        window.click("export-cancel", cx);
    });
    settle(cx);
    harness.in_window(cx, |window, cx| {
        assert!(!window.has_active_dialog(cx));
        let doc = harness.document(cx);
        assert_eq!(doc.export_settings(), before);
        assert_eq!(doc.history_lengths(), (0, 0));
    });
}
#[gpui_kit::test]
fn invalid_ppu_blocks_export_and_manual_mode_exposes_canvas(cx: &mut TestAppContext) {
    let harness = setup(cx);
    open(&harness, CommandId::ExportRuntime, cx);
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        window.click("export-manual", cx);
        window.render_frame(cx);
        assert!(window.find("export-width").visible());
        assert!(window.try_find("export-padding-pixels").is_none());
        window.click("export-ppu", cx);
        window.press("cmd-a", cx);
        window.input("0", cx);
    });
    settle(cx);
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        window.press("enter", cx);
    });
    settle(cx);
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(window.has_active_dialog(cx));
        assert_eq!(harness.document(cx).history_lengths(), (0, 0));
        window.click("export-cancel", cx);
    });
    settle(cx);
}
#[gpui_kit::test]
fn continue_remembers_settings_before_native_save_cancellation(cx: &mut TestAppContext) {
    use super::slide_number_input::{press, release, slide};
    use gpui_kit::{point, px};
    let harness = setup(cx);
    open(&harness, CommandId::ExportRuntime, cx);
    assert!(!cx.did_prompt_for_new_path());
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        window.click("export-ppu", cx);
        window.press("cmd-a", cx);
        window.input("64.12345", cx);
        window.blur(cx);
    });
    settle(cx);
    harness.in_window(cx, |window, cx| {
        let origin = window
            .within("export-ppu")
            .find("slide-number-input")
            .bounds()
            .center();
        let end = origin + point(px(16.), px(0.));
        press(window, origin, cx);
        slide(window, end, false, cx);
        release(window, end, cx);
        window.render_frame(cx);
        window.click("export-continue", cx);
    });
    settle(cx);
    assert!(cx.did_prompt_for_new_path());
    harness.view.read_with(cx, |view, _| {
        assert_eq!(
            view.editor
                .document()
                .unwrap()
                .export_settings()
                .pixels_per_unit,
            64.32345
        );
        assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0));
    });
    cx.simulate_new_path_selection(|_| None);
    settle(cx);
    harness.view.read_with(cx, |view, _| {
        assert!(!view.modal);
        assert!(view.feedback.error.is_none());
        assert_eq!(
            view.editor
                .document()
                .unwrap()
                .export_settings()
                .pixels_per_unit,
            64.32345
        );
    });
}
fn open_settings_menu(harness: &Harness, cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    harness.in_window(cx, |window, cx| {
        window.activate_window();
        window.render_frame(cx);
        let action = cx.get_menus().unwrap()[0]
            .items
            .iter()
            .find_map(|item| {
                if let gpui_kit::OwnedMenuItem::Action {
                    name,
                    action,
                    disabled,
                    ..
                } = item
                    && name == "Preferences"
                    && !disabled
                {
                    return Some(action.boxed_clone());
                }
                None
            })
            .expect("Preferences in application menu");
        window.dispatch_action(action, cx);
    });
    settle(cx);
}

#[gpui_kit::test]
fn settings_menu_import_preference_controls_spine_picker_and_survives_reload(
    cx: &mut TestAppContext,
) {
    use crate::settings::Settings;
    use std::fs;
    use zipzi_editor_core::{Document, Editor, UnmarkedAtlasAlpha};
    let harness = setup(cx);
    let dir = harness._config_dir.path();
    let source = dir.join("test.json");
    let raw = [128, 32, 0, 128];
    let tile = zipzi_project::ResourceStore::default()
        .prepare_rgba(1, 1, raw.to_vec().into())
        .unwrap();
    fs::write(dir.join("tile.png"), tile.read_asset().unwrap().bytes).unwrap();
    fs::write(
        dir.join("test.atlas"),
        "tile.png\nsize: 1,1\ntile\nbounds: 0,0,1,1\n",
    )
    .unwrap();
    fs::write(
        &source,
        r#"{
        "skeleton":{"spine":"3.8.99"},"bones":[{"name":"root"}],
        "slots":[{"name":"body","bone":"root","attachment":"tile"}],
        "skins":[{"name":"default","attachments":{"body":{"tile":{"width":16,"height":16}}}}]
    }"#,
    )
    .unwrap();

    harness.update_view(cx, |view, window, cx| {
        view.replace_editor(Editor::empty(), cx);
        view.show_welcome(window, cx);
    });
    settle(cx);
    for (merge, alpha, label, rgba) in [
        (
            false,
            UnmarkedAtlasAlpha::SpineDefault,
            "settings.spine_alpha_default",
            [255, 64, 0, 128],
        ),
        (
            true,
            UnmarkedAtlasAlpha::Straight,
            "settings.spine_alpha_straight",
            raw,
        ),
    ] {
        open_settings_menu(&harness, cx);
        harness.in_window(cx, |window, cx| {
            window.render_frame(cx);
            assert!(window.find("settings-import").visible());
            assert!(window.try_find("settings-project-tab").is_none());
            assert!(window.try_find("settings-export").is_none());
            assert_eq!(window.find("settings-merge-spine").checked(), Some(false));
            let option = gpui_kit::SharedString::from(crate::t!(label).into_owned());
            if merge {
                window.click("settings-merge-spine", cx);
                window
                    .within("settings-spine-alpha")
                    .click(option.clone(), cx);
                window.render_frame(cx);
            }
            assert_eq!(window.find("settings-merge-spine").checked(), Some(merge));
            assert_eq!(
                window.within("settings-spine-alpha").find(option).checked(),
                Some(true),
            );
            let restored = Settings::from_store(
                cx.global::<Settings>().store.clone(),
                cx.keyboard_mapper().as_ref(),
            );
            assert_eq!(restored.import.spine_merge_single_mesh_slots, merge);
            assert_eq!(restored.import.spine_unmarked_atlas_alpha, alpha);
            window.dispatch_action(Box::new(gpui_kit::component::dialog::Cancel), cx);
        });
        settle(cx);
        open(&harness, CommandId::ImportSpine, cx);
        cx.simulate_path_prompt_response(|_| Some(vec![source.clone()]));
        settle(cx);
        harness.view.read_with(cx, |view, _| {
            let document = view.editor.document().unwrap();
            let host = document.runtime_host();
            let runtime = host.read();
            let snapshot = runtime
                .session_read(host.client_id(), document.runtime_session_id())
                .unwrap()
                .snapshot();
            let state = snapshot.document();
            assert_eq!(state.mesh_order().len(), 1);
            assert_eq!(state.slot_order().len(), usize::from(!merge));
            let mesh = state.mesh(&state.mesh_order()[0]).unwrap();
            assert_eq!(mesh.parent(), state.bone_order()[0]);
            let asset = state.asset(&mesh.texture_asset_id).unwrap();
            assert_eq!(
                &*snapshot.resources().read_texture(asset).unwrap().rgba,
                &rgba,
            );
        });
    }
    harness.update_view(cx, |view, window, cx| view.save(false, window, cx));
    let path = dir.join("merged.zipzi");
    cx.simulate_new_path_selection(|_| Some(path.clone()));
    settle(cx);
    let reopened = Document::open(&path).unwrap().skeletal_document();
    assert!(reopened.slot_order().is_empty());
    assert_eq!(
        reopened.mesh(&reopened.mesh_order()[0]).unwrap().parent(),
        reopened.bone_order()[0]
    );
}

#[gpui_kit::test]
fn runtime_preflight_locates_unreferenced_attachment(cx: &mut TestAppContext) {
    let (mut d, assets) = super::document_fixture::sample_document_with_two_layers().unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let plan = d
        .plan_attachment_authoring(zipzi_core::document::AttachmentEdit::Create {
            id: id.clone(),
            path: "unused.bin".into(),
        })
        .unwrap();
    d.execute_attachment_authoring(&plan).unwrap();
    let before = d.history_lengths();
    let h = super::setup_with_document(cx, d, assets);
    open(&h, CommandId::PreflightRuntime, cx);
    h.in_window(cx, |window, cx| {
        window.render_frame(cx);
        window.click("export-issue-0", cx);
    });
    settle(cx);
    h.view.read_with(cx, |view, _| {
        let d = view.editor.document().unwrap();
        let inspected = d.context().inspected.as_ref().unwrap();
        assert_eq!(inspected.id, id);
        assert_eq!(inspected.kind, zipzi_editor_core::ObjectKind::Attachment);
        assert_eq!(d.history_lengths(), before);
    });
}

#[gpui_kit::test]
fn runtime_preflight_lists_multiple_objects_and_locates_a_parameter(cx: &mut TestAppContext) {
    let (mut d, assets) = super::document_fixture::sample_document_with_two_layers().unwrap();
    let [first, _] = ["参数甲", "参数乙"].map(|name| {
        d.create_parameter(zipzi_editor_core::ParameterDraft {
            name: name.into(),
            runtime_id: name.into(),
            ..Default::default()
        })
        .unwrap()
    });
    let before = d.history_lengths();
    let h = super::setup_with_document(cx, d, assets);
    open(&h, CommandId::PreflightRuntime, cx);
    h.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(window.find("preflight-summary").visible());
        assert!(window.find("export-issue-1").visible());
        window.click("preflight-filter", cx);
        window.input("参数甲", cx);
    });
    settle(cx);
    h.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("export-issue-1").is_none());
        window.click("export-issue-0", cx);
    });
    settle(cx);
    assert!(!cx.did_prompt_for_new_path());
    h.view.read_with(cx, |view, _| {
        let d = view.editor.document().unwrap();
        assert_eq!(d.context().inspected.as_ref().unwrap().id, first);
        assert_eq!(d.history_lengths(), before);
    });
}

#[gpui_kit::test]
fn spine_preflight_uses_review_without_requesting_a_destination(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let before = harness
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().history_lengths());
    open(&harness, CommandId::PreflightSpine, cx);
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(window.find("preflight-summary").visible());
        assert_eq!(harness.document(cx).history_lengths(), before);
    });
    assert!(!cx.did_prompt_for_new_path());
}

#[gpui_kit::test]
fn spine_preflight_rechecks_after_the_blocking_mesh_is_deleted(cx: &mut TestAppContext) {
    use zipzi_core::document::{DeletionRequest, DeletionTarget};
    let (document, assets) = super::document_fixture::sample_document_with_binding(true).unwrap();
    let mesh = document.skeletal_document().mesh_order()[0].clone();
    let harness = super::setup_with_document(cx, document, assets);
    cx.update(|cx| cx.set_reduce_motion(true));
    harness.in_window(cx, |window, cx| {
        window.activate_window();
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::PreflightSpine, window, cx);
            let doc = view.editor.document().unwrap();
            let host = doc.runtime_host();
            let client = host.client_id();
            let mut rt = host.write();
            let version = rt
                .session_read(client, doc.runtime_session_id())
                .unwrap()
                .version();
            let draft = rt.begin_draft(client, version).unwrap();
            let (draft, _) = rt
                .batch(client, draft, |cmd| {
                    cmd.edit_deletion(
                        &DeletionRequest {
                            roots: vec![DeletionTarget::Mesh(mesh)],
                            ..Default::default()
                        },
                        Default::default(),
                        &Default::default(),
                    )
                })
                .unwrap();
            rt.publish(client, draft, "Remove mesh").unwrap();
        });
    });
    settle(cx);
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(window.find("export-issue-0").visible());
        window.click("export-issue-0", cx);
        assert!(window.has_active_dialog(cx));
        window.click("recheck", cx);
    });
    settle(cx);
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(window.find("preflight-summary").visible());
        assert!(window.try_find("recheck").is_none());
        assert!(window.try_find("export-issue-0").is_none());
    });
    assert!(!cx.did_prompt_for_new_path());
}

#[gpui_kit::test]
fn stale_spine_export_without_blockers_reexports_from_recheck_button(cx: &mut TestAppContext) {
    let harness = setup(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    harness.in_window(cx, |window, cx| {
        window.activate_window();
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::ExportSpine, window, cx);
            let doc = view.editor.document().unwrap();
            let host = doc.runtime_host();
            let client = host.client_id();
            let mut rt = host.write();
            let version = rt
                .session_read(client, doc.runtime_session_id())
                .unwrap()
                .version();
            let draft = rt.begin_draft(client, version).unwrap();
            let (draft, _) = rt
                .batch(client, draft, |cmd| {
                    cmd.create_part(zipzi_core::Part {
                        id: "11111111-1111-4111-8111-111111111111".into(),
                        runtime_id: "PartBody".into(),
                        name: "body".into(),
                        ..Default::default()
                    })
                })
                .unwrap();
            rt.publish(client, draft, "Add part").unwrap();
        });
    });
    settle(cx);
    assert!(!cx.did_prompt_for_new_path());
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(window.find("preflight-summary").visible());
        assert!(window.find("recheck").visible());
        window.click("recheck", cx);
    });
    settle(cx);
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| None);
    settle(cx);
}

#[gpui_kit::test]
fn spine_export_report_locates_the_blocking_parameter_binding(cx: &mut TestAppContext) {
    let (document, assets) = super::document_fixture::sample_document_with_binding(true).unwrap();
    let snapshot = document.transfer_snapshot().unwrap();
    let row = snapshot
        .spine_issues()
        .iter()
        .position(|d| d.code == "SPINE_MESH_KEYFORMS")
        .unwrap();
    let target = snapshot.spine_issues()[row].object_id.clone();
    let harness = super::setup_with_document(cx, document, assets);
    open(&harness, CommandId::ExportSpine, cx);
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(window.find("export-issues").visible());
        window.click(
            gpui_kit::SharedString::from(format!("export-issue-{row}")),
            cx,
        );
    });
    settle(cx);
    harness.view.read_with(cx, |view, _| {
        assert_eq!(
            view.editor
                .document()
                .unwrap()
                .context()
                .inspected
                .as_ref()
                .unwrap()
                .id,
            target
        );
    });
}

#[gpui_kit::test]
fn function_upgrade_offers_a_copy_and_keeps_the_original_on_cancel(cx: &mut TestAppContext) {
    check_function_upgrade(
        cx,
        48,
        include_bytes!("../../../fixtures/function/legacy/blink-v48.zipzi"),
    );
}

#[gpui_kit::test]
fn function_fixtures_open_without_an_upgrade_prompt(cx: &mut TestAppContext) {
    for bytes in [
        include_bytes!("../../../fixtures/function/calls/shared-v53.zipzi").as_slice(),
        include_bytes!("../../../fixtures/function/calls/blink-v53.zipzi"),
        include_bytes!("../../../fixtures/function/controls/joy-v53.zipzi"),
        include_bytes!("../../../fixtures/function/playback/strands-v53.zipzi"),
        include_bytes!("../../../fixtures/function/scalar/grid-v53.zipzi"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("current.zipzi");
        std::fs::write(&path, bytes).unwrap();
        let h =
            super::setup_with_document(cx, zipzi_editor_core::Document::open(&path).unwrap(), dir);
        h.view.read_with(cx, |view, _| {
            assert_eq!(
                view.editor
                    .pending_project_upgrade(view.editor.active_id().unwrap()),
                None
            );
        });
    }
}

fn check_function_upgrade(cx: &mut TestAppContext, version: u64, bytes: &[u8]) {
    use std::fs;
    use zipzi_editor_core::Document;
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("blink.zipzi");
    let copy = dir.path().join("copy.zipzi");
    fs::write(&original, bytes).unwrap();
    let h = super::setup_with_document(cx, Document::open(&original).unwrap(), dir);
    let host = h.view.read_with(cx, |view, _| view.editor.runtime_host());
    let io = host.read().project_io().clone();
    let save = |cx: &mut TestAppContext| {
        h.update_view(cx, |view, window, cx| view.save(false, window, cx));
        settle(cx);
    };
    h.view.read_with(cx, |view, _| {
        assert_eq!(
            view.editor
                .pending_project_upgrade(view.editor.active_id().unwrap()),
            Some((version, zipzi_project::codec::CURRENT_DOCUMENT_VERSION))
        );
        assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
    });
    save(cx);
    cx.simulate_prompt_answer("Cancel");
    settle(cx);
    assert_eq!(fs::read(&original).unwrap(), bytes);
    save(cx);
    cx.simulate_prompt_answer("Save a Copy");
    settle(cx);
    cx.simulate_new_path_selection(|_| Some(copy.clone()));
    settle(cx);
    assert_eq!(fs::read(&original).unwrap(), bytes);
    assert_eq!(
        io.load(&copy, || true).unwrap().document_version,
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
    h.view.read_with(cx, |view, _| {
        assert_eq!(
            view.editor
                .pending_project_upgrade(view.editor.active_id().unwrap()),
            None
        );
        assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
        assert_eq!(
            view.editor.document().unwrap().path(),
            Some(copy.canonicalize().unwrap().as_path())
        );
        assert!(!view.modal);
    });
    save(cx);
    assert_eq!(
        io.load(&copy, || true).unwrap().document_version,
        zipzi_project::codec::CURRENT_DOCUMENT_VERSION
    );
}
