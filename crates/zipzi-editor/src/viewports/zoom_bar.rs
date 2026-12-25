use crate::{EditorView, t, ui::compact};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, WindowExt,
    button::{Button, ButtonVariants},
    toolbar::{Toolbar, ToolbarGroup},
};
use gpui_kit::{prelude::*, *};
use std::rc::Rc;
use zipzi_editor_core::{CommandId, CommandSource, ControlKind, ViewportBinding};

use super::cursor_preview;

const ZOOM_ACTIONS: [(&str, CommandId, IconName); 3] = [
    ("btn_zoom_out", CommandId::ZoomOut, IconName::Minus),
    ("btn_zoom_in", CommandId::ZoomIn, IconName::Plus),
    ("btn_zoom_fit", CommandId::FitView, IconName::Maximize),
];

type ZoomAction = Rc<dyn Fn(CommandId, &mut Window, &mut App)>;

#[derive(PartialEq)]
pub(crate) struct HeaderState {
    isolation: super::isolation::IsolationHeaderState,
    preview: Option<cursor_preview::PreviewControls>,
    percentage: i32,
    binding: Option<ViewportBinding>,
    zoom_enabled: [bool; 3],
    show_transparency_grid: bool,
    show_warp_deformers: bool,
    show_bone_controls: bool,
    display_enabled: bool,
    show_origin_crosshair: bool,
    origin_crosshair_enabled: bool,
}

pub(super) fn state(
    owner: &EditorView,
    canvas: &super::ViewportSurface,
    modal: bool,
) -> HeaderState {
    // The header can render before the surface adopts the new input mode.
    // Resolve all controls against the editor's current viewport together.
    let editor = &owner.editor;
    let binding = editor.viewport_binding(canvas.viewport);
    let display = canvas.display_options(editor);
    let crosshair = binding.is_some_and(|b| canvas.origin_crosshair_available(owner, b.kind));
    HeaderState {
        isolation: super::isolation::state(owner, binding, modal),
        preview: if editor.supports_physics_preview() {
            cursor_preview::state(editor, modal || editor.is_busy() || binding.is_none())
        } else {
            None
        },
        percentage: (binding
            .and_then(|b| editor.viewport_view(b))
            .unwrap_or_default()
            .zoom
            * 100.0)
            .round() as i32,
        binding,
        zoom_enabled: ZOOM_ACTIONS.map(|(_, id, _)| {
            !modal
                && binding.is_some_and(|b| {
                    editor.command_available(editor.command_for_viewport(
                        id,
                        b,
                        CommandSource::Toolbar,
                    ))
                })
        }),
        show_transparency_grid: display.transparency_grid,
        show_warp_deformers: binding
            .is_some_and(|b| editor.regular_deformers_visible(b, ControlKind::Warp)),
        show_bone_controls: binding
            .is_some_and(|b| editor.regular_deformers_visible(b, ControlKind::Rotation)),
        display_enabled: !modal && binding.is_some(),
        show_origin_crosshair: display.origin_crosshair && crosshair,
        origin_crosshair_enabled: !modal && crosshair,
    }
}

/// One framed control: zoom steps and readout share a surface, fit is its trailing segment.
#[derive(gpui_kit::IntoElement)]
struct ZoomControl {
    percentage: i32,
    enabled: [bool; 3],
    on_action: ZoomAction,
}

impl RenderOnce for ZoomControl {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus_fill = cx.theme().primary.opacity(0.2);
        let mut group = ToolbarGroup::new("canvas-zoom-group")
            .label(t!("dock.zoom_controls"))
            .h_full()
            .gap_0();
        for (index, (id, command, icon)) in ZOOM_ACTIONS.into_iter().enumerate() {
            let on_action = self.on_action.clone();
            group = group.content(
                compact::header_button(Button::new(id))
                    .ghost()
                    .h_full()
                    .w(compact::rem(compact::HEADER_CONTROL))
                    .px_0()
                    .border_0()
                    .rounded_tl(px(0.))
                    .rounded_tr(px(0.))
                    .rounded_bl(px(0.))
                    .rounded_br(px(0.))
                    .when(command == CommandId::FitView, |segment| {
                        segment.border_l_1().border_color(cx.theme().border)
                    })
                    .focus(move |style| style.bg(focus_fill))
                    .icon(icon)
                    .accessibility_label(t!(command.spec().label).into_owned())
                    .tooltip(t!(command.spec().label))
                    .disabled(!self.enabled[index])
                    .on_click(move |_, window, cx| on_action(command, window, cx)),
            );
            if index == 0 {
                group = group.content(
                    div()
                        .id("zoom-percentage")
                        .test_support()
                        .h_full()
                        .min_w(compact::rem(40.))
                        .px(compact::rem(compact::GAP))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(compact::rem(compact::CAPTION))
                        .font_family(".AppleSystemUIFontMonospaced")
                        .child(format!("{}%", self.percentage)),
                );
            }
        }
        div()
            .id("canvas-zoom-controls")
            .test_support()
            .h(compact::rem(compact::HEADER_CONTROL))
            .flex_shrink_0()
            .flex()
            .items_center()
            .rounded(compact::rem(compact::RADIUS))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().button)
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Toolbar::new("canvas-zoom-actions")
                    .h_full()
                    .p_0()
                    .gap_0()
                    .content(group),
            )
    }
}

