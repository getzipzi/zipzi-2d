use crate::{EditorView, t, ui::compact};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, Selectable, Sizable,
    button::{Button, ButtonCustomVariant, ButtonVariants},
    separator::Separator,
};
use gpui_kit::{prelude::*, *};
use zipzi_editor_core::CommandId;

mod notch;
pub(super) use notch::{Notch, PRIMARY, SECONDARY};

/// Shared viewport appearance; callers retain their existing button dimensions.
pub(super) fn button_style(button: Button, cx: &App) -> Button {
    let selected = button.is_selected();
    let crate::theme::ToolbarPalette {
        surface,
        hovered,
        pressed,
    } = crate::theme::toolbar_colors(cx);
    button
        .when(!selected, |button| {
            button
                .custom(
                    ButtonCustomVariant::new(cx)
                        .color(cx.theme().border)
                        .hover(hovered.opacity(0.95))
                        .active(pressed.opacity(0.95))
                        .foreground(cx.theme().foreground),
                )
                .border_color(cx.theme().border)
                .bg(surface.opacity(0.85))
        })
        .when(selected, |button| {
            button.bg(cx.theme().button_primary.opacity(0.85))
        })
        .border_1()
}

#[derive(Clone, Copy)]
pub(crate) enum ToolbarIcon {
    Named(IconName),
    Svg(&'static [u8]),
}

impl From<IconName> for ToolbarIcon {
    fn from(icon: IconName) -> Self {
        Self::Named(icon)
    }
}

impl ToolbarIcon {
    fn render(self) -> Icon {
        match self {
            Self::Named(icon) => Icon::new(icon),
            Self::Svg(data) => Icon::default().data(data),
        }
    }
}

/// One button's appearance and behavior. Items render in registration order.
#[derive(Clone, Copy)]
pub(crate) struct ToolbarItemConfig {
    pub id: &'static str,
    pub icon: ToolbarIcon,
    pub command: CommandId,
}

#[derive(Default)]
pub(crate) struct ToolbarRegistry {
    items: Vec<ToolbarItemConfig>,
}

impl ToolbarRegistry {
    pub(super) fn items(&self) -> Vec<ToolbarItemConfig> {
        self.items.clone()
    }

    pub(crate) fn selection() -> Self {
        let mut registry = Self::default();
        for item in [
            ToolbarItemConfig {
                id: "tool_select",
                icon: IconName::MousePointer.into(),
                command: CommandId::SelectTool,
            },
            ToolbarItemConfig {
                id: "tool_lasso",
                icon: IconName::Lasso.into(),
                command: CommandId::LassoTool,
            },
        ] {
            registry.register(item).unwrap();
        }
        registry
    }

    fn weight_item() -> ToolbarItemConfig {
        ToolbarItemConfig {
            id: "tool_bone_weights",
            icon: ToolbarIcon::Svg(include_bytes!("../../assets/icons/bone-weights.svg")),
            command: CommandId::BoneWeightsTool,
        }
    }

    pub(crate) fn with_defaults() -> Self {
        let mut registry = Self::selection();
        for item in [
            ToolbarItemConfig {
                id: "tool_brush_select",
                icon: ToolbarIcon::Svg(include_bytes!("../../assets/icons/brush-select.svg")),
                command: CommandId::BrushSelectTool,
            },
            ToolbarItemConfig {
                id: "tool_manual_mesh",
                icon: ToolbarIcon::Svg(include_bytes!("../../assets/icons/mesh-edit.svg")),
                command: CommandId::ManualMesh,
            },
            ToolbarItemConfig {
                id: "tool_glue",
                icon: ToolbarIcon::Svg(include_bytes!("../../assets/icons/glue-weights.svg")),
                command: CommandId::GlueTool,
            },
            Self::weight_item(),
            ToolbarItemConfig {
                id: "draw-bone-chain",
                icon: ToolbarIcon::Svg(include_bytes!("../../assets/icons/draw-bone-chain.svg")),
                command: CommandId::DrawBoneChain,
            },
        ] {
            registry.register(item).unwrap();
        }
        registry
    }

    pub(crate) fn register(&mut self, item: ToolbarItemConfig) -> Result<(), &'static str> {
        if self
            .items
            .iter()
            .any(|registered| registered.id == item.id || registered.command == item.command)
        {
            return Err("toolbar item id is already registered");
        }
        self.items.push(item);
        Ok(())
    }
}

