use super::*;
use crate::ui::compact;
use gpui_kit::component::{Icon, Sizable};

impl From<&ConstraintKind> for Solver {
    fn from(kind: &ConstraintKind) -> Self {
        match kind {
            ConstraintKind::Function { .. } => Self::Function,
            ConstraintKind::Ik { .. } => Self::Ik,
            ConstraintKind::Transform { .. } => Self::Transform,
            ConstraintKind::Path { .. } => Self::Path,
            ConstraintKind::Slider { .. } => Self::Slider,
            ConstraintKind::Physics(_) => Self::Physics,
        }
    }
}

impl Solver {
    pub(crate) fn icon(self) -> Icon {
        let svg: &'static [u8] = match self {
            Self::Function => include_bytes!("../../../assets/icons/constraint-function.svg"),
            Self::Ik => include_bytes!("../../../assets/icons/constraint-ik.svg"),
            Self::Transform => include_bytes!("../../../assets/icons/constraint-transform.svg"),
            Self::Path => include_bytes!("../../../assets/icons/constraint-path.svg"),
            Self::Slider => include_bytes!("../../../assets/icons/constraint-slider.svg"),
            Self::Physics => include_bytes!("../../../assets/icons/constraint-physics.svg"),
        };
        Icon::default().data(svg).xsmall()
    }
    pub(super) fn tree_icon(self, target: bool) -> impl IntoElement {
        div()
            .flex()
            .items_end()
            .when(target, |e| {
                e.child(
                    Icon::default()
                        .data(include_bytes!(
                            "../../../assets/icons/constraint-target.svg"
                        ))
                        .size(compact::rem(6.)),
                )
            })
            .child(self.icon())
    }
}
