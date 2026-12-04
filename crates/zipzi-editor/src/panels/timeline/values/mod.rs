mod numbers;

use super::*;
use crate::ui::slide_number_input::{
    SlideNumberChange, SlideNumberInput, SlideNumberOptions, format_one_decimal,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Field {
    RowValue(TimelineRowId),
    FrameStep,
}
impl Field {
    fn label(&self) -> String {
        t!(match self {
            Self::FrameStep => "timeline.frame_step_n",
            _ => "timeline.value",
        })
        .into_owned()
    }
    fn number_options(
        &self,
        value: f64,
        range: (f64, f64),
        _fps: f32,
        disabled: bool,
    ) -> SlideNumberOptions {
        SlideNumberOptions {
            value,
            min: range.0,
            max: range.1,
            step: if matches!(self, Self::FrameStep) {
                1.
            } else {
                0.001
            },
            drag_distance: (matches!(self, Self::RowValue(_)) && range.1 - range.0 < 1e6)
                .then_some(400.),
            disabled,
        }
    }
    pub(super) fn exists(&self, projection: &TimelineProjection) -> bool {
        match self {
            Self::RowValue(id) => projection.rows.iter().any(|row| &row.id == id),
            Self::FrameStep => true,
        }
    }
}

pub(super) struct FieldControl {
    pub(super) input: Entity<InputState>,
    displayed: String,
    pub(super) number: Entity<SlideNumberInput>,
    _events: Vec<Subscription>,
}
pub(super) struct NumberEdit {
    pub token: TimelineCandidateIdentity,
    pub(super) field: Field,
    command: TimelineCommand,
    pub sliding: bool,
    pub drag: Option<gpui_kit::ActiveDragToken>,
}
