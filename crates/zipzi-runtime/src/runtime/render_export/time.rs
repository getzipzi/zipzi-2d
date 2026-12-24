use crate::{error, Result};
use zipzi_animation::represented_timeline_frame;
use zipzi_contract::render_export::{RenderIssue, RenderRange, RenderRate, RenderTime};
use zipzi_core::document::MotionClipView;

pub(super) struct Schedule {
    pub time: RenderTime,
    pub issues: Vec<RenderIssue>,
    #[cfg_attr(not(any(feature = "gpu-observation", test)), allow(dead_code))]
    cycle: Option<ClipCycle>,
}

// Keep the cycle in author-frame units until a pose is requested. Converting
// the absolute timestamp to f32 before wrapping can select the previous tail.
#[derive(Clone, Copy)]
#[cfg_attr(not(any(feature = "gpu-observation", test)), allow(dead_code))]
struct ClipCycle {
    author_fps: f64,
    last_frame: f64,
    period_frames: f64,
    start_frame: f64,
}

impl ClipCycle {
    fn new(clip: &MotionClipView, range: RenderRange, exact_loop: bool) -> Self {
        let author_fps = f64::from(clip.fps);
        let duration = f64::from(clip.duration);
        let last_frame =
            represented_timeline_frame(duration, clip.fps).unwrap_or(duration * author_fps);
        let period_frames = last_frame + f64::from(!exact_loop);
        let start_frame = match range {
            RenderRange::AuthorFrames { start, .. } => start as f64,
            RenderRange::Seconds { start, .. } => start * author_fps,
            RenderRange::FullClip { .. } => 0.,
        };
        Self {
            author_fps,
            last_frame,
            period_frames,
            start_frame: if period_frames > 0. {
                start_frame % period_frames
            } else {
                0.
            },
        }
    }

    fn duration(self, cycles: u32) -> f64 {
        self.period_frames * f64::from(cycles) / self.author_fps
    }

    #[cfg(any(feature = "gpu-observation", test))]
    fn pose_seconds(self, frame: u32, fps: RenderRate) -> f64 {
        let length = self.period_frames;
        let ticks = u64::from(frame) * u64::from(fps.den);
        let elapsed_frames = ticks as f64 * self.author_fps / f64::from(fps.num);
        let local = (self.start_frame + elapsed_frames % length) % length;
        local.min(self.last_frame) / self.author_fps
    }
}

fn invalid(message: &str) -> zipzi_sdk::Status {
    error("INVALID_RENDER_TIME", message)
}

