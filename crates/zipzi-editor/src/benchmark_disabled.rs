//! Inline hooks for builds without the window benchmark.
use crate::EditorView;
use gpui_kit::{Context, Window};

#[inline(always)]
pub fn init() -> anyhow::Result<()> {
    Ok(())
}

#[inline(always)]
pub fn finish() {}

#[inline(always)]
pub fn start(_: &mut EditorView, _: &mut Window, _: &mut Context<EditorView>) {}

#[inline(always)]
pub fn ignore_native_pointer_event() -> bool {
    false
}

pub(crate) mod parameter_overlay {
    #[inline(always)]
    pub(crate) fn capture<T>(_: u64, read: impl FnOnce() -> T) -> T {
        read()
    }

    #[inline(always)]
    pub(crate) fn ui_span(_: &'static str) {}

    #[inline(always)]
    pub(crate) fn parameter_input() -> &'static str {
        "track"
    }

    #[inline(always)]
    pub(crate) fn track_parameter() -> Option<&'static str> {
        None
    }

    #[inline(always)]
    pub(crate) fn paint_edges() -> bool {
        true
    }

    #[inline(always)]
    pub(crate) fn paint_vertices() -> bool {
        true
    }

    #[inline(always)]
    pub(crate) fn paint_any() -> bool {
        true
    }
}