fn deformer_toggle(
    canvas: Entity<super::ViewportSurface>,
    kind: ControlKind,
    visible: bool,
    enabled: bool,
) -> Button {
    let (id, label, icon): (_, _, &[u8]) = match kind {
        ControlKind::Warp => (
            "btn_warp_deformers",
            "dock.warp_deformers",
            include_bytes!("../../assets/icons/warp-visible.svg"),
        ),
        ControlKind::Rotation => (
            "btn_bone_rotation",
            "editor.show_bone_controls",
            include_bytes!("../../assets/icons/rotation-visible.svg"),
        ),
        ControlKind::Glue => unreachable!("Glue has no deformer display toggle"),
    };
    compact::header_button(compact::toggle(Button::new(id), visible))
        .icon(Icon::default().data(icon))
        .accessibility_label(t!(label).into_owned())
        .tooltip(t!(label))
        .disabled(!enabled)
        .on_click(move |_, window, cx| {
            if window.has_active_dialog(cx) {
                return;
            }
            let surface = canvas.read(cx);
            let Some(owner) = surface.owner.upgrade() else {
                return;
            };
            if owner.read(cx).modal {
                return;
            }
            let Some(binding) = owner.read(cx).editor.viewport_binding(surface.viewport) else {
                return;
            };
            let visible = owner
                .read(cx)
                .editor
                .regular_deformers_visible(binding, kind);
            owner.update(cx, |owner, cx| {
                owner
                    .editor
                    .set_regular_deformers_visible(binding, kind, !visible);
                cx.notify();
            });
            canvas.update(cx, |_, cx| cx.notify());
        })
}

fn toggle_display(
    canvas: &Entity<super::ViewportSurface>,
    window: &mut Window,
    cx: &mut App,
    crosshair: bool,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let surface = canvas.read(cx);
    let Some(owner) = surface.owner.upgrade() else {
        return;
    };
    let state = owner.read(cx);
    let Some(binding) = state.editor.viewport_binding(surface.viewport) else {
        return;
    };
    if state.modal || (crosshair && !surface.origin_crosshair_available(state, binding.kind)) {
        return;
    }
    let mut display = surface.display_options(&state.editor);
    if crosshair {
        display.origin_crosshair = !display.origin_crosshair;
    } else {
        display.transparency_grid = !display.transparency_grid;
    }
    let focus = surface.focus.clone();
    window.focus(&focus, cx);
    owner.update(cx, |owner, _| {
        owner.editor.set_viewport_display(binding, display)
    });
    canvas.update(cx, |_, cx| cx.notify());
}

/// Background and navigation controls belong to this viewport's title bar.
#[derive(gpui_kit::IntoElement)]
pub(super) struct CanvasZoomBar {
    pub owner: Entity<EditorView>,
    pub canvas: Entity<super::ViewportSurface>,
    pub modal: bool,
    pub width: Pixels,
}

