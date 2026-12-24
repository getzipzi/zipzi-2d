//! Lossless conversion between authored intervals and the ordered points used
//! by the Spine sampler. Endpoint identity travels with the endpoint.
use super::{MotionCurve, MotionFrameStep, MotionKey, MotionSegment};
use crate::skeleton::LegacyInterval;

impl TryFrom<LegacyInterval> for MotionSegment {
    type Error = &'static str;

    fn try_from(s: LegacyInterval) -> Result<Self, Self::Error> {
        let curve = match (s.spine_bezier, s.interior.is_empty(), s.stepped) {
            (Some([control1, control2]), true, false) if s.continuous => MotionCurve::Bezier {
                control1,
                control2,
                preset: None,
            },
            (Some([control1, control2]), true, false) => {
                MotionCurve::UniformCubic { control1, control2 }
            }
            (Some(_), ..) => return Err("Conflicting Spine interpolation data"),
            (None, false, stepped) => MotionCurve::Sampled {
                interior: s.interior,
                stepped,
            },
            (None, true, true) => MotionCurve::Stepped {},
            (None, true, false) => MotionCurve::Linear {},
        };
        Ok(Self::new(
            MotionKey {
                id: s.key_id,
                time: s.end.time,
                value: s.end.value,
            },
            curve,
        ))
    }
}

impl TryFrom<&MotionSegment> for LegacyInterval {
    type Error = &'static str;

    fn try_from(s: &MotionSegment) -> Result<Self, Self::Error> {
        if !matches!(s.frame_step, MotionFrameStep::Off {}) {
            return Err("Spine sampling requires continuous time");
        }
        let (stepped, interior, spine_bezier) = match &s.curve {
            MotionCurve::Linear {} => (false, Vec::new(), None),
            MotionCurve::Stepped {} => (true, Vec::new(), None),
            MotionCurve::Bezier {
                control1,
                control2,
                preset: None,
            }
            | MotionCurve::UniformCubic { control1, control2 } => {
                (false, Vec::new(), Some([*control1, *control2]))
            }
            MotionCurve::Sampled { interior, stepped } if !interior.is_empty() => {
                (*stepped, interior.clone(), None)
            }
            _ => return Err("Invalid interpolation for Spine sampling"),
        };
        Ok(Self {
            key_id: s.end.id.clone(),
            end: s.end.point(),
            stepped,
            interior,
            continuous: matches!(s.curve, MotionCurve::Bezier { .. }),
            spine_bezier,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::MotionPoint;

    fn point(time: f32) -> MotionPoint {
        MotionPoint {
            time,
            value: 2. * time,
        }
    }

    #[test]
    fn preserves_source_order_identity_and_inactive_samples() {
        let controls = [point(0.75), point(0.25)];
        for (stepped, interior, spine_bezier) in [
            (true, vec![], None),
            (false, vec![], None),
            (false, vec![], Some(controls)),
            (false, controls.to_vec(), None),
            (true, controls.to_vec(), None),
        ] {
            let source = LegacyInterval {
                key_id: "right".into(),
                end: point(1.),
                stepped,
                interior,
                continuous: false,
                spine_bezier,
            };
            let segment = MotionSegment::try_from(source.clone()).unwrap();
            assert_eq!(segment.end.id, "right");
            assert_eq!(LegacyInterval::try_from(&segment).unwrap(), source);
        }
    }

    #[test]
    fn rejects_conflicting_or_unrepresentable_rules() {
        let mut source = LegacyInterval {
            key_id: "right".into(),
            end: point(1.),
            stepped: true,
            interior: vec![],
            continuous: false,
            spine_bezier: Some([point(0.25), point(0.75)]),
        };
        assert!(MotionSegment::try_from(source.clone()).is_err());
        source.stepped = false;
        source.interior.push(point(0.5));
        assert!(MotionSegment::try_from(source.clone()).is_err());
        source.spine_bezier = None;
        let mut segment = MotionSegment::try_from(source).unwrap();
        segment.frame_step = MotionFrameStep::EveryFrames { frames: 2 };
        assert!(LegacyInterval::try_from(&segment).is_err());
        segment.frame_step = MotionFrameStep::Off {};
        for curve in [
            MotionCurve::AutoSmooth {},
            MotionCurve::InverseStepped {},
            MotionCurve::Sampled {
                interior: vec![],
                stepped: false,
            },
        ] {
            segment.curve = curve;
            assert!(LegacyInterval::try_from(&segment).is_err());
        }
    }
}
