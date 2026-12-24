//! Native v22 kept the curve tag and its endpoint in the same object.
use serde::Deserialize;
use zipzi_core::document::{MotionClipView, MotionCurve, MotionKey, MotionPoint, MotionSegment};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum V22Segment {
    Linear {
        end: MotionKey,
    },
    Bezier {
        control1: MotionPoint,
        control2: MotionPoint,
        end: MotionKey,
    },
    Stepped {
        end: MotionKey,
    },
    InverseStepped {
        end: MotionKey,
    },
}

impl From<V22Segment> for MotionSegment {
    fn from(segment: V22Segment) -> Self {
        match segment {
            V22Segment::Linear { end } => Self::new(end, MotionCurve::Linear {}),
            V22Segment::Bezier {
                control1,
                control2,
                end,
            } => Self::new(
                end,
                MotionCurve::Bezier {
                    control1,
                    control2,
                    preset: None,
                },
            ),
            V22Segment::Stepped { end } => Self::new(end, MotionCurve::Stepped {}),
            V22Segment::InverseStepped { end } => Self::new(end, MotionCurve::InverseStepped {}),
        }
    }
}

#[derive(Deserialize)]
#[serde(transparent)]
pub(super) struct V22Motion(super::legacy_motion::Clip<V22Segment>);

impl From<V22Motion> for MotionClipView {
    fn from(motion: V22Motion) -> Self {
        let mut clip = MotionClipView::from(motion.0);
        crate::motion::upgrade_v22_content_hash(&mut clip);
        clip
    }
}