impl RenderOnce for CanvasZoomBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = self.owner.read(cx);
        let header = self::state(state, self.canvas.read(cx), self.modal);
        let width = self.width.as_f32() / compact::scale(cx);
        let overflow = width > 0. && width < if header.preview.is_some() { 330. } else { 250. };
        let mut bar = div()
            .id("canvas-zoom-toolbar")
            .test_support()
            .w_full()
            .h_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(compact::rem(compact::GAP));
        let zoom_inside = width > 0. && width < 150.;
        let zoom = (!zoom_inside).then(|| self.zoom(&header));
        bar = if overflow {
            let modal = self.modal;
            bar.child(compact::header_control(
                gpui_kit::component::popover::Popover::new("viewport-options")
                    .trigger(
                        compact::header_button(Button::new("viewport-options-toggle"))
                            .icon(IconName::SlidersHorizontal)
                            .disabled(modal)
                            .tooltip(t!("dock.canvas_display"))
                            .accessibility_label(t!("dock.canvas_display")),
                    )
                    .content(move |_, _, cx| {
                        let header =
                            self::state(self.owner.read(cx), self.canvas.read(cx), self.modal);
                        div()
                            .flex()
                            .items_center()
                            .gap(compact::rem(compact::GAP))
                            .h(compact::rem(compact::HEADER_CONTROL))
                            .child(self.view_controls(&header, cx))
                            .when(zoom_inside, |d| d.child(self.zoom(&header)))
                    }),
            ))
        } else {
            bar.child(self.view_controls(&header, cx))
        };
        bar.child(
            div()
                .id("viewport-header-drag")
                .test_support()
                .h_full()
                .min_w(compact::rem(14.))
                .flex_1(),
        )
        .children(zoom)
    }
}

impl CanvasZoomBar {
    fn view_controls(&self, header: &HeaderState, cx: &mut App) -> AnyElement {
        let isolation = super::isolation::controls(
            self.owner.clone(),
            self.canvas.clone(),
            header.binding,
            header.isolation,
        );
        let preview = header
            .preview
            .map(|preview| cursor_preview::controls(self.owner.downgrade(), preview));
        let background_canvas = self.canvas.clone();
        let origin_canvas = self.canvas.clone();
        let warp_toggle = deformer_toggle(
            self.canvas.clone(),
            ControlKind::Warp,
            header.show_warp_deformers,
            header.display_enabled,
        );
        let bone_toggle = deformer_toggle(
            self.canvas.clone(),
            ControlKind::Rotation,
            header.show_bone_controls,
            header.display_enabled,
        );
        div()
            .flex_shrink_0()
            .h_full()
            .flex()
            .items_center()
            .gap(compact::rem(compact::GAP))
            .text_color(cx.theme().muted_foreground)
            .child(compact::header_control(compact::group(
                "canvas-display-controls",
                t!("dock.canvas_display"),
                Axis::Horizontal,
                vec![
                    warp_toggle,
                    bone_toggle,
                    compact::header_button(compact::toggle(
                        Button::new("btn_transparency_grid"),
                        header.show_transparency_grid,
                    ))
                    .icon(IconName::Grid2x2)
                    .accessibility_label(t!("dock.transparency_grid").into_owned())
                    .tooltip(t!("dock.transparency_grid"))
                    .disabled(!header.display_enabled)
                    .on_click(move |_, window, cx| {
                        toggle_display(&background_canvas, window, cx, false);
                    }),
                    compact::header_button(compact::toggle(
                        Button::new("btn_origin_crosshair"),
                        header.show_origin_crosshair,
                    ))
                    .icon(
                        Icon::default()
                            .data(include_bytes!("../../assets/icons/origin-crosshair.svg")),
                    )
                    .accessibility_label(t!("dock.origin_crosshair").into_owned())
                    .tooltip(t!("dock.origin_crosshair"))
                    .disabled(!header.origin_crosshair_enabled)
                    .on_click(move |_, window, cx| {
                        toggle_display(&origin_canvas, window, cx, true);
                    }),
                ],
            )))
            .child(isolation)
            .children(preview)
            .into_any_element()
    }
    fn zoom(&self, header: &HeaderState) -> ZoomControl {
        let binding = header.binding;
        let owner = self.owner.clone();
        let canvas = self.canvas.clone();
        let on_action: ZoomAction = Rc::new(move |command, window, cx| {
            if window.has_active_dialog(cx) {
                return;
            }
            let Some(binding) = binding else {
                return;
            };
            let state = owner.read(cx);
            let invocation =
                state
                    .editor
                    .command_for_viewport(command, binding, CommandSource::Toolbar);
            if state.modal || !state.editor.command_available(invocation) {
                return;
            }
            let focus = canvas.read(cx).focus.clone();
            window.focus(&focus, cx);
            owner.update(cx, |owner, cx| {
                if let Some(dock) = &mut owner.dock {
                    dock.activate_viewport(canvas.entity_id());
                }
                owner.run_invocation(invocation, window, cx);
            });
        });
        ZoomControl {
            percentage: header.percentage,
            enabled: header.zoom_enabled,
            on_action,
        }
    }
}
