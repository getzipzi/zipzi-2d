use crate::{EditorView, t, ui::compact};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, WindowExt,
    button::{Button, ButtonVariants},
    toolbar::{Toolbar, ToolbarGroup},
};
use gpui_kit::{prelude::*, *};
use std::rc::Rc;
use zipzi_editor_core::{CommandId, ControlKind, ViewportKind};

use super::cursor_preview;

const ZOOM_ACTIONS: [(&str, CommandId, IconName); 3] = [
    ("btn_zoom_out", CommandId::ZoomOut, IconName::Minus),
    ("btn_zoom_in", CommandId::ZoomIn, IconName::Plus),
    ("btn_zoom_fit", CommandId::FitView, IconName::Maximize),
];

type ZoomAction = Rc<dyn Fn(CommandId, &mut Window, &mut App)>;

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct HeaderState {
    isolation: Option<super::isolation::IsolationHeaderState>,
    preview: Option<cursor_preview::PreviewControls>,
    percentage: i32,
    zoom_enabled: [bool; 3],
    show_transparency_grid: bool,
    show_onion_skin: bool,
    onion_skin_enabled: bool,
    show_warp_deformers: bool,
    show_bone_controls: bool,
    deformers_enabled: bool,
    background_enabled: bool,
    show_origin_crosshair: bool,
    origin_crosshair_enabled: bool,
}

