//! Range playback uses a single clip-local phase and an independent event cursor.
use super::*;
use crate::{TimelineLoopRange, represented_timeline_frame};
use zipzi_animation::RangeEventIndex;
pub use zipzi_animation::{AnimationRangeEvents, AnimationRangeProgress};

pub(super) struct RangePlayback {
    bounds: TimelineLoopRange,
    units_per_second: f64,
    width: f64,
    offset: f64,
    initial_local: f32,
    pub elapsed: f64,
    pub progress: AnimationRangeProgress,
    pub shown: Option<AnimationRangeProgress>,
    sdk_cycle: u64,
    include_first: bool,
    events: RangeEventIndex,
    pub clip: Arc<zipzi_core::document::MotionClipView>,
}

impl RangePlayback {
    pub fn new(
        bounds: TimelineLoopRange,
        head: f32,
        sdk_cycle: u64,
        resume: bool,
        clip: Arc<zipzi_core::document::MotionClipView>,
    ) -> Result<Self> {
        let start = bounds.start as f32;
        let end = bounds.end as f32;
        let inside = start <= head && head < end;
        let local = if inside { head } else { start };
        let frame = |time| represented_timeline_frame(time, clip.fps);
        let fps = f64::from(clip.fps);
        // Keep frame-aligned endpoints in frame units so subtracting two
        // rounded seconds values cannot shift a loop boundary.
        let (units_per_second, width, head_offset) =
            if let Some((first, last)) = frame(bounds.start).zip(frame(bounds.end)) {
                let head = frame(f64::from(local)).unwrap_or(f64::from(local) * fps);
                (fps, last - first, head - first)
            } else {
                (
                    1.,
                    bounds.end - bounds.start,
                    f64::from(local) - bounds.start,
                )
            };
        let offset = if local == start { 0. } else { head_offset };
        let events = RangeEventIndex::new(&clip.events, start, end)?;
        Ok(Self {
            bounds,
            units_per_second,
            width,
            offset,
            initial_local: local,
            elapsed: 0.,
            progress: AnimationRangeProgress { cycle: 0, local },
            shown: None,
            sdk_cycle,
            include_first: !(inside && resume),
            events,
            clip,
        })
    }

    pub fn update(&mut self, elapsed: f64) {
        self.elapsed = self.elapsed.max(elapsed);
        let phase = self.offset + self.elapsed * self.units_per_second;
        let mut cycle = (phase / self.width).floor();
        let cycle_start = |cycle| (cycle * self.width - self.offset) / self.units_per_second;
        // Compare in clock seconds so rounding the phase cannot advance or
        // delay a wrap at the represented boundary.
        if self.elapsed >= cycle_start(cycle + 1.) {
            cycle += 1.;
        } else if cycle > 0. && self.elapsed < cycle_start(cycle) {
            cycle -= 1.;
        }
        let remainder = self.elapsed - cycle_start(cycle);
        self.progress = AnimationRangeProgress {
            cycle: cycle as u64,
            local: ((self.bounds.start + remainder) as f32).clamp(
                self.bounds.start as f32,
                (self.bounds.end as f32).next_down(),
            ),
        };
    }

    pub fn sample_time(&self, mode: AnimationPreviewMode) -> Result<f32> {
        if mode == AnimationPreviewMode::Editing {
            return Ok(self.progress.local);
        }
        Ok(zipzi_animation::canonical_motion_seek_time(
            &self.clip,
            self.sdk_cycle,
            self.progress.local,
        )?)
    }

    pub fn present(&mut self, progress: AnimationRangeProgress) -> AnimationRangeEvents {
        let from = self.shown.unwrap_or(AnimationRangeProgress {
            cycle: 0,
            local: self.initial_local,
        });
        let Ok(events) = self.events.between(from, progress, self.include_first) else {
            return AnimationRangeEvents::default();
        };
        self.shown = Some(progress);
        self.include_first = false;
        events
    }
}

impl AnimationSession {
    pub(super) fn prepare_range_playback(
        &self,
        bounds: TimelineLoopRange,
        clip: Arc<zipzi_core::document::MotionClipView>,
        resume: bool,
    ) -> Result<(RangePlayback, f32)> {
        let sdk_cycle = self
            .result_position
            .as_ref()
            .map_or(0, |position| position.loop_index);
        let run = RangePlayback::new(bounds, self.edit_time, sdk_cycle, resume, clip)?;
        let time = run.sample_time(self.preview_mode)?;
        Ok((run, time))
    }

    pub fn is_range_playing(&self) -> bool {
        self.range_playback.is_some()
    }

    /// The desktop wall clock anchors this value, applying playback speed once.
    pub fn playback_clock_time(&self) -> f64 {
        self.range_playback
            .as_ref()
            .map_or(f64::from(self.time), |run| run.elapsed)
    }

    pub fn range_events(&self) -> &AnimationRangeEvents {
        &self.range_events
    }

    pub(crate) fn reset_range_playback(&mut self) {
        self.range_playback = None;
        self.range_resume = None;
        self.range_events = AnimationRangeEvents::default();
        self.barrier();
    }
}