/// Canvas-owned overlay; tool configuration follows the canvas when docked.
#[derive(gpui_kit::IntoElement)]
pub(super) struct CanvasToolbar {
    pub owner: Entity<EditorView>,
    pub canvas: Entity<super::ViewportSurface>,
    pub modal: bool,
    pub items: Vec<ToolbarItemConfig>,
}

pub(super) fn attached_button(button: Button, shape: Notch, cx: &App) -> Button {
    let selected = button.is_selected();
    button_style(button, cx)
        .when(!selected, |button| button.bg(transparent_black()))
        .border_0()
        .rounded(compact::scaled(shape.button_radius, cx))
}

pub(super) fn secondary_icon_button(button: Button, cx: &App) -> Button {
    attached_button(button, SECONDARY, cx)
        .xsmall()
        .w(compact::rem(SECONDARY.button_size))
        .h(compact::rem(SECONDARY.button_size))
        .min_w(compact::rem(SECONDARY.button_size))
        .px(compact::rem(3.))
        .flex_shrink_0()
}

impl RenderOnce for CanvasToolbar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            owner,
            canvas,
            modal,
            mut items,
        } = self;
        let view = owner.read(cx);
        if let Some(binding) = canvas.read(cx).binding(&view.editor)
            && matches!(
                view.editor.edit_target(),
                zipzi_editor_core::EditTarget::Setup
                    | zipzi_editor_core::EditTarget::Character
                    | zipzi_editor_core::EditTarget::Motion
            )
            && view.editor.active_tool() == zipzi_editor_core::ToolId::Select
            && !view.editor.manual_active()
            && !view.editor.bone_chain_active_for(binding)
            && (view.editor.bone_transform(binding).is_some()
                || view
                    .editor
                    .workspace_selection()
                    .last()
                    .is_some_and(|o| o.kind == zipzi_editor_core::ObjectKind::Bone))
        {
            items.extend([
                ToolbarItemConfig {
                    id: "bone-translate",
                    command: CommandId::BoneTranslate,
                    icon: IconName::Move.into(),
                },
                ToolbarItemConfig {
                    id: "bone-rotate",
                    command: CommandId::BoneRotate,
                    icon: IconName::RotateCw.into(),
                },
                ToolbarItemConfig {
                    id: "bone-scale",
                    command: CommandId::BoneScale,
                    icon: IconName::Maximize.into(),
                },
                ToolbarItemConfig {
                    id: "bone-shear",
                    command: CommandId::BoneShear,
                    icon: ToolbarIcon::Svg(include_bytes!("../../assets/icons/track-shear.svg")),
                },
            ]);
        }
        let mut tools = gpui_kit::component::toolbar::ToolbarGroup::new("canvas-tools")
            .label(t!("editor.panel_toolbar_actions"))
            .flex_col()
            .gap(compact::rem(1.));
        for (index, item) in items.into_iter().enumerate() {
            let command = item.command;
            // Mesh tools and bone tools each start a new section after selection.
            if index > 0
                && matches!(
                    command,
                    CommandId::ManualMesh | CommandId::BoneWeightsTool | CommandId::BoneTranslate
                )
            {
                tools = tools.content(
                    Separator::horizontal()
                        .w(compact::rem(16.))
                        .h(compact::rem(5.)),
                );
            }
            let invocation = canvas.read(cx).command(
                &view.editor,
                command,
                zipzi_editor_core::CommandSource::Toolbar,
            );
            let state = view.editor.command_state(invocation);
            let selected = state.checked;
            let enabled = !modal && state.enabled;
            let owner = owner.clone();
            let canvas = canvas.clone();
            let label = t!(command.spec().label).into_owned();
            let function = !matches!(
                view.editor.edit_target(),
                zipzi_editor_core::EditTarget::Setup | zipzi_editor_core::EditTarget::SetupWeights
            );
            let hint = crate::i18n::shortcut_hint(match command {
                CommandId::BrushSelectTool
                    if view.editor.editing_context()
                        == Some(zipzi_editor_core::EditingContext::Animation) =>
                {
                    "editor.tool_function_brush_hint"
                }
                CommandId::DrawBoneChain | CommandId::ManualMesh | CommandId::GlueTool
                    if function =>
                {
                    "editor.tool_setup_required"
                }
                CommandId::SelectTool => "editor.tool_select_hint",
                CommandId::LassoTool => "editor.tool_lasso_hint",
                CommandId::BrushSelectTool => "editor.tool_brush_select_hint",
                CommandId::DrawBoneChain if !state.enabled => "editor.draw_bone_chain_unavailable",
                CommandId::DrawBoneChain => "editor.draw_bone_chain_hint",
                CommandId::GlueStitch
                    if state.disabled_reason
                        == Some(zipzi_editor_core::CommandDisabledReason::RequiresTwoMeshes) =>
                {
                    "editor.glue_select_two_meshes"
                }
                CommandId::GlueStitch => "editor.glue_stitch_intro",
                CommandId::BoneWeightsTool => "editor.tool_bone_weights_hint",
                CommandId::GlueTool => "editor.tool_glue_hint",
                CommandId::ManualMesh => "editor.manual_mesh_edit_hint",
                _ => command.spec().label,
            });
            let tooltip = if command.bone_transform().is_some() {
                let arrows = if command == CommandId::BoneRotate {
                    "←↑ +1°   →↓ −1°"
                } else {
                    "←→ X   ↑↓ Y"
                };
                format!("{label}\n{arrows}")
            } else if matches!(
                command,
                CommandId::DrawBoneChain | CommandId::BoneWeightsTool
            ) {
                format!("{label}\n{hint}")
            } else {
                hint
            };
            tools = tools.content(
                compact::toggle(Button::new(item.id), selected)
                    .xsmall()
                    .w(compact::rem(PRIMARY.button_size))
                    .h(compact::rem(PRIMARY.button_size))
                    .min_w(compact::rem(PRIMARY.button_size))
                    .map(|button| attached_button(button, PRIMARY, cx))
                    .icon(item.icon.render())
                    .accessibility_label(label)
                    .tooltip(crate::keybindings::tool_hint(
                        command,
                        view.editor.edit_target(),
                        tooltip,
                        cx,
                    ))
                    .disabled(!enabled)
                    .on_click(move |_, window, cx| {
                        let id = canvas.entity_id();
                        let focus = canvas.read(cx).focus.clone();
                        window.focus(&focus, cx);
                        owner.update(cx, |view, _| {
                            if let Some(dock) = &mut view.dock {
                                dock.activate_viewport(id);
                            }
                        });
                        owner.update(cx, |view, cx| view.run_invocation(invocation, window, cx));
                    }),
            );
        }
        if let Some(action) = super::edit_target::pose_action(&owner, canvas.read(cx), modal, cx) {
            tools = tools.content(
                attached_button(action, PRIMARY, cx)
                    .xsmall()
                    .w(compact::rem(PRIMARY.button_size))
                    .h(compact::rem(PRIMARY.button_size)),
            );
        }
        div()
            .id("canvas-toolbar")
            .test_support()
            .absolute()
            .top(compact::rem(8.))
            .left_0()
            .px(compact::rem(PRIMARY.inset))
            .py(compact::rem(PRIMARY.end_padding()))
            .occlude()
            .flex()
            .flex_col()
            .items_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .child(PRIMARY.background(cx))
            .child(tools)
    }
}

