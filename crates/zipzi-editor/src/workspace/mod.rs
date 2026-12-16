pub(super) mod application_menu;
mod controls;
pub mod status_bar;
pub mod title_bar;

pub use title_bar::render_title_bar;

#[cfg(any(test, all(feature = "test-support", target_os = "macos")))]
pub(crate) fn choose_layout(window: &mut gpui_kit::Window, item: &str, cx: &mut gpui_kit::App) {
    use gpui_kit::test::TestWindowExt;
    window.simulate_next_frame(cx);
    window.click("workspace-layout-menu", cx);
    window.render_frame(cx);
    window
        .within("workspace-titlebar")
        .within("popup-menu")
        .hover(0usize, cx);
    window.render_frame(cx);
    window.click(item.to_owned(), cx);
}
