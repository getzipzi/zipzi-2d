//! Clip-local events in a half-open looping interval, in stable playback order.
pub use zipzi_contract::kernel_wire::AnimationRangeProgress;
use zipzi_contract::{document::MotionEvent, model::Status};

pub use zipzi_contract::authoring::reports::AnimationRangeEvents;
pub struct RangeEventIndex {
    bounds: std::ops::Range<f32>,
    events: Vec<MotionEvent>,
}
impl RangeEventIndex {
    pub fn new(events: &[MotionEvent], start: f32, end: f32) -> Result<Self, Status> {
        if !(start.is_finite() && end.is_finite() && start < end) {
            return Err(Status::error(
                "INVALID_EVENT_RANGE",
                "Expected a finite, increasing interval",
            ));
        }
        let bounds = start..end;
        let mut events: Vec<_> = events
            .iter()
            .filter(|e| bounds.contains(&e.time))
            .cloned()
            .collect();
        events.sort_by(|a, b| a.time.total_cmp(&b.time));
        Ok(Self { bounds, events })
    }
    /// The arrival event is included. Include departure only on a fresh start.
    pub fn between(
        &self,
        from: AnimationRangeProgress,
        to: AnimationRangeProgress,
        include_start: bool,
    ) -> Result<AnimationRangeEvents, Status> {
        if !self.bounds.contains(&from.local) || !self.bounds.contains(&to.local) || from > to {
            return Err(Status::error(
                "INVALID_EVENT_PROGRESS",
                "Progress must advance within the loop interval",
            ));
        }
        let departure = if include_start {
            self.events.partition_point(|e| e.time < from.local)
        } else {
            self.events.partition_point(|e| e.time <= from.local)
        };
        let arrival = self.events.partition_point(|e| e.time <= to.local);
        let mut result = AnimationRangeEvents::default();
        if from.cycle == to.cycle {
            result
                .head
                .extend_from_slice(&self.events[departure..arrival]);
        } else {
            result.full_cycles = to.cycle - from.cycle - 1;
            result.tail.extend_from_slice(&self.events[departure..]);
            result.head.extend_from_slice(&self.events[..arrival]);
            if result.full_cycles > 0 {
                result.cycle_events = self.events.clone();
            }
        }
        Ok(result)
    }
}
