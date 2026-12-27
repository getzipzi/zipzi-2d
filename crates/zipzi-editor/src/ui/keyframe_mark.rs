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
    pub(crate) fn icon(self) -> Icon {
        let data: &[u8] = match self {
            Self::NoTrack => include_bytes!("../../assets/icons/motion-key-no-track.svg"),
            Self::BetweenKeys => include_bytes!("../../assets/icons/motion-key-between.svg"),
            Self::AtPlayhead => include_bytes!("../../assets/icons/motion-key-at-head.svg"),
        };
        Icon::default().data(data)
    }

    pub(crate) fn button(
        self,
        id: impl Into<ElementId>,
        blocked: bool,
        reason: Option<&str>,
    ) -> Button {
        self.labeled_button(id, blocked || reason.is_some(), self.label(), reason)
    }

    fn label(self) -> String {
        let label = match self {
            Self::NoTrack => "timeline.key_first",
            Self::BetweenKeys => "timeline.key_between",
            Self::AtPlayhead => "timeline.key_remove",
        };
        t!(label).into_owned()
    }

    pub(crate) fn timeline_button(
        self,
        id: impl Into<ElementId>,
        blocked: bool,
        reason: Option<&str>,
        cx: &gpui_kit::App,
    ) -> Button {
        let mut label = self.label();
        if !blocked && reason.is_none() && self != Self::AtPlayhead {
            crate::keybindings::append_hint(
                &mut label,
                zipzi_editor_core::CommandId::TimelineKeySelection,
                cx,
            );
        }
        self.labeled_button(id, blocked || reason.is_some(), label, reason)
    }

    pub(crate) fn labeled_button(
        self,
        id: impl Into<ElementId>,
        blocked: bool,
        label: String,
        reason: Option<&str>,
    ) -> Button {
        Button::new(id)
            .ghost()
            .xsmall()
            .size(compact::rem(compact::NUMBER_CONTROL))
            .p_0()
            .icon(self.icon())
            .accessibility_label(label.clone())
            .tooltip(reason.unwrap_or(&label).to_owned())
            .disabled(blocked)
    }
}
