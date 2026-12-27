//! Editor UI integration tests using GPUI's headless window.

mod animation;
mod animation_authoring;
mod animation_clipboard;
mod animation_panels;
mod application_menu;
mod authoring;
mod authoring_coordination;
mod canvas;
mod command_targets;
mod compact_popups;
mod compact_ui;
mod context_menu;
mod deformation_creation;
mod docking_tabs;
mod hierarchy;
mod input_routing;
mod manual_mesh;
mod mesh_generation;
mod mesh_properties;
mod multi_mesh_edit;
mod palette_commands;
mod palette_move_to;
mod palette_steps;
mod panel_toolbar;
mod parameter_creation;
mod parameter_groups;
mod parameter_management;
mod parameter_navigation;
mod parameters;
mod physics;
mod project_import;
mod properties;
mod recent_files;
mod runtime_host;
mod scene_creation;
mod scene_creation_commands;
mod scrollbars;
mod shortcuts;
mod slide_number_input;
mod sorting;
mod status_feedback;
mod status_problems;
mod texture;
mod themes;
mod timeline;
mod timeline_navigation;
mod timeline_regressions;
mod titlebar;
mod tooltips;
mod transfer;
mod tree_selection;
mod ui_performance;
mod updates;
mod welcome;
mod workspaces;

use crate::{EditorView, actions, i18n, settings};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, TestAppContext, WindowBounds, WindowOptions,
    point, px, size,
};
use zipzi_editor_core::{ConfigStore, Document, Editor};

pub(crate) use crate::test_fixture as document_fixture;

pub(crate) struct Harness {
    pub(crate) window: AnyWindowHandle,
    pub(crate) view: Entity<EditorView>,
    _config_dir: tempfile::TempDir,
    _assets: tempfile::TempDir,
}

impl Harness {
    /// Run within this test's window. The caller controls rendering and task scheduling.
    #[track_caller]
    fn in_window<T>(
        &self,
        cx: &mut TestAppContext,
        run: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App) -> T,
    ) -> T {
        cx.update_window(self.window, |_, window, cx| run(window, cx))
            .expect("test window closed")
    }

    #[track_caller]
    fn update_view<T>(
        &self,
        cx: &mut TestAppContext,
        run: impl FnOnce(
            &mut EditorView,
            &mut gpui_kit::Window,
            &mut gpui_kit::Context<EditorView>,
        ) -> T,
    ) -> T {
        self.in_window(cx, |window, cx| {
            self.view.update(cx, |view, cx| run(view, window, cx))
        })
    }

    fn editor<'a>(&self, cx: &'a gpui_kit::App) -> &'a Editor {
        &self.view.read(cx).editor
    }

    #[track_caller]
    fn document<'a>(&self, cx: &'a gpui_kit::App) -> &'a Document {
        self.editor(cx).document().expect("test document closed")
    }
}

fn setup(cx: &mut TestAppContext) -> Harness {
    let (document, assets) = document_fixture::sample_document_with_two_layers().unwrap();
    setup_with_document(cx, document, assets)
}

pub(crate) fn setup_with_document(
    cx: &mut TestAppContext,
    document: Document,
    assets: tempfile::TempDir,
) -> Harness {
    let mut editor = Editor::from_document(document);
    editor.enter_setup(editor.active_id().unwrap()).unwrap();
    setup_with_editor(cx, editor, assets)
}

/// Use a stored shape as the write target and restore the object being inspected.
fn setup_character_document(
    cx: &mut TestAppContext,
    document: Document,
    assets: tempfile::TempDir,
) -> Harness {
    let axis = document.parameters()[0].id.clone();
    let object = document.context().selection.clone();
    let mut editor = Editor::from_document(document);
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, &axis).unwrap();
    if let Some(object) = object {
        editor.inspect_authoring_object(id, object).unwrap();
    }
    setup_with_editor(cx, editor, assets)
}

pub(crate) fn setup_function_document(
    cx: &mut TestAppContext,
    document: Document,
    assets: tempfile::TempDir,
) -> Harness {
    setup_with_editor(cx, Editor::from_document(document), assets)
}

fn setup_with_editor(
    cx: &mut TestAppContext,
    mut editor: Editor,
    assets: tempfile::TempDir,
) -> Harness {
    // Model-authoring fixtures exercise the saved modeling arrangement.
    editor
        .set_workspace(zipzi_editor_core::LayoutTemplate::Modeling)
        .unwrap();
    i18n::activate(Some("en"));
    let config_dir = tempfile::tempdir().unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(settings::Settings::from_store(
            ConfigStore::new(config_dir.path()),
            cx.keyboard_mapper().as_ref(),
        ));
        cx.global_mut::<settings::Settings>().layouts.active = editor.layout_id();
        actions::init(cx);
        crate::theme::init(cx);
    });

    let (window, view) = cx.update(|cx| {
        crate::host::open_test_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(1100.), px(740.)),
                ))),
                ..crate::workspace::title_bar::window_options()
            },
            cx,
            |window, cx| cx.new(|cx| EditorView::new(window, cx)),
        )
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |view, cx| {
            view.replace_editor(editor, cx);
            cx.notify();
        });
        gpui_kit::test::TestWindowExt::render_frame(window, cx);
    })
    .unwrap();
    Harness {
        window,
        view,
        _config_dir: config_dir,
        _assets: assets,
    }
}
mod animation_management;
mod business_authoring;
mod ordinary_binding;

/// Wait for the source-bound background plan before interacting with its review.
fn settle_object_deletion(h: &Harness, cx: &mut TestAppContext) {
    use gpui_kit::test::{TestAppContextExt as _, TestWindowExt as _};
    // These checks exercise actions, not the dialog's animated size transition.
    cx.update(|cx| cx.set_reduce_motion(true));
    let executor = cx.foreground_executor().clone();
    executor.block_test(
        cx.wait_for(h.window, std::time::Duration::from_secs(2), |window, _| {
            window.try_find("tree-deletion-dialog").is_none()
                // An expired source has no report, but planning has still ended.
                || (window.try_find("deletion-planning").is_none()
                    && window.try_find("tree-deletion-submit").is_some())
        }),
    );
    // The result also notifies the independently rendered confirmation footer.
    cx.run_until_parked();
    h.in_window(cx, |window, cx| window.render_frame(cx));
}

fn click_popup_item(window: &mut gpui_kit::Window, index: usize, cx: &mut gpui_kit::App) {
    use gpui_kit::test::TestWindowExt;
    if !window.within("popup-menu").find(index).visible() {
        use gpui_kit::{ScrollDelta, point, px};
        window.scroll(
            "popup-menu",
            ScrollDelta::Pixels(point(px(0.), px(-1000.))),
            cx,
        );
        window.render_frame(cx);
    }
    window.within("popup-menu").click(index, cx);
}

fn create_panel_object(
    window: &mut gpui_kit::Window,
    button: &str,
    index: usize,
    cx: &mut gpui_kit::App,
) {
    use gpui_kit::test::TestWindowExt;
    window.click(button.to_owned(), cx);
    window.render_frame(cx);
    assert!(
        window.try_find("popup-menu").is_some(),
        "{button} did not open item {index}; disabled: {:?}",
        window.find(button.to_owned()).disabled()
    );
    window.within("popup-menu").click(index, cx);
    window.render_frame(cx);
}