/// The shared top-attached secondary toolbar, used by each editing context.
pub(super) fn secondary_bar(id: &'static str, content: impl IntoElement, cx: &App) -> AnyElement {
    let clearance = compact::rem(PRIMARY.button_size + 2. * PRIMARY.inset + 2.);
    div()
        .absolute()
        .top_0()
        .left(clearance)
        .right_0()
        .flex()
        .justify_center()
        .child(
            div()
                .id(id)
                .test_support()
                .relative()
                .flex_shrink_0()
                .min_w_0()
                .max_w_full()
                .px(compact::rem(SECONDARY.end_padding()))
                .py(compact::rem(SECONDARY.inset))
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                .child(SECONDARY.background(cx))
                .child(content),
        )
        // Balance the primary toolbar, yielding this space first on narrow canvases.
        .child(div().w(clearance).min_w_0())
        .into_any_element()
}

/// Expanded tool settings use the same top attachment and single alpha mask.
pub(crate) fn generation_bar(content: impl IntoElement, cx: &App) -> impl IntoElement {
    div()
        .id("mesh-generation-panel")
        .test_support()
        .relative()
        .w(compact::rem(440.))
        .max_w_full()
        .min_w_0()
        .px(compact::rem(10.))
        .py(compact::rem(6.))
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
        .child(SECONDARY.background(cx))
        .child(content)
}
