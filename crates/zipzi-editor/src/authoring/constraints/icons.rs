use super::*;
use crate::ui::compact;
use gpui_kit::component::Icon;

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
    pub(crate) fn icon(self) -> Icon {
        let svg: &'static [u8] = match self {
            Self::Ik => include_bytes!("../../../assets/icons/constraint-ik.svg"),
            Self::Transform => include_bytes!("../../../assets/icons/constraint-transform.svg"),
            Self::Path => include_bytes!("../../../assets/icons/constraint-path.svg"),
            Self::Physics => include_bytes!("../../../assets/icons/constraint-physics.svg"),
        };
        Icon::default().data(svg).size(compact::rem(16.))
    }
    pub(super) fn tree_icon(self, target: bool) -> impl IntoElement {
        div()
            .relative()
            .size(compact::rem(16.))
            .child(self.icon().when(target, |i| {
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
                        .size(compact::rem(8.)),
                )
            })
    }
}
