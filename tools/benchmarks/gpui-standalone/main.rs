//! A native, display-paced workload. The same widget and geometry code runs on all three stacks.
use gpui_kit::{
    App, Bounds, Context, Entity, PROBE_STEP, PathBuilder, ScrollStrategy, StyleRefinement,
    UniformListScrollHandle, Window, WindowBounds, WindowOptions, canvas,
    component::slider::{Slider, SliderState, SliderValue},
    div, point,
    prelude::*,
    probe_time, px, rgb, size, uniform_list,
};
use std::{cell::Cell, rc::Rc, sync::atomic::Ordering};

const CASES: [&str; 5] = ["slider", "scroll", "timeline", "refresh", "mesh"];
const ROW_H: f32 = 30.;
const ROWS: usize = 512;
const ACTIVE: usize = 6;
const WARM: usize = 30;

#[derive(Default)]
struct Checks {
    row: Cell<usize>,
    painted: Cell<usize>,
}
struct Row {
    id: usize,
    slider: Entity<SliderState>,
    checks: Rc<Checks>,
}
impl Render for Row {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let SliderValue::Single(value) = self.slider.read(cx).value() else {
            unreachable!()
        };
        if self.id == ACTIVE {
            self.checks.row.set(value.round() as usize);
        }
        div()
            .id(("row", self.id))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .w_full()
            .h(px(ROW_H))
            .bg(rgb(if self.id % 2 == 0 { 0x293544 } else { 0x233040 }))
            .child(div().w(px(100.)).child(format!("Param {:03}", self.id)))
            .child(div().flex_1().child(Slider::new(&self.slider).horizontal()))
            .child(div().w(px(34.)).child(format!("{value:03.0}")))
    }
}
struct Viewport {
    paths: bool,
    phase: usize,
    checks: Rc<Checks>,
}
impl Render for Viewport {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let phase = self.phase;
        let paths = self.paths;
        let checks = self.checks.clone();
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                if !paths {
                    let mut paint = |x, y, width, height, color| {
                        window.paint_quad(gpui_kit::fill(
                            Bounds::new(
                                bounds.origin + point(px(x), px(y)),
                                size(px(width), px(height)),
                            ),
                            rgb(color),
                        ));
                    };
                    for row in 0..20 {
                        let y = 20. + row as f32 * 31.;
                        paint(12., y, 716., 28., 0x293544);
                        for key in 0..32 {
                            let x = 20. + key as f32 * 22. + (row % 3) as f32 * 3.;
                            paint(x, y + 11., 6., 6., 0x7998ab);
                        }
                    }
                    paint(16. + (phase % 230) as f32 * 3., 10., 2., 636., 0xff9863);
                    checks.painted.set(phase);
                    return;
                }
                let mut path = PathBuilder::stroke(px(1.));
                let t = phase as f32 * 0.06;
                let node = |i: usize, j: usize| {
                    let x = i as f32;
                    let y = j as f32;
                    bounds.origin
                        + point(
                            px(32. + x * 17. + (y * 0.24 + t).sin() * 10.),
                            px(32. + y * 18. + (x * 0.26 + t).cos() * 10.),
                        )
                };
                for j in 0..32 {
                    for i in 0..40 {
                        for (dx, dy) in [(1, 0), (0, 1), (1, 1)] {
                            path.move_to(node(i, j));
                            path.line_to(node(i + dx, j + dy));
                        }
                    }
                }
                window.paint_path(path.build().unwrap(), rgb(0x60acc2));
                checks.painted.set(phase);
            },
        )
        .size_full()
    }
}
struct Layout {
    rows: Rc<Vec<Entity<Row>>>,
    scroll: UniformListScrollHandle,
    viewport: Entity<Viewport>,
}
impl Render for Layout {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows.clone();
        div()
            .size_full()
            .flex()
            .bg(rgb(0x151d28))
            .text_color(rgb(0xd8e2ee))
            .text_size(px(13.))
            .child(
                div()
                    .w(px(196.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .children((0..28).map(|i| {
                        div()
                            .h(px(24.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .pl(px(10. + (i % 4) as f32 * 9.))
                            .gap_2()
                            .child(div().size(px(7.)).bg(rgb(0x8ea4b6)))
                            .child(format!("Layer {:02}", i))
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .overflow_hidden()
                    .bg(rgb(0x1d2633))
                    .child(
                        self.viewport
                            .clone()
                            .cached(StyleRefinement::default().size_full()),
                    ),
            )
            .child(
                uniform_list("params", rows.len(), move |r, _, _| {
                    r.map(|i| {
                        rows[i]
                            .clone()
                            .cached(StyleRefinement::default().w_full().h(px(ROW_H)))
                    })
                    .collect()
                })
                .track_scroll(&self.scroll)
                .w(px(330.))
                .h_full()
                .flex_none(),
            )
    }
}

struct Run {
    layout: Entity<Layout>,
    checks: Rc<Checks>,
    length: usize,
    tick: usize,
}
impl Run {
    fn schedule(mut self, window: &Window) {
        window.on_next_frame(move |w, cx| {
            let prev = self.tick;
            if prev > 0 && prev <= self.length * CASES.len() {
                let y = self
                    .layout
                    .read(cx)
                    .scroll
                    .0
                    .borrow()
                    .base_handle
                    .offset()
                    .y;
                let top = (-y.as_f32() / ROW_H).round() as usize;
                println!(
                    "CHECK {prev} {} {} {top}",
                    self.checks.row.get(),
                    self.checks.painted.get()
                );
            }
            self.tick += 1;
            let step = self.tick;
            if step > self.length * CASES.len() {
                PROBE_STEP.store(0, Ordering::Relaxed);
                if step > self.length * CASES.len() + 10 {
                    println!("DONE");
                    cx.quit();
                } else {
                    self.schedule(w);
                }
                return;
            }
            let case = CASES[(step - 1) / self.length];
            let frame = (step - 1) % self.length;
            PROBE_STEP.store(step, Ordering::Relaxed);
            let start = probe_time();
            let row_value = 1 + (frame * 3) % 99;
            let offset = frame * 2 % (ROWS - 30);
            match case {
                "slider" => {
                    let row = self.layout.read(cx).rows[ACTIVE].clone();
                    row.update(cx, |row, cx| {
                        row.slider
                            .update(cx, |s, cx| s.set_value(row_value as f32, w, cx));
                        cx.notify();
                    });
                }
                "scroll" => self.layout.update(cx, |l, cx| {
                    l.scroll.scroll_to_item_strict(offset, ScrollStrategy::Top);
                    cx.notify();
                }),
                "mesh" | "refresh" | "timeline" => {
                    let vp = self.layout.read(cx).viewport.clone();
                    vp.update(cx, |v, cx| {
                        v.phase = step;
                        v.paths = case == "mesh";
                        cx.notify();
                    });
                    if case == "refresh" {
                        w.refresh();
                    }
                }
                _ => unreachable!(),
            }
            let expected = match case {
                "slider" => row_value,
                "scroll" => offset,
                _ => step,
            };
            println!("STEP {step} {case} {frame} {expected} {start:.9}");
            self.schedule(w);
        });
    }
}

fn main() {
    let n: usize = std::env::args()
        .nth(1)
        .unwrap_or("120".into())
        .parse()
        .unwrap();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            let bounds = Bounds::centered(None, size(px(1280.), px(680.)), cx);
            let opened = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    inactive_frame_interval: None,
                    focus: false,
                    ..Default::default()
                },
                cx,
                move |w, cx| {
                    w.set_window_title("Zipzi · GPUI performance probe");
                    println!(
                        "CONFIG {:?} {} {WARM} {n}",
                        w.viewport_size(),
                        w.scale_factor()
                    );
                    let checks = Rc::new(Checks::default());
                    let rows = Rc::new(
                        (0..ROWS)
                            .map(|id| {
                                let slider = cx.new(|_| {
                                    SliderState::new()
                                        .min(0.)
                                        .max(100.)
                                        .default_value((id % 100) as f32)
                                });
                                cx.new(|_| Row {
                                    id,
                                    slider,
                                    checks: checks.clone(),
                                })
                            })
                            .collect(),
                    );
                    let viewport = cx.new(|_| Viewport {
                        phase: 0,
                        paths: false,
                        checks: checks.clone(),
                    });
                    let layout = cx.new(|_| Layout {
                        rows,
                        scroll: UniformListScrollHandle::new(),
                        viewport,
                    });
                    Run {
                        layout: layout.clone(),
                        checks,
                        length: n + WARM,
                        tick: 0,
                    }
                    .schedule(w);
                    layout
                },
            );
            #[cfg(feature = "legacy")]
            opened.unwrap();
            #[cfg(not(feature = "legacy"))]
            opened.detach_and_log_err(cx);
        });
}
