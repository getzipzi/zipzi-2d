//! A local argument curve uses its caller's horizontal axis. Only the readout
//! and numeric controls scale the ordinate into the callee's units.
use super::{
    calls::{Address, Field, confirm_action},
    *,
};
use crate::curve_authoring;
use zipzi_contract::motion_curve::MotionFrameStep;
use zipzi_core::{
    curve::{CompiledCurve, sample_motion_curve},
    document::{MotionCurve, MotionPoint},
    function::{Curve, Domain},
};
use zipzi_editor_core::FunctionCurveEdit as Edit;

#[derive(Clone)]
struct Selection {
    owner: WeakEntity<EditorView>,
    address: Address,
    source: String,
    key: String,
}

impl Selection {
    fn item(
        &self,
        name: &str,
        label: String,
        field: Field,
        action: impl Fn(&str) -> anyhow::Result<Edit> + 'static,
    ) -> PopupMenuItem {
        let target = self.clone();
        let id = SharedString::from(format!("function-interval-{name}"));
        let title = label.clone();
        let action = Rc::new(action);
        PopupMenuItem::element(move |_, _| div().id(id.clone()).test_support().child(label.clone()))
            .on_click(move |_, w, cx| {
                let (source, key) = (target.source.clone(), target.key.clone());
                let action = action.clone();
                let address = &target.address;
                let description = format!(
                    "{} · {}",
                    address.view.axis.name,
                    axis::number(address.at.into())
                );
                confirm_action(
                    target.owner.clone(),
                    address.clone(),
                    title.clone(),
                    description,
                    field.clone(),
                    move |e, doc, text| e.edit_function_curve(doc, &source, &key, action(text)?),
                    w,
                    cx,
                );
            })
    }
}

pub(super) fn tools(
    owner: WeakEntity<EditorView>,
    address: &Address,
    source: &str,
    curve: &Curve,
    y_scale: f32,
    enabled: bool,
) -> Option<AnyElement> {
    let domain = curve.signature?.domain;
    let x_scale = match domain {
        Domain::Seconds { fps, .. } => fps,
        _ => 1.,
    };
    let i = curve.segments.partition_point(|s| s.end.time <= address.at);
    let key = if i == 0 {
        &curve.initial
    } else {
        &curve.segments[i - 1].end
    };
    let selection = Selection {
        owner,
        address: address.clone(),
        source: source.into(),
        key: key.id.clone(),
    };
    let current = address.at == key.time;
    let next = curve.segments.get(i).cloned();
    let has_keys = !curve.segments.is_empty();
    let time = key.time;
    let value = key.value;
    let label = match next.as_ref().map(|s| &s.curve) {
        Some(MotionCurve::Linear {}) => "╱",
        Some(MotionCurve::Stepped {}) => "┐",
        Some(MotionCurve::InverseStepped {}) => "┘",
        Some(MotionCurve::Bezier { .. }) => "∿",
        Some(MotionCurve::AutoSmooth {}) => "∽",
        None => "◆",
    };
    let key = SharedString::from(format!("function-curve-{source}"));
    Some(
        compact::header_button(Button::new(key))
            .label(label)
            .tooltip(t!("timeline.curve_settings"))
            .disabled(!enabled || address.at < time)
            .dropdown_menu(move |m, _, _| {
                let mut m = compact::menu(m);
                if let Some(segment) = &next {
                    for (kind, name) in curve_authoring::INTERPOLATIONS {
                        m = m.item(selection.item(
                            name,
                            curve_authoring::kind_label(kind),
                            Field::Confirm,
                            move |_| Ok(Edit::Interpolation(kind)),
                        ));
                    }
                    if matches!(domain, Domain::Seconds { .. }) {
                        let count = match segment.frame_step {
                            MotionFrameStep::Off {} => 1,
                            MotionFrameStep::EveryFrames { frames } => frames,
                        };
                        let text = format!(
                            "{} · {}",
                            t!("timeline.frame_step_short"),
                            curve_authoring::step_label(segment.frame_step)
                        );
                        m = m.item(selection.item(
                            "step",
                            text,
                            Field::Number(count as f32, 1., 1_000_000.),
                            |text| Ok(Edit::FrameStep(text.parse()?)),
                        ));
                    }
                    if let MotionCurve::Bezier {
                        control1, control2, ..
                    } = segment.curve
                    {
                        for (index, point) in [control1, control2].into_iter().enumerate() {
                            for (axis, value, scale) in
                                [("X", point.time, x_scale), ("Y", point.value, y_scale)]
                            {
                                let id = format!("p{}-{axis}", index + 1);
                                let text = format!(
                                    "P{} · {axis}   {}",
                                    index + 1,
                                    axis::number((value * scale).into())
                                );
                                m = m.item(selection.item(
                                    &id,
                                    text,
                                    Field::Number(value * scale, -f32::MAX, f32::MAX),
                                    move |text| {
                                        let mut point = point;
                                        let v = text.parse::<f32>()? / scale;
                                        if axis == "X" {
                                            point.time = v;
                                        } else {
                                            point.value = v;
                                        }
                                        Ok(Edit::Handle {
                                            second: index == 1,
                                            point,
                                        })
                                    },
                                ));
                            }
                        }
                    }
                }
                if current {
                    m = m.item(selection.item(
                        "move",
                        t!("timeline.call_move").into_owned(),
                        Field::Number(time * x_scale, -f32::MAX, f32::MAX),
                        move |text| {
                            Ok(Edit::Move {
                                coordinate: text.parse::<f32>()? / x_scale,
                                value,
                            })
                        },
                    ));
                    if has_keys {
                        m = m.item(selection.item(
                            "delete",
                            t!("timeline.delete_source_key").into_owned(),
                            Field::Confirm,
                            |_| Ok(Edit::Delete),
                        ));
                    }
                }
                m
            })
            .into_any_element(),
    )
}