impl Schedule {
    pub fn new(
        rate: RenderRate,
        range: RenderRange,
        clip: Option<&MotionClipView>,
        exact_loop: bool,
    ) -> Result<Self> {
        let fps = normalized(rate)?;
        let cycle = clip
            .filter(|clip| clip.looping)
            .map(|clip| ClipCycle::new(clip, range, exact_loop));
        let (start, end, include_last, author_span) = match range {
            RenderRange::Seconds { start, end } => (start, end, false, None),
            RenderRange::AuthorFrames { start, end } => {
                let clip = clip.ok_or_else(|| invalid("Author frames require a direct clip"))?;
                if start >= end {
                    return Err(invalid("Expected a nonempty range of author frames"));
                }
                let author_fps = f64::from(clip.fps);
                (
                    start as f64 / author_fps,
                    end as f64 / author_fps,
                    false,
                    Some((end - start) as f64 / author_fps),
                )
            }
            RenderRange::FullClip { cycles } => {
                let clip =
                    clip.ok_or_else(|| invalid("Combined playback requires an explicit range"))?;
                if cycles == 0 || (!clip.looping && cycles != 1) {
                    return Err(invalid(
                        "A full clip needs a positive cycle count; one-shot clips use one cycle",
                    ));
                }
                if let Some(cycle) = cycle {
                    let end = cycle.duration(cycles);
                    (0., end, false, None)
                } else {
                    let duration = f64::from(clip.duration);
                    let end = represented_timeline_frame(duration, clip.fps)
                        .map_or(duration, |frame| frame / f64::from(clip.fps));
                    (0., end, true, None)
                }
            }
        };
        if !start.is_finite()
            || !end.is_finite()
            || start < 0.
            || end < start
            || (end == start && !include_last)
            || !(end as f32).is_finite()
        {
            return Err(invalid(
                "Expected a finite, nonnegative source time range representable by the evaluator",
            ));
        }
        // Author frame indices are exact. Subtract them before converting the
        // span to seconds so a nonzero origin cannot add a presentation frame.
        let (grid_start, grid_end) = author_span.map_or((start, end), |span| (0., span));
        let covered = first_frame_at_or_after(grid_start, grid_end, fps)?;
        let frame_count = covered
            .checked_add(u32::from(include_last))
            .ok_or_else(|| invalid("Frame count exceeds the representable range"))?;
        let display_seconds = offset(frame_count, fps);
        let mut issues = Vec::new();
        if let Some(cycle) = cycle.filter(|_| matches!(range, RenderRange::FullClip { .. })) {
            let author_fps = cycle.author_fps;
            let period = cycle.duration(1);
            let frames = (period * f64::from(fps.num) / f64::from(fps.den)).round();
            let nearest_period = frames * f64::from(fps.den) / f64::from(fps.num);
            if period != nearest_period {
                issues.push(RenderIssue {
                    code: "INEXACT_LOOP".into(),
                    message: format!(
                        "The closest whole-frame cycle differs by {:+.9} seconds. Try the authored {author_fps} fps or adjust the clip duration.",
                        nearest_period - period,
                    ),
                    blocking: exact_loop,
                });
            }
        } else if exact_loop {
            return Err(invalid("An exact loop requires a full looping clip"));
        }
        if !include_last && grid_start + display_seconds != grid_end {
            issues.push(RenderIssue {
                code: "FRAME_ROUNDING".into(),
                message: format!(
                    "The source range is {:.9} seconds; {} frames display for {:.9} seconds.",
                    grid_end - grid_start,
                    frame_count,
                    display_seconds,
                ),
                blocking: false,
            });
        }
        Ok(Self {
            time: RenderTime {
                fps,
                start_seconds: start,
                source_end_seconds: end,
                frame_count,
                display_seconds,
            },
            issues,
            cycle,
        })
    }

    #[cfg(any(feature = "gpu-observation", test))]
    pub fn sample_seconds(&self, frame: u32) -> f64 {
        match self.cycle {
            Some(cycle) => cycle.pose_seconds(frame, self.time.fps),
            None => self.time.start_seconds + offset(frame, self.time.fps),
        }
    }

    /// Compared only for the same clip and content. Keep the original phase
    /// within a held tail, since it affects when subsequent frames wrap.
    #[cfg(feature = "gpu-observation")]
    pub fn bounds_cache_origin(&self) -> f64 {
        self.cycle
            .map_or(self.time.start_seconds, |cycle| cycle.start_frame)
    }
}

fn normalized(rate: RenderRate) -> Result<RenderRate> {
    if rate.num == 0 || rate.den == 0 {
        return Err(invalid(
            "Frame rate numerator and denominator must be positive",
        ));
    }
    let (mut divisor, mut remainder) = (rate.num, rate.den);
    while remainder != 0 {
        (divisor, remainder) = (remainder, divisor % remainder);
    }
    Ok(RenderRate {
        num: rate.num / divisor,
        den: rate.den / divisor,
    })
}

/// Convert a frame number using its integer time base rather than stepping a clock.
fn offset(frame: u32, rate: RenderRate) -> f64 {
    (u64::from(frame) * u64::from(rate.den)) as f64 / f64::from(rate.num)
}

