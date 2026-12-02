use super::*;
use crate::ui::compact;
use gpui_kit::component::{ActiveTheme, Icon};

impl From<&ConstraintKind> for Solver {
    fn from(kind: &ConstraintKind) -> Self {
        match kind {
            ConstraintKind::Ik { .. } => Self::Ik,
            ConstraintKind::Transform { .. } => Self::Transform,
            ConstraintKind::Path { .. } => Self::Path,
            ConstraintKind::Physics(_) => Self::Physics,
        }
    }
}

impl Solver {
    pub(crate) fn icon(self, cx: &App) -> Icon {
        let (svg, dark, light): (&'static [u8], _, _) = match self {
            Self::Ik => (
                include_bytes!("../../../assets/icons/constraint-ik.svg"),
                0xff7042,
                0xbd431b,
            ),
            Self::Transform => (
                include_bytes!("../../../assets/icons/constraint-transform.svg"),
                0x80d9e7,
                0x187b90,
            ),
            Self::Path => (
                include_bytes!("../../../assets/icons/constraint-path.svg"),
                0x55cbd3,
                0x167d87,
            ),
            Self::Physics => (
                include_bytes!("../../../assets/icons/constraint-physics.svg"),
                0x91d9fa,
                0x246fa1,
            ),
        };
        Icon::default()
            .data(svg)
            .size(compact::rem(16.))
            .text_color(gpui::rgb(if cx.theme().is_dark() { dark } else { light }))
    }
    pub(super) fn tree_icon(self, target: bool, cx: &App) -> impl IntoElement {
        div()
            .relative()
            .size(compact::rem(16.))
            .child(self.icon(cx).when(target, |i| {
                i.absolute().top_0().right_0().size(compact::rem(13.))
            }))
            .when(target, |e| {
                e.child(
                    Icon::default()
                        .data(include_bytes!(
                            "../../../assets/icons/constraint-target.svg"
                        ))
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .size(compact::rem(8.))
                        .text_color(cx.theme().foreground),
                )
            })
    }
}