#[derive(Clone, Copy)]
pub(super) struct Plot {
    pub range: (f64, f64),
    pub values: (f32, f32),
    pub height: f32,
    pub seconds_per_pixel: f32,
}

impl Plot {
    pub fn new(curve: &Curve, range: (f64, f64), height: f32, width: f32, fallback: f32) -> Self {
        let mut lo = curve.initial.value;
        let mut hi = lo;
        for s in curve.segments.iter() {
            lo = lo.min(s.end.value);
            hi = hi.max(s.end.value);
            if let MotionCurve::Bezier {
                control1, control2, ..
            } = &s.curve
            {
                lo = lo.min(control1.value).min(control2.value);
                hi = hi.max(control1.value).max(control2.value);
            }
        }
        if lo == hi {
            lo -= fallback.max(0.001) * 0.5;
            hi += fallback.max(0.001) * 0.5;
        }
        Self {
            range,
            values: (lo, hi),
            height: (height - 10.).max(1.),
            seconds_per_pixel: (range.1 - range.0) as f32 / width.max(1.),
        }
    }

    pub fn slope(self) -> f32 {
        (self.values.1 - self.values.0) / self.height
    }

    pub fn handles(self, curve: &Curve, at: f32) -> Option<Handles> {
        let i = curve.segments.partition_point(|s| s.end.time <= at);
        let start = if i == 0 {
            &curve.initial
        } else {
            &curve.segments[i - 1].end
        };
        let segment = curve.segments.get(i)?;
        let MotionCurve::Bezier {
            control1, control2, ..
        } = segment.curve
        else {
            return None;
        };
        Some(Handles {
            key: start.id.clone(),
            pairs: [(start.point(), control1), (segment.end.point(), control2)],
        })
    }
}

#[derive(Clone)]
pub(super) struct Handles {
    pub(super) key: String,
    pub(super) pairs: [(MotionPoint, MotionPoint); 2],
}

pub(super) fn graph(
    curve: &Curve,
    range: (f64, f64),
    color: Hsla,
    plot: Option<Plot>,
    handles: Option<&Handles>,
) -> AnyElement {
    let pairs = handles.map(|h| h.pairs);
    let (fps, restricted) = match curve.signature.map(|s| s.domain) {
        Some(Domain::Seconds {
            fps,
            restricted_beziers,
            ..
        }) => (fps, restricted_beziers),
        _ => (1., false),
    };
    let compiled = CompiledCurve::compile(curve.initial.point(), &curve.segments, fps);
    let markers: Vec<_> = std::iter::once(curve.initial.point())
        .chain(curve.segments.iter().map(|s| s.end.point()))
        .filter(|p| (range.0..=range.1).contains(&f64::from(p.time)))
        .collect();
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let n = bounds.size.width.as_f32().ceil().clamp(2., 2048.) as usize;
            let at = |i: usize| (range.0 + (range.1 - range.0) * i as f64 / n as f64) as f32;
            let samples: Vec<_> = (0..=n)
                .map(|i| sample_motion_curve(&compiled, at(i), restricted))
                .collect();
            let (min, max) = plot.map(|p| p.values).unwrap_or_else(|| {
                samples
                    .iter()
                    .chain(markers.iter().map(|p| &p.value))
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| {
                        (lo.min(v), hi.max(v))
                    })
            });
            let coordinate = |x: f32, v: f32| {
                let f = if min == max {
                    0.5
                } else {
                    (v - min) / (max - min)
                };
                bounds.origin
                    + point(
                        bounds.size.width * x,
                        px(5.) + (bounds.size.height - px(10.)) * (1. - f),
                    )
            };
            let mut path = PathBuilder::stroke(px(1.5));
            for (i, v) in samples.into_iter().enumerate() {
                let point = coordinate(i as f32 / n as f32, v);
                if i == 0 {
                    path.move_to(point);
                } else {
                    path.line_to(point);
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
            if let Some(pairs) = pairs {
                let pos = |p: MotionPoint| {
                    coordinate(
                        ((p.time as f64 - range.0) / (range.1 - range.0)) as f32,
                        p.value,
                    )
                };
                for (key, control) in pairs {
                    drawing::line(window, pos(key), pos(control), color, 1.);
                }
            }
            for key in &markers {
                let x = ((f64::from(key.time) - range.0) / (range.1 - range.0)) as f32;
                drawing::diamond(window, coordinate(x, key.value), 4., color);
            }
        },
    )
    .absolute()
    .size_full()
    .into_any_element()
}
