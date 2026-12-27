//! A local argument curve uses its caller's horizontal axis. Only the readout
//! and numeric controls scale the ordinate into the callee's units.
use super::{
    calls::{Address, Field, confirm_action},
    *,
};
use crate::curve_authoring;
use zipzi_contract::motion_curve::MotionFrameStep;
use zipzi_core::{
    curve::CompiledCurve,
    document::{MotionCurve, MotionKey, MotionPoint},
    function::{Curve, Domain},
};
use zipzi_editor_core::{EditTarget, FunctionCurveEdit as Edit};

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
                    address.axis().name,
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
    cx: &App,
) -> Option<AnyElement> {
    let (icon, available, menu) = settings(owner, address, source, curve, y_scale)?;
    let key = SharedString::from(format!("function-curve-{source}"));
    Some(
        compact::header_button(Button::new(key))
            .ghost()
            .child(curve_settings::interpolation_icon(
                icon,
                cx.theme().foreground,
            ))
            .accessibility_label(t!("timeline.curve_settings").into_owned())
            .tooltip(t!("timeline.curve_settings"))
            .disabled(!enabled || !available)
            .dropdown_menu(move |m, _, _| menu(m))
            .into_any_element(),
    )
}

pub(super) fn settings(
    owner: WeakEntity<EditorView>,
    address: &Address,
    source: &str,
    curve: &Curve,
    y_scale: f32,
) -> Option<(
    zipzi_contract::kernel_commands::MotionInterpolation,
    bool,
    impl Fn(PopupMenu) -> PopupMenu + Clone + use<>,
)> {
    settings_at(owner, address, source, curve, y_scale, None)
}