pub(super) fn state(
    owner: &EditorView,
    canvas: &super::ViewportSurface,
    modal: bool,
) -> HeaderState {
    let display = canvas.display_options(&owner.editor);
    HeaderState {
        isolation: super::isolation::state(owner, canvas, modal),
        preview: if canvas.kind() == ViewportKind::Animation {
            cursor_preview::state(
                &owner.editor,
                modal || owner.editor.is_busy() || canvas.binding(&owner.editor).is_none(),
            )
        } else {
            None
        },
        percentage: (canvas
            .binding(&owner.editor)
            .and_then(|binding| owner.editor.viewport_view(binding))
            .unwrap_or_default()
            .zoom
            * 100.0)
            .round() as i32,
        zoom_enabled: ZOOM_ACTIONS.map(|(_, command, _)| {
            !modal
                && owner.editor.command_available(canvas.command(
                    &owner.editor,
                    command,
                    zipzi_editor_core::CommandSource::Toolbar,
                ))
        }),
        show_transparency_grid: display.transparency_grid,
        show_onion_skin: display.onion_skin,
        onion_skin_enabled: !modal
            && canvas.binding(&owner.editor).is_some_and(|binding| {
                binding.kind == ViewportKind::Animation && !owner.editor.is_busy()
            }),
        show_warp_deformers: canvas
            .binding(&owner.editor)
            .is_some_and(|b| owner.editor.regular_deformers_visible(b, ControlKind::Warp)),
        show_bone_controls: canvas.binding(&owner.editor).is_some_and(|b| {
            owner
                .editor
                .regular_deformers_visible(b, ControlKind::Rotation)
        }),
        deformers_enabled: !modal && canvas.binding(&owner.editor).is_some(),
        background_enabled: !modal && canvas.binding(&owner.editor).is_some(),
        show_origin_crosshair: display.origin_crosshair && canvas.origin_crosshair_available(owner),
        origin_crosshair_enabled: !modal
            && canvas.binding(&owner.editor).is_some()
            && canvas.origin_crosshair_available(owner),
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
            let Some(binding) = surface.binding(&owner.read(cx).editor) else {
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum DisplayToggle {
    TransparencyGrid,
    OriginCrosshair,
    OnionSkin,
}

fn toggle_display(
    canvas: &Entity<super::ViewportSurface>,
    window: &mut Window,
    cx: &mut App,
    option: DisplayToggle,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let surface = canvas.read(cx);
    let Some(owner) = surface.owner.upgrade() else {
        return;
    };
    let state = owner.read(cx);
    if state.modal
        || (option == DisplayToggle::OriginCrosshair && !surface.origin_crosshair_available(state))
        || (option == DisplayToggle::OnionSkin
            && !surface.binding(&state.editor).is_some_and(|binding| {
                binding.kind == ViewportKind::Animation && !state.editor.is_busy()
            }))
    {
        return;
    }
    let Some(binding) = surface.binding(&state.editor) else {
        return;
    };
    let mut display = surface.display_options(&state.editor);
    match option {
        DisplayToggle::OriginCrosshair => display.origin_crosshair = !display.origin_crosshair,
        DisplayToggle::TransparencyGrid => display.transparency_grid = !display.transparency_grid,
        DisplayToggle::OnionSkin => display.onion_skin = !display.onion_skin,
    }
    let focus = surface.focus.clone();
    window.focus(&focus, cx);
    owner.update(cx, |owner, _cx| {
        owner.editor.set_viewport_display(binding, display);
        if option == DisplayToggle::OnionSkin {
            owner.request_preview();
        }
    });
    canvas.update(cx, |_, cx| cx.notify());
}

/// Background and navigation controls belong to this viewport's title bar.
#[derive(gpui_kit::IntoElement)]
pub(super) struct CanvasZoomBar {
    pub owner: Entity<EditorView>,
    pub canvas: Entity<super::ViewportSurface>,
    pub modal: bool,
}

impl RenderOnce for CanvasZoomBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = self.owner.read(cx);
        let header = self::state(state, self.canvas.read(cx), self.modal);
        let isolation = header.isolation.map(|header| {
            super::isolation::controls(self.owner.clone(), self.canvas.clone(), header)
        });
        let preview = header
            .preview
            .map(|preview| cursor_preview::controls(self.owner.downgrade(), preview));
        let background_canvas = self.canvas.clone();
        let origin_canvas = self.canvas.clone();
        let onion_canvas = self.canvas.clone();
        let warp_toggle = deformer_toggle(
            self.canvas.clone(),
            ControlKind::Warp,
            header.show_warp_deformers,
            header.deformers_enabled,
        );
        let bone_toggle = deformer_toggle(
            self.canvas.clone(),
            ControlKind::Rotation,
            header.show_bone_controls,
            header.deformers_enabled,
        );
        let commands = ZOOM_ACTIONS.map(|(_, id, _)| {
            self.canvas.read(cx).command(
                &state.editor,
                id,
                zipzi_editor_core::CommandSource::Toolbar,
            )
        });
        let owner = self.owner;
        let canvas = self.canvas;
        let on_action: ZoomAction = Rc::new(move |command, window, cx| {
            if window.has_active_dialog(cx) {
                return;
            }
            let Some(invocation) = commands
                .iter()
                .find(|invocation| invocation.id == command)
                .copied()
            else {
                return;
            };
            let state = owner.read(cx);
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
        div()
            .id("canvas-zoom-toolbar")
            .test_support()
            .w_full()
            .h_full()
            .min_w_0()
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
                    .disabled(!header.background_enabled)
                    .on_click(move |_, window, cx| {
                        toggle_display(
                            &background_canvas,
                            window,
                            cx,
                            DisplayToggle::TransparencyGrid,
                        );
                    }),
                    compact::header_button(compact::toggle(
                        Button::new("btn_onion_skin"),
                        header.show_onion_skin,
                    ))
                    .icon(IconName::Layers)
                    .accessibility_label(t!("dock.frame_ghosts").into_owned())
                    .tooltip(t!("dock.frame_ghosts"))
                    .disabled(!header.onion_skin_enabled)
                    .on_click(move |_, window, cx| {
                        toggle_display(&onion_canvas, window, cx, DisplayToggle::OnionSkin);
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
                        toggle_display(&origin_canvas, window, cx, DisplayToggle::OriginCrosshair);
                    }),
                ],
            )))
            .children(isolation)
            .children(preview)
            .child(div().flex_1().min_w_0())
            .child(ZoomControl {
                percentage: header.percentage,
                enabled: header.zoom_enabled,
                on_action,
            })
    }
}
