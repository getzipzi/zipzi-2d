use super::compact;
use gpui_kit::component::{
    Disableable, Icon, Sizable,
    button::{Button, ButtonVariants},
};
use gpui_kit::{ElementId, Styled};
use rust_i18n::t;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyframeMark {
    NoTrack,
    BetweenKeys,
    AtPlayhead,
}

impl From<Option<bool>> for KeyframeMark {
    fn from(key_at_head: Option<bool>) -> Self {
        match key_at_head {
            None => Self::NoTrack,
            Some(false) => Self::BetweenKeys,
            Some(true) => Self::AtPlayhead,
        }
    }
}

impl KeyframeMark {
    pub(crate) fn button(
        self,
        id: impl Into<ElementId>,
        blocked: bool,
        reason: Option<&str>,
    ) -> Button {
        let (icon, label) = match self {
            Self::NoTrack => (
                include_bytes!("../../assets/icons/motion-key-no-track.svg").as_slice(),
                "timeline.key_first",
            ),
            Self::BetweenKeys => (
                include_bytes!("../../assets/icons/motion-key-between.svg").as_slice(),
                "timeline.key_between",
            ),
            Self::AtPlayhead => (
                include_bytes!("../../assets/icons/motion-key-at-head.svg").as_slice(),
                "timeline.key_remove",
            ),
        };
        let label = t!(label);
        Button::new(id)
            .ghost()
            .xsmall()
            .size(compact::rem(compact::NUMBER_CONTROL))
            .p_0()
            .icon(Icon::default().data(icon))
            .accessibility_label(label.clone().into_owned())
            .tooltip(reason.unwrap_or(&label).to_owned())
            .disabled(blocked || reason.is_some())
    }
}