fn first_frame_at_or_after(start: f64, end: f64, rate: RenderRate) -> Result<u32> {
    if start == end {
        return Ok(0);
    }
    let index = ((end - start) * f64::from(rate.num) / f64::from(rate.den)).ceil();
    if index > f64::from(u32::MAX) + 1. {
        return Err(invalid("Frame count exceeds the representable range"));
    }
    // Compare against the same presentation grid used for sampling. This resolves
    // a rounding error in the duration multiplication without a time tolerance.
    let mut index = index as u64;
    let at = |frame: u64| {
        start + (u128::from(frame) * u128::from(rate.den)) as f64 / f64::from(rate.num)
    };
    if index > 1 && at(index - 1) >= end {
        index -= 1;
    } else if at(index) < end {
        index += 1;
    }
    u32::try_from(index).map_err(|_| invalid("Frame count exceeds the representable range"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rate(num: u32, den: u32) -> RenderRate {
        RenderRate { num, den }
    }

    fn clip(duration: f32, looping: bool) -> MotionClipView {
        MotionClipView {
            id: "clip".into(),
            name: "Clip".into(),
            duration,
            fps: 30.,
            looping,
            restricted_beziers: false,
            fade_in: None,
            fade_out: None,
            execution_order: Vec::new(),
            track_order: vec![],
            tracks: Default::default(),
            events: Default::default(),
            extensions: Default::default(),
            meta_extensions: Default::default(),
            opaque_source_ids: None,
            opaque_source_content_hash: None,
            skeletal: None,
        }
    }

    #[test]
    fn author_frame_ranges_count_the_span_independently_of_the_origin() {
        let clip = clip(1., false);
        for (start, end) in [(5, 6), (1, 6), (2, 13)] {
            let schedule = Schedule::new(
                rate(30, 1),
                RenderRange::AuthorFrames { start, end },
                Some(&clip),
                false,
            )
            .unwrap();
            assert_eq!(u64::from(schedule.time.frame_count), end - start);
            assert!(schedule.issues.is_empty());
        }
    }

    #[test]
    fn exact_loop_samples_repeat_the_first_pose_at_each_boundary() {
        let clip = clip(4., true);
        let schedule = Schedule::new(
            rate(60, 1),
            RenderRange::FullClip { cycles: 3 },
            Some(&clip),
            true,
        )
        .unwrap();
        assert_eq!(schedule.time.frame_count, 720);
        assert_eq!(schedule.time.source_end_seconds, 12.);
        for frame in 0..720 {
            assert_eq!(schedule.sample_seconds(frame), f64::from(frame % 240) / 60.);
        }
    }

    #[test]
    fn native_loop_holds_tail_and_compares_adjacent_float_values() {
        let duration: f32 = 239. / 30.;
        for (duration, expected) in [
            (duration.next_down(), 240),
            (duration, 240),
            (duration.next_up(), 241),
        ] {
            let clip = clip(duration, true);
            let plan = Schedule::new(
                rate(30, 1),
                RenderRange::FullClip { cycles: 1 },
                Some(&clip),
                false,
            )
            .unwrap();
            assert_eq!(plan.time.frame_count, expected);
        }
        let clip = clip(duration, true);
        let plan = Schedule::new(
            rate(60, 2),
            RenderRange::FullClip { cycles: 2 },
            Some(&clip),
            false,
        )
        .unwrap();
        assert_eq!(plan.time.fps, rate(30, 1));
        assert_eq!(plan.time.frame_count, 480);
        assert_eq!(plan.sample_seconds(239), 239. / 30.);
        assert_eq!(plan.sample_seconds(240), 0.);
        assert!(plan.issues.is_empty());
    }

    #[test]
    fn still_pose_and_one_shot_cover_last_pose() {
        for (duration, frames) in [(0., 1), (1. / 30., 2), (0.04, 3)] {
            let clip = clip(duration, false);
            let plan = Schedule::new(
                rate(30, 1),
                RenderRange::FullClip { cycles: 1 },
                Some(&clip),
                false,
            )
            .unwrap();
            assert_eq!(plan.time.frame_count, frames);
        }
    }

    #[test]
    fn fractional_rate_preserves_half_open_end_and_detects_overflow() {
        let fps = rate(24_000, 1_001);
        let end = offset(240, fps);
        for (end, frames) in [(end.next_down(), 240), (end, 240), (end.next_up(), 241)] {
            let plan =
                Schedule::new(fps, RenderRange::Seconds { start: 0., end }, None, false).unwrap();
            assert_eq!(plan.time.frame_count, frames);
        }
        assert!(Schedule::new(
            fps,
            RenderRange::Seconds {
                start: 0.,
                end: 1e12
            },
            None,
            false
        )
        .is_err());
        assert!(Schedule::new(
            rate(0, 1),
            RenderRange::Seconds { start: 0., end: 1. },
            None,
            false
        )
        .is_err());
    }

    #[test]
    fn exact_loop_is_a_plan_issue_when_output_rate_cannot_close_cycle() {
        let clip = clip(239. / 30., true);
        let plan = Schedule::new(
            rate(24_000, 1_001),
            RenderRange::FullClip { cycles: 1 },
            Some(&clip),
            true,
        )
        .unwrap();
        assert!(plan
            .issues
            .iter()
            .any(|issue| issue.code == "INEXACT_LOOP" && issue.blocking));
    }
}
