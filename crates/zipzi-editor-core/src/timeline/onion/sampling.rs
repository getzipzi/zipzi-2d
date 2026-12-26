use super::{OnionSampling, OnionSettings};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OnionSample {
    pub position: f32,
    pub fixed: bool,
    pub color: u32,
    pub opacity: f32,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Ruler {
    pub current: f32,
    pub bounds: (f64, f64),
    pub fps: Option<f32>,
    pub looping: bool,
}

#[derive(Clone, Copy)]
struct Point {
    position: f32,
    side: usize,
    distance: f64,
    fixed: bool,
}

impl Ruler {
    /// Sample independently on each side, then merge pins.
    /// Collisions keep a pin or the closest approach around the loop.
    pub fn samples(
        &self,
        settings: OnionSettings,
        pins: &[f32],
        mut keys: Vec<f32>,
    ) -> Vec<OnionSample> {
        let (lo, hi) = self.bounds;
        let span = hi - lo;
        let valid = |p: f32| (lo as f32..=hi as f32).contains(&p);
        if !settings.enabled || !span.is_finite() || span <= 0. || !valid(self.current) {
            return vec![];
        }
        let range = settings.range(self.fps.is_some());
        // Do interval arithmetic in ruler units. Working in whole frames
        // avoids a remainder just short of the loop period at the seam.
        let scale = f64::from(self.fps.unwrap_or(1.));
        let coordinate = |time: f64| {
            self.fps
                .and_then(|fps| zipzi_animation::represented_timeline_frame(time, fps))
                .unwrap_or(time * scale)
        };
        let current = coordinate(f64::from(self.current).clamp(lo, hi));
        // Repeating controls alias their upper bound to the lower one.
        // Motion endpoints can be two different authored poses.
        let repeat = self.looping && self.fps.is_none();
        // Time rulers include the last authored frame. One frame after it
        // is the first frame of the next cycle.
        let start = coordinate(lo);
        let period = coordinate(hi) - start + if self.fps.is_some() { 1. } else { 0. };
        let mut points = Vec::new();
        let seam = |p: f32| {
            if repeat && p == hi as f32 {
                lo as f32
            } else {
                p
            }
        };
        let mut add = |position: f32, side, distance, fixed| {
            if !valid(position) {
                return;
            }
            let same = seam(position) == seam(self.current);
            if !same || fixed {
                points.push(Point {
                    position,
                    side,
                    distance: if same { 0. } else { distance },
                    fixed,
                });
            }
        };
        for &p in pins {
            add(
                p,
                usize::from(p > self.current),
                (coordinate(f64::from(p)) - current).abs(),
                true,
            );
        }
        keys.retain(|&p| valid(p) && seam(p) != seam(self.current));
        keys.sort_unstable_by(f32::total_cmp);
        keys.dedup();
        if repeat && keys.first() == Some(&(lo as f32)) && keys.last() == Some(&(hi as f32)) {
            keys.pop();
        }
        let split = keys.partition_point(|&p| p < self.current);
        let (before, after) = keys.split_at(split);
        for (side, count) in range.counts.into_iter().enumerate() {
            let count = count.min(OnionSettings::MAX_COUNT) as usize;
            let sign = if side == 0 { -1. } else { 1. };
            match range.sampling {
                OnionSampling::Keys => {
                    let ordered = after.iter().chain(before);
                    let mut visit = |&p: &f32| {
                        let d = sign * (coordinate(f64::from(p)) - current);
                        if d > 0. || self.looping {
                            add(p, side, if d > 0. { d } else { period + d }, false);
                        }
                    };
                    if side == 0 {
                        ordered.rev().take(count).for_each(&mut visit);
                    } else {
                        ordered.take(count).for_each(&mut visit);
                    }
                }
                OnionSampling::Interval => {
                    let step = if self.fps.is_some() {
                        f64::from(range.interval)
                    } else {
                        span * f64::from(range.interval) / 100.
                    };
                    for i in 1..=count {
                        let d = step * i as f64;
                        if !d.is_finite() || d <= 0. || self.looping && d >= period {
                            break;
                        }
                        let mut p = current + sign * d;
                        if self.looping && (repeat || !valid((p / scale) as f32)) {
                            p = start + (p - start).rem_euclid(period);
                        }
                        add((p / scale) as f32, side, d, false);
                    }
                }
            }
        }
        points.sort_by(|a, b| {
            seam(a.position)
                .partial_cmp(&seam(b.position))
                .expect("finite ruler coordinate")
                .then(b.fixed.cmp(&a.fixed))
                .then(a.distance.total_cmp(&b.distance))
        });
        points.dedup_by(|a, b| seam(a.position) == seam(b.position));
        points.sort_by(|a, b| a.distance.total_cmp(&b.distance).then(a.side.cmp(&b.side)));
        let mut alpha = [f32::from(settings.opacity_percent.min(100)) / 100.; 2];
        points
            .into_iter()
            .map(|p| {
                let opacity = if seam(p.position) == seam(self.current) {
                    0.
                } else {
                    alpha[p.side]
                };
                if settings.fade && opacity > 0. {
                    alpha[p.side] *= 0.6
                }
                OnionSample {
                    position: p.position,
                    fixed: p.fixed,
                    color: settings.colors[p.side],
                    opacity,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ruler() -> Ruler {
        Ruler {
            current: 5.,
            bounds: (0., 10.),
            fps: None,
            looping: false,
        }
    }

    fn enabled() -> OnionSettings {
        OnionSettings {
            enabled: true,
            ..Default::default()
        }
    }

    #[test]
    fn pins_merge_with_keys_and_the_current_pin_is_only_a_marker() {
        let keys = vec![4., 8., 5., 4., 3., 12., f32::NAN];
        let pins = [4., 5., 2., -1.];
        assert!(
            ruler()
                .samples(Default::default(), &pins, keys.clone())
                .is_empty()
        );
        let samples = ruler().samples(enabled(), &pins, keys);
        assert_eq!(
            samples
                .iter()
                .map(|s| (s.position, s.fixed))
                .collect::<Vec<_>>(),
            [(5., true), (4., true), (2., true), (8., false)]
        );
        assert_eq!(samples[0].opacity, 0.);
        assert_eq!(samples[1].opacity, 0.3);
        assert_eq!(samples[1].color, 0xff5252);
        assert!((samples[2].opacity - 0.18).abs() < 1e-6);
        assert_eq!(samples[3].color, 0x448aff);
        assert_eq!(samples[3].opacity, 0.3);
    }

    #[test]
    fn loop_wraps_to_nearest_distinct_keys_without_repeating_the_seam() {
        let mut axis = Ruler {
            looping: true,
            current: 0.,
            ..ruler()
        };
        let mut settings = enabled();
        settings.parameter.counts = [8, 8];
        let samples = axis.samples(settings, &[], vec![0., 2., 9., 10., 8.]);
        assert_eq!(samples.len(), 3);
        assert_eq!(
            (samples[0].position, samples[0].color),
            (9., settings.colors[0])
        );
        assert_eq!(
            samples.iter().find(|s| s.position == 2.).unwrap().color,
            settings.colors[1]
        );
        axis.current = 9.;
        let samples = axis.samples(enabled(), &[], vec![0., 1., 8., 10.]);
        assert_eq!(samples.len(), 2);
        assert!(
            samples
                .iter()
                .any(|s| s.position == 0. && s.color == settings.colors[1])
        );
    }

    #[test]
    fn interval_uses_frames_or_domain_percent_and_stops_at_bounds() {
        let mut settings = enabled();
        settings.parameter.sampling = OnionSampling::Interval;
        settings.parameter.counts = [2, 1];
        settings.time.interval = 2;
        settings.time.counts = [2, 1];
        let mut axis = Ruler {
            current: 0.,
            bounds: (-1., 1.),
            ..ruler()
        };
        let positions = |a: &Ruler, s| {
            a.samples(s, &[], vec![0.6])
                .iter()
                .map(|p| p.position)
                .collect::<Vec<_>>()
        };
        assert_eq!(positions(&axis, settings), [-0.2, 0.2, -0.4]);
        axis.fps = Some(4.);
        assert_eq!(positions(&axis, settings), [-0.5, 0.5, -1.]);
        axis.current = 1.;
        assert_eq!(positions(&axis, settings), [0.5, 0.]);
        axis.looping = true;
        settings.time.counts = [1, 1];
        assert_eq!(positions(&axis, settings), [0.5, -0.75]);
        settings.time.counts = [0, 0];
        assert!(positions(&axis, settings).is_empty());
    }

    #[test]
    fn motion_endpoints_and_frame_grid_preserve_authored_coordinates() {
        let mut axis = Ruler {
            bounds: (0., 2.),
            fps: Some(30.),
            current: 0.,
            looping: true,
        };
        let mut keys = enabled();
        keys.time.sampling = OnionSampling::Keys;
        let result = axis.samples(keys, &[], vec![0., 2.]);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].position, 2.);
        assert_eq!(result[0].opacity, 0.3);
        axis.current = 7. / 30.;
        let mut settings = enabled();
        settings.time.counts = [1, 1];
        let samples = axis.samples(settings, &[6. / 30., 8. / 30.], vec![]);
        assert_eq!(samples.len(), 2);
        assert!(samples.iter().all(|s| s.fixed));
        let samples = axis.samples(keys, &[0.], vec![-0.]);
        assert_eq!(samples.len(), 1);
        assert!(samples[0].fixed);
    }

    #[test]
    fn time_samples_move_one_frame_at_a_time_including_across_the_loop_seam() {
        for fps in [24., 29.97, 30., 60.] {
            let time = |n: i32| (f64::from(n) / f64::from(fps)) as f32;
            for first in [0, 13] {
                let last = first + 60;
                for frame in first..=last {
                    let axis = Ruler {
                        current: time(frame),
                        bounds: (time(first).into(), time(last).into()),
                        fps: Some(fps),
                        looping: true,
                    };
                    let samples = axis.samples(enabled(), &[], vec![time(first + 5), time(last)]);
                    let expected = [-1, 1, -2, 2].map(|offset| {
                        let n = first + (frame + offset - first).rem_euclid(last - first + 1);
                        (time(n), enabled().colors[usize::from(offset > 0)])
                    });
                    assert_eq!(
                        samples
                            .iter()
                            .map(|s| (s.position, s.color))
                            .collect::<Vec<_>>(),
                        expected,
                        "fps {fps} at frame {frame}"
                    );
                }
            }
        }
    }

    #[test]
    fn pins_are_scoped_to_motion_parameter_and_definition_input() {
        use crate::{OnionAxis, OnionSkin};
        let mut skin = OnionSkin::default();
        let motion = OnionAxis::Motion("a".into());
        let input = OnionAxis::Input {
            definition: "f".into(),
            input: "a".into(),
        };
        for p in [0.5, -0., 0., f32::INFINITY, 0.5] {
            skin.pin(motion.clone(), p);
        }
        skin.pin(input.clone(), -2.);
        assert_eq!(skin.pins(&motion), [0., 0.5]);
        assert!(skin.pins(&OnionAxis::Parameter("a".into())).is_empty());
        skin.clear_pins(&motion);
        assert_eq!(skin.pins(&input), [-2.]);
    }
}