fn settings_at(
    owner: WeakEntity<EditorView>,
    address: &Address,
    source: &str,
    curve: &Curve,
    y_scale: f32,
    marker: Option<f32>,
) -> Option<(
    zipzi_contract::kernel_commands::MotionInterpolation,
    bool,
    impl Fn(PopupMenu) -> PopupMenu + Clone + use<>,
)> {
    let domain = curve.signature?.domain;
    let x_scale = match domain {
        Domain::Seconds { fps, .. } => fps,
        _ => 1.,
    };
    let i = curve
        .segments
        .partition_point(|s| s.end.time <= marker.unwrap_or(address.at));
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
    use zipzi_contract::kernel_commands::MotionInterpolation as Kind;
    let icon = match next.as_ref().map(|s| &s.curve) {
        Some(MotionCurve::Linear {}) => Kind::Linear,
        Some(MotionCurve::Stepped {}) => Kind::Stepped,
        Some(MotionCurve::InverseStepped {}) => Kind::InverseStepped,
        Some(MotionCurve::Bezier { .. }) => Kind::Bezier,
        Some(MotionCurve::AutoSmooth {}) => Kind::AutoSmooth,
        Some(MotionCurve::Sampled { .. } | MotionCurve::UniformCubic { .. }) => return None,
        None => Kind::Linear,
    };
    let available = current || (address.at > time && next.is_some());
    Some((icon, available, move |m| {
        let mut m = compact::menu(m);
        if let Some(segment) = &next {
            for (kind, name) in curve_authoring::INTERPOLATIONS {
                m = m.item(selection.item(
                    name,
                    curve_authoring::kind_label(kind),
                    Field::Immediate,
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
        if current && marker.is_none() {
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
                    Field::Immediate,
                    |_| Ok(Edit::Delete),
                ));
            }
        }
        m
    }))
}

/// A detached skeletal channel keeps its sampled interpolation and original
/// key identities. Both sources use the same plot, ruler and pointer targets.
#[derive(Clone, Copy)]
pub(super) enum CurveSource<'a> {
    Local(&'a Curve),
    Skeletal(&'a Curve),
}

impl<'a> From<&'a Curve> for CurveSource<'a> {
    fn from(curve: &'a Curve) -> Self {
        if curve.signature.is_none()
            && curve.segments.iter().any(|s| {
                matches!(
                    s.curve,
                    MotionCurve::Sampled { .. } | MotionCurve::UniformCubic { .. }
                )
            })
        {
            Self::Skeletal(curve)
        } else {
            Self::Local(curve)
        }
    }
}

pub(super) fn key_at(curve: &Curve, at: f32) -> Option<&MotionKey> {
    if curve.initial.time == at {
        return Some(&curve.initial);
    }
    let i = curve.segments.partition_point(|s| s.end.time < at);
    curve
        .segments
        .get(i)
        .map(|s| &s.end)
        .filter(|k| k.time == at)
}

impl CurveSource<'_> {
    pub(super) fn has_key(self, at: f32) -> bool {
        match self {
            Self::Local(c) | Self::Skeletal(c) => key_at(c, at).is_some(),
        }
    }
    fn targets(self) -> Vec<PointTarget> {
        let target = |id: &str, point| PointTarget {
            key: id.into(),
            point,
            handle: None,
        };
        match self {
            Self::Local(c) | Self::Skeletal(c) => std::iter::once(&c.initial)
                .chain(c.segments.iter().map(|s| &s.end))
                .map(|k| target(&k.id, k.point()))
                .collect(),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Plot {
    pub values: (f32, f32),
    pub height: f32,
    pub seconds_per_pixel: f32,
}

impl Plot {
    fn new(targets: &[PointTarget], path: &[MotionPoint]) -> Self {
        let mut lo = targets[0].point.value;
        let mut hi = lo;
        for p in targets.iter().map(|t| &t.point).chain(path) {
            lo = lo.min(p.value);
            hi = hi.max(p.value);
        }
        if lo == hi {
            lo -= 0.5;
            hi += 0.5;
        }
        Self {
            values: (lo, hi),
            // Filled with the measured row size when a gesture starts.
            height: 1.,
            seconds_per_pixel: 1.,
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

fn graph(
    curve: CurveSource<'_>,
    domain: Domain,
    sampled: Vec<MotionPoint>,
    range: (f64, f64),
    color: Hsla,
    plot: Plot,
    handles: Option<&Handles>,
) -> AnyElement {
    let pairs = handles.map(|h| h.pairs);
    let compiled = match curve {
        CurveSource::Local(curve) => {
            let (fps, restricted) = match curve.signature.map_or(domain, |s| s.domain) {
                Domain::Seconds {
                    fps,
                    restricted_beziers,
                    ..
                } => (fps, restricted_beziers),
                _ => (1., false),
            };
            Some((
                CompiledCurve::compile(curve.initial.point(), &curve.segments, fps)
                    .with_before_first(curve.before_first),
                restricted,
            ))
        }
        CurveSource::Skeletal(..) => None,
    };
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let (min, max) = plot.values;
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
            let points = match compiled {
                Some((compiled, restricted)) => zipzi_editor_core::curve_path(
                    &compiled,
                    restricted,
                    range,
                    bounds.size.width.as_f32(),
                ),
                None => sampled,
            };
            for (i, p) in points.into_iter().enumerate() {
                let point = coordinate(
                    ((p.time as f64 - range.0) / (range.1 - range.0)) as f32,
                    p.value,
                );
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
        },
    )
    .absolute()
    .size_full()
    .into_any_element()
}

#[derive(Clone)]
struct PointTarget {
    key: String,
    point: MotionPoint,
    handle: Option<(bool, f32, f32)>,
}

pub(super) struct Drag {
    address: Address,
    source: String,
    pub token: Option<zipzi_editor_core::CurveCandidate>,
    pub binding: zipzi_editor_core::TimelineBinding,
    vertical: bool,
    snap: bool,
    keys: Vec<String>,
    start: Point<Pixels>,
    plot: Plot,
    target: PointTarget,
    limits: (f32, f32),
    last: Option<Edit>,
}

pub(super) enum ValueRange {
    Continuous((f32, f32)),
    Switch,
}
impl From<(f32, f32)> for ValueRange {
    fn from(range: (f32, f32)) -> Self {
        Self::Continuous(range)
    }
}
impl FunctionEditor {
    pub(super) fn curve_track<'a>(
        &self,
        address: &Address,
        source: &str,
        curve: impl Into<CurveSource<'a>>,
        limits: impl Into<ValueRange>,
        enabled: bool,
        call: Option<&str>,
        view: &TimelineViewState,
        cx: &Context<Self>,
    ) -> AnyElement {
        let range = view.time_range;
        let (min, max) = (range.0 as f32, range.1 as f32);
        let expanded = view.mode == TimelineDisplayMode::Curves;
        let snap = view.snap;
        let curve = curve.into();
        let (limits, switch) = match limits.into() {
            ValueRange::Continuous(range) => (range, false),
            ValueRange::Switch => ((0., 1.), true),
        };
        let mut targets = curve.targets();
        let mut sampled = Vec::new();
        let mut handles = None;
        let enabled = enabled && matches!(curve, CurveSource::Local(c) if c.signature.is_some());
        if expanded {
            match curve {
                CurveSource::Local(c) => {
                    for s in c.segments.iter() {
                        if let MotionCurve::Bezier {
                            control1, control2, ..
                        } = s.curve
                        {
                            sampled.extend([control1, control2]);
                        }
                    }
                }
                CurveSource::Skeletal(c)
                    if f64::from(c.initial.time) <= range.1
                        || c.before_first == zipzi_contract::function::BeforeFirst::Evaluate =>
                {
                    sampled = drawing::bone_curve_points(
                        &c.channel_curve().expect("validated Spine curve"),
                        &zipzi_animation::CompiledCurve::compile(
                            c.initial.point(),
                            &c.segments,
                            1.,
                        )
                        .with_before_first(c.before_first),
                        matches!(
                            address.axis().domain,
                            Domain::Seconds {
                                restricted_beziers: true,
                                ..
                            }
                        ),
                        c.initial.value,
                        if c.before_first == zipzi_contract::function::BeforeFirst::Evaluate {
                            range.0
                        } else {
                            range.0.max(c.initial.time.into())
                        },
                        range.1,
                    );
                }
                CurveSource::Skeletal(..) => {}
            }
        }
        let plot = match self.gesture() {
            Some(input::Gesture::Curve(d)) if d.source == source => d.plot,
            _ => Plot::new(&targets, &sampled),
        };
        if expanded
            && enabled
            && let CurveSource::Local(c) = curve
        {
            handles = plot.handles(c, address.at);
        }
        if let Some(h) = &handles {
            for (i, (_, point)) in h.pairs.iter().enumerate() {
                targets.push(PointTarget {
                    key: h.key.clone(),
                    point: *point,
                    handle: Some((i == 1, h.pairs[0].0.time, h.pairs[1].0.time)),
                });
            }
        }
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let b = bounds.clone();
        let local_scale = call
            .is_none()
            .then(|| super::ports::scale(address.axis().domain));
        let cursor = address.at;
        let mut row = div()
            .flex_1()
            .min_w_0()
            .relative()
            .h_full()
            .overflow_hidden()
            .child(
                canvas(
                    move |rect, _, _| b.set(rect),
                    move |bounds, _, w, cx| {
                        if let Some(scale) = local_scale {
                            drawing::paint_grid(bounds, range, scale, false, w, cx);
                            drawing::paint_head(bounds, range, cursor, None, cx.theme().primary, w);
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .when(expanded, |r| {
                r.child(graph(
                    curve,
                    address.axis().domain,
                    sampled,
                    range,
                    if enabled {
                        cx.theme().primary
                    } else {
                        cx.theme().muted_foreground
                    },
                    plot,
                    handles.as_ref(),
                ))
            });

        if let Some(input::Gesture::Range(drag)) = self.gesture()
            && drag.source == source
        {
            row = row.child(
                div()
                    .absolute()
                    .left(drag.start.x.min(drag.current.x) - drag.bounds.left())
                    .w((drag.start.x - drag.current.x).abs())
                    .when_else(
                        drag.rectangle,
                        |d| {
                            d.top(drag.start.y.min(drag.current.y) - drag.bounds.top())
                                .h((drag.start.y - drag.current.y).abs())
                        },
                        |d| d.h_full(),
                    )
                    .border_1()
                    .border_color(cx.theme().primary)
                    .bg(cx.theme().primary.opacity(0.14)),
            );
        }
        let owner = self.owner.clone();
        let panel = cx.weak_entity();
        let panel_id = self.id;
        let selection = owner
            .upgrade()
            .and_then(|o| o.read(cx).editor.focused_function_curve().cloned())
            .filter(|s| s.source == source && s.binding.panel == panel_id);
        if selection.is_some() && call.is_none() {
            row = row.bg(cx.theme().primary.opacity(0.09));
        }
        let ordinate = move |value: f32| {
            if expanded {
                1. - (value - plot.values.0) / (plot.values.1 - plot.values.0)
            } else {
                0.5
            }
        };
        let positions = targets
            .iter()
            .filter(|t| t.handle.is_none())
            .map(|t| {
                (
                    (t.point.time - min) / (max - min),
                    ordinate(t.point.value),
                    t.key.clone(),
                )
            })
            .collect::<Vec<_>>();
        let b = bounds.clone();
        let at = address.clone();
        let lane = call.map(str::to_string);
        let name = source.to_owned();
        let mut row = row
            .id(SharedString::from(call.map_or_else(
                || format!("scalar-plot-{source}"),
                |id| format!("function-plot-{id}"),
            )))
            .test_support()
            .on_mouse_down(MouseButton::Left, move |ev, w, cx| {
                let Ok(Some(binding)) = owner.update(cx, |o, cx| {
                    if !at.valid(o)
                        || !o.prepare_property_inputs(at.document, w, cx)
                        || !at.valid(o)
                    {
                        return None;
                    }
                    let binding = o.editor.timeline_binding(panel_id)?;
                    if enabled && input::extend_selection(ev) {
                        return Some(binding);
                    }
                    if lane.is_some() {
                        o.editor.focus_motion_call(binding, lane.clone());
                    } else {
                        o.editor.set_call_key_selection(
                            binding,
                            enabled.then(|| zipzi_editor_core::CallKeySelection {
                                binding,
                                source: name.clone(),
                                keys: vec![],
                            }),
                        );
                    }
                    Some(binding)
                }) else {
                    return;
                };
                let _ = panel.update(cx, |this, cx| {
                    if this.interaction.is_some() || this.axis_drag.is_some() {
                        return;
                    }
                    if enabled && input::extend_selection(ev) {
                        w.focus(&this.focus, cx);
                        let rect = b.get();
                        this.set_gesture(input::Gesture::Range(RangeDrag {
                            bounds: rect,
                            lane: lane.clone(),
                            rectangle: expanded && crate::settings::primary_modifier(ev.modifiers),
                            start: ev.position,
                            current: ev.position,
                            source: name.clone(),
                            binding,
                            positions: positions.clone(),
                        }));
                    } else if enabled && ev.click_count == 2 {
                        w.focus(&this.focus, cx);
                        if let Some(id) = &lane {
                            this.insert_call_at(id, ev.position, w, cx);
                        } else if let Some(axis) = &this.axis {
                            let rect = b.get();
                            if rect.size.width <= px(0.) {
                                return;
                            }
                            let x = drawing::x_time(
                                (ev.position.x - rect.left()).as_f32(),
                                range,
                                rect.size.width.as_f32(),
                            );
                            let coordinate = axis.drag_coordinate(x, false);
                            let _ = this.owner.update(cx, |o, cx| {
                                let result = o
                                    .editor
                                    .locate_function_input(at.document, coordinate)
                                    .and_then(|()| o.editor.key_function_selection(at.document));
                                o.complete_edit(result, cx);
                            });
                        }
                    } else if ev.click_count == 1 {
                        this.begin_input_at(ev.position, w, cx);
                    }
                    cx.notify();
                });
            });
        let mut markers = Vec::new();
        for target in targets {
            let point = target.point;
            if !(min..=max).contains(&point.time) {
                continue;
            }
            let x = (point.time - min) / (max - min);
            let y = ordinate(point.value);
            let id = match (target.handle, call) {
                (Some((second, ..)), Some(_)) => {
                    format!("function-handle-{source}-{}", usize::from(second))
                }
                (None, Some(id)) => format!("function-marker-{id}-{}", point.time.to_bits()),
                (Some((second, ..)), None) => {
                    format!("scalar-handle-{source}-{}", usize::from(second))
                }
                (None, None) => format!("scalar-key-{source}-{}", target.key),
            };
            let selected = target.handle.is_none()
                && match self.gesture() {
                    Some(input::Gesture::Range(drag)) if drag.source == source => {
                        drag.contains(drag.position(x, y), drag.current)
                    }
                    _ => selection
                        .as_ref()
                        .is_some_and(|s| s.keys.contains(&target.key)),
                };
            if target.handle.is_none() {
                markers.push((x, y, selected));
            }
            let panel = cx.weak_entity();
            let owner = self.owner.clone();
            let panel_id = self.id;
            let b = bounds.clone();
            let address = address.clone();
            let source = source.to_string();
            let lane = call.map(str::to_string);
            let column = lane.is_some() && target.handle.is_none();
            let menu_panel = panel.clone();
            let menu = match curve {
                CurveSource::Local(c) if enabled && target.handle.is_none() => {
                    let scale = lane
                        .as_ref()
                        .and_then(|id| self.samples.get(id))
                        .map_or(1., |s| s.fps());
                    settings_at(owner.clone(), &address, &source, c, scale, Some(point.time))
                        .map(|(_, _, menu)| menu)
                }
                _ => None,
            };
            let handle = target.handle.is_some();
            let select = move |ev: &MouseDownEvent, w: &mut Window, cx: &mut App| {
                if ev.button == MouseButton::Left {
                    cx.stop_propagation();
                }
                if w.has_active_dialog(cx) {
                    return;
                }
                let toggle = enabled
                    && !handle
                    && ev.button == MouseButton::Left
                    && input::extend_selection(ev);
                let Ok(Some((binding, keys, removed))) = owner.update(cx, |o, cx| {
                    if !address.valid(o)
                        || !o.prepare_property_inputs(address.document, w, cx)
                        || !address.valid(o)
                    {
                        return None;
                    }
                    let binding = o.editor.timeline_binding(panel_id)?;
                    let previous = o
                        .editor
                        .focused_function_curve()
                        .filter(|s| s.binding == binding && s.source == source)
                        .map(|s| s.keys.as_slice())
                        .unwrap_or_default();
                    let selected = previous.contains(&target.key);
                    let removed = toggle && selected;
                    let mut keys = Vec::new();
                    if !removed {
                        keys.push(target.key.clone());
                    }
                    if !handle && (selected || toggle) {
                        keys.extend(previous.iter().filter(|id| **id != target.key).cloned());
                    }
                    if (ev.button == MouseButton::Left && lane.is_some() || !enabled)
                        && target.handle.is_none()
                    {
                        let result = o.editor.locate_function_input(address.document, point.time);
                        let ok = result.is_ok();
                        o.complete_edit(result, cx);
                        if !ok || !enabled {
                            return None;
                        }
                    }
                    if lane.is_some() {
                        o.editor.focus_motion_call(binding, lane.clone());
                    }
                    o.editor.set_call_key_selection(
                        binding,
                        Some(zipzi_editor_core::CallKeySelection {
                            binding,
                            source: source.clone(),
                            keys: keys.clone(),
                        }),
                    );
                    Some((binding, keys, removed))
                }) else {
                    return;
                };
                if removed || ev.button == MouseButton::Right {
                    let _ = panel.update(cx, |this, cx| {
                        w.focus(&this.focus, cx);
                        cx.notify();
                    });
                    return;
                }
                if ev.click_count == 2 && target.handle.is_none() && !switch {
                    let key = target.key.clone();
                    let source = source.clone();
                    let x_scale = super::ports::scale(address.axis().domain);
                    let y_scale = lane
                        .as_ref()
                        .and_then(|id| panel.upgrade()?.read(cx).samples.get(id).map(|s| s.fps()))
                        .unwrap_or(1.);
                    let initial = format!("{}, {}", point.time * x_scale, point.value * y_scale);
                    let mut address = address.clone();
                    if lane.is_some() {
                        address.at = point.time;
                    }
                    confirm_action(
                        owner.clone(),
                        address,
                        t!("timeline.call_move").into_owned(),
                        t!("timeline.key_pair").into_owned(),
                        Field::Name(initial),
                        move |editor, doc, text| {
                            let (x, y) = super::calls::key_pair(text)?;
                            let coordinate = if x as f32 == point.time * x_scale {
                                point.time
                            } else {
                                x as f32 / x_scale
                            };
                            let value = if y == point.value * y_scale {
                                point.value
                            } else {
                                y / y_scale
                            };
                            anyhow::ensure!(
                                value >= limits.0 && value <= limits.1,
                                "{}",
                                t!("timeline.key_pair")
                            );
                            editor.edit_function_curve(
                                doc,
                                &source,
                                &key,
                                Edit::Move { coordinate, value },
                            )
                        },
                        w,
                        cx,
                    );
                    return;
                }
                let _ = panel.update(cx, |this, cx| {
                    if this.interaction.is_some() || this.axis_drag.is_some() {
                        return;
                    }
                    let size = b.get().size;
                    let mut plot = plot;
                    plot.seconds_per_pixel = (max - min) / size.width.as_f32().max(1.);
                    plot.height = (size.height.as_f32() - 10.).max(1.);
                    w.focus(&this.focus, cx);
                    let mut address = address.clone();
                    if lane.is_some() && target.handle.is_none() {
                        address.at = point.time;
                    }
                    this.set_gesture(input::Gesture::Curve(Drag {
                        vertical: expanded && !switch,
                        snap,
                        binding,
                        address: address.clone(),
                        source: source.clone(),
                        token: None,
                        start: ev.position,
                        plot,
                        keys: keys.clone(),
                        target: target.clone(),
                        limits,
                        last: None,
                    }));
                    cx.notify();
                });
            };
            let marker = div()
                .id(SharedString::from(id))
                .test_support()
                .absolute()
                .left(relative(x))
                .top(relative(y))
                .mt(px(-10. * y))
                .ml(px(-5.))
                .size(px(10.))
                .when(column, |d| d.top_0().mt_0().h_full())
                .aria_selected(selected)
                .when(enabled, |d| d.cursor_pointer())
                .when(handle, |d| {
                    d.rounded(px(5.))
                        .border_1()
                        .border_color(cx.theme().primary)
                        .bg(cx.theme().background)
                })
                .on_mouse_down(MouseButton::Left, select.clone());
            row = row.child(if let Some(settings) = menu {
                marker
                    .on_mouse_down(MouseButton::Right, select)
                    .context_menu(move |m, _, cx| {
                        Self::key_commands(settings(m), menu_panel.clone(), cx)
                    })
                    .into_any_element()
            } else {
                marker.into_any_element()
            });
        }
        // A call key can be hit along its entire column. Paint at the actual
        // curve point, independently of that larger hit region.
        row.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, w, cx| {
                    let style = drawing::KeyMarkers::new(cx);
                    for (x, y, selected) in markers {
                        let p = point(
                            bounds.left() + bounds.size.width * x,
                            bounds.top() + px(5.) + (bounds.size.height - px(10.)) * y,
                        );
                        style.paint(w, p, selected);
                    }
                },
            )
            .absolute()
            .size_full(),
        )
        .into_any_element()
    }
}
impl FunctionEditor {
    pub(super) fn move_curve(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some(input::Gesture::Curve(d)) =
            TimelineInteraction::pointer_mut(&mut self.interaction)
        else {
            return false;
        };
        let delta = pos - d.start;
        let (x, y) = (delta.x.as_f32(), delta.y.as_f32());
        if d.token.is_none() && x.abs().max(y.abs()) < 3. {
            return true;
        }
        let point = d.target.point;
        let mut coordinate = point.time + x * d.plot.seconds_per_pixel;
        let value = if d.vertical {
            point.value - y * d.plot.slope()
        } else {
            point.value
        };
        let edit = match d.target.handle {
            Some((second, lo, hi)) => Edit::Handle {
                second,
                point: MotionPoint {
                    time: coordinate.clamp(lo, hi),
                    value,
                },
            },
            None => {
                if x.abs() >= 1.
                    && d.snap
                    && let Domain::Seconds { fps, .. } = d.address.axis().domain
                {
                    coordinate = (coordinate * fps).round() / fps;
                }
                let (lo, hi) = super::definition::bounds(d.address.axis().domain);
                Edit::Move {
                    coordinate: coordinate.clamp(lo, hi),
                    value: value.clamp(d.limits.0, d.limits.1),
                }
            }
        };
        if d.last == Some(edit) && self.error.is_none() {
            return true;
        }
        let result = self
            .owner
            .update(cx, |o, cx| -> anyhow::Result<()> {
                let token = match d.token {
                    Some(t) => t,
                    None => {
                        anyhow::ensure!(d.address.valid(o), "Curve changed");
                        let token = o.editor.begin_function_curve(d.binding, &d.source)?;
                        d.token = Some(token);
                        token
                    }
                };
                o.editor
                    .update_function_curve(d.binding, token, &d.source, &d.keys, edit)?;
                d.last = Some(edit);
                if o.editor.edit_target() == EditTarget::Character {
                    o.complete_preview_edit(Ok(()), cx);
                } else {
                    o.refresh_motion_candidate(crate::frame_trace::current_input(), cx);
                    o.sync_animation_clock(cx);
                }
                Ok(())
            })
            .and_then(|r| r);
        self.error = result.err().map(|e| e.to_string());
        cx.notify();
        self.error.is_none()
    }

    pub(super) fn finish_curve(&mut self, drag: Drag, cx: &mut Context<Self>) {
        let _ = self.owner.update(cx, |o, cx| {
            if let Some(t) = drag.token {
                let result = o.editor.finish_function_curve(drag.binding, t);
                o.complete_edit(result, cx);
            } else if drag.target.handle.is_none()
                && drag.address.valid(o)
                && o.editor.edit_target() != EditTarget::Motion
            {
                let result = o
                    .editor
                    .locate_function_input(drag.binding.document, drag.target.point.time);
                if o.editor.edit_target() == EditTarget::Character {
                    o.complete_preview_edit(result, cx);
                } else {
                    o.complete_edit(result, cx);
                }
            }
        });
    }
}
use zipzi_editor_core::CallKeySelection;
pub(super) struct RangeDrag {
    pub bounds: Bounds<Pixels>,
    pub lane: Option<String>,
    pub rectangle: bool,
    pub start: Point<Pixels>,
    pub current: Point<Pixels>,
    pub source: String,
    pub binding: zipzi_editor_core::TimelineBinding,
    pub positions: Vec<(f32, f32, String)>,
}

impl RangeDrag {
    fn position(&self, x: f32, y: f32) -> Point<Pixels> {
        point(
            self.bounds.left() + self.bounds.size.width * x,
            self.bounds.top() + px(5.) + (self.bounds.size.height - px(10.)) * y,
        )
    }
    fn contains(&self, p: Point<Pixels>, end: Point<Pixels>) -> bool {
        let x = self.start.x.min(end.x)..=self.start.x.max(end.x);
        let y = self.start.y.min(end.y)..=self.start.y.max(end.y);
        x.contains(&p.x) && (!self.rectangle || y.contains(&p.y))
    }
    pub fn finish(mut self, end: Point<Pixels>) -> Option<CallKeySelection> {
        let keys: Vec<_> = std::mem::take(&mut self.positions)
            .into_iter()
            .filter(|(x, y, _)| self.contains(self.position(*x, *y), end))
            .map(|(_, _, id)| id)
            .collect();
        (!keys.is_empty()).then_some(CallKeySelection {
            binding: self.binding,
            source: self.source,
            keys,
        })
    }
}

impl FunctionEditor {
    pub(super) fn focus_local_row(
        &self,
        at: &Address,
        source: &str,
    ) -> impl Fn(&mut Window, &mut App) -> bool + use<> {
        let owner = self.owner.clone();
        let focus = self.focus.clone();
        let id = self.id;
        let at = at.clone();
        let source = source.to_owned();
        move |w, cx| {
            let ok = owner
                .update(cx, |o, cx| {
                    if !at.valid(o)
                        || !o.prepare_property_inputs(at.document, w, cx)
                        || !at.valid(o)
                    {
                        return false;
                    }
                    let Some(binding) = o.editor.timeline_binding(id) else {
                        return false;
                    };
                    o.editor.set_call_key_selection(
                        binding,
                        Some(zipzi_editor_core::CallKeySelection {
                            binding,
                            source: source.to_owned(),
                            keys: vec![],
                        }),
                    );
                    o.redraw(cx);
                    true
                })
                .unwrap_or(false);
            if ok {
                w.focus(&focus, cx);
            }
            ok
        }
    }

    pub(super) fn local_key_button(
        &self,
        id: SharedString,
        at: &Address,
        source: &str,
        curve: CurveSource<'_>,
        enabled: bool,
        cx: &App,
    ) -> Button {
        let owner = self.owner.clone();
        let focus = self.focus_local_row(at, source);
        let stored = curve.has_key(at.at);
        let remove = match curve {
            CurveSource::Local(c) if !c.segments.is_empty() => {
                key_at(c, at.at).map(|k| k.id.clone())
            }
            _ => None,
        };
        let at = at.clone();
        let source = source.to_owned();
        crate::ui::keyframe_mark::KeyframeMark::from(Some(stored))
            .timeline_button(id, !enabled || (stored && remove.is_none()), None, cx)
            .on_click(move |_, w, cx| {
                if !focus(w, cx) {
                    return;
                }
                let _ = owner.update(cx, |o, cx| {
                    let result = if let Some(key) = &remove {
                        o.editor
                            .edit_function_curve(at.document, &source, key, Edit::Delete)
                    } else {
                        o.editor.key_function_selection(at.document)
                    };
                    o.complete_edit(result, cx);
                });
            })
    }
}
