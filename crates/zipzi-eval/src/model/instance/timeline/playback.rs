use super::*;
pub use crate::executor::Interruption;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LoopMode {
    #[default]
    Inherit,
    Once,
    Loop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackPhase {
    Queued,
    Playing,
    Paused,
    FadingOut,
    Ended,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaybackState {
    pub activation: u64,
    pub lane: u32,
    pub motion: MotionHandle,
    pub phase: PlaybackPhase,
    pub cycle: u64,
    pub local: f64,
    pub weight: f32,
    pub fade_out: f32,
    pub speed: f64,
    pub looping: bool,
    pub interruption: Option<Interruption>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifecycleKind {
    Started,
    Interrupted(Interruption),
    Completed,
    Ended,
    Cancelled,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LifecycleEvent {
    pub activation: u64,
    pub lane: u32,
    pub motion: MotionHandle,
    pub cycle: u64,
    pub kind: LifecycleKind,
}

impl Timeline {
    /// Delivery batch for the last successful advance. Seeking and restoring are silent.
    pub fn lifecycle(&self) -> &[LifecycleEvent] {
        &self.lifecycle
    }

    /// Terminal playbacks have no live cursor after their final sample.
    pub fn playback(&self, id: u64) -> Option<PlaybackState> {
        let cp = &self.state.display;
        if let Some(s) = cp.playing.iter().find(|s| s.activation == id) {
            return Some(*s);
        }
        let (index, a, m) = self.state.queue.playback(id)?;
        let phase = if cp.scheduler.queued(index, id) {
            PlaybackPhase::Queued
        } else if cp.scheduler.cancelled(id) {
            PlaybackPhase::Cancelled
        } else {
            PlaybackPhase::Ended
        };
        Some(PlaybackState {
            activation: id,
            lane: a.lane,
            motion: a.motion,
            phase,
            cycle: 0,
            local: 0.,
            weight: 0.,
            fade_out: 0.,
            speed: a.speed,
            looping: m.looping,
            interruption: None,
        })
    }

    pub(super) fn check_control(&self, at: f64, id: u64) -> Result<(), Status> {
        self.validate_enqueue(at)?;
        let s = self
            .playback(id)
            .ok_or_else(|| Status::error("MISSING_ACTIVATION", id.to_string()))?;
        if matches!(s.phase, PlaybackPhase::Ended | PlaybackPhase::Cancelled) {
            return Err(Status::error("INACTIVE_PLAYBACK", id.to_string()));
        }
        Ok(())
    }

    /// Freeze one motion clock and its envelope. Other layers and shared physics keep advancing.
    pub fn pause(&mut self, at: f64, id: u64, paused: bool) -> Result<(), Status> {
        self.check_control(at, id)?;
        let (index, ..) = self.state.queue.playback(id).unwrap();
        if !self.state.queue.due_by(index, at) {
            return Err(Status::error("NOT_STARTED", id.to_string()));
        }
        self.state.queue.pause(at, id, paused);
        Ok(())
    }
    /// Immediately retire this activation, or cancel it before its first update.
    pub fn cancel(&mut self, at: f64, id: u64) -> Result<(), Status> {
        self.check_control(at, id)?;
        self.state.queue.cancel(at, id);
        Ok(())
    }
}

impl PlaybackState {
    pub(super) fn sample(input: &Activation, s: &crate::executor::Sample) -> Self {
        let e = s.envelope;
        let progress = if e.enabled && e.spans.1 > 0. {
            e.remaining
                .map_or(0., |left| (1. - left / e.spans.1).clamp(0., 1.))
        } else if s.interruption.is_some() {
            1.
        } else {
            0.
        };
        let phase = if s.ended {
            PlaybackPhase::Ended
        } else if s.paused {
            PlaybackPhase::Paused
        } else if s.interruption.is_some() || progress > 0. {
            PlaybackPhase::FadingOut
        } else {
            PlaybackPhase::Playing
        };
        Self {
            activation: s.serial,
            lane: input.lane,
            motion: input.motion,
            phase,
            cycle: s.position.cycle,
            local: s.position.local.min(crate::time::key_time(s.period)),
            weight: e.contribution(),
            fade_out: progress,
            speed: input.speed,
            looping: s.looping,
            interruption: s.interruption,
        }
    }

    pub(super) fn report(
        &self,
        s: &crate::executor::Sample,
        delivery: &mut Delivery<'_>,
    ) -> Result<(), Status> {
        use LifecycleKind::*;
        let Some(out) = delivery.lifecycle.as_deref_mut() else {
            return Ok(());
        };
        let prior = delivery
            .delivered
            .playing
            .iter()
            .find(|p| p.activation == s.serial);
        let mut emit = |cycle, kind| {
            append_event(
                out,
                LifecycleEvent {
                    activation: self.activation,
                    lane: self.lane,
                    motion: self.motion,
                    cycle,
                    kind,
                },
            )
        };
        if s.started && !delivery.delivered.scheduler.consumed(s.index) {
            emit(self.cycle, Started)?;
        }
        if s.interrupted && prior.is_none_or(|p| p.interruption.is_none()) {
            emit(self.cycle, Interrupted(s.interruption.unwrap()))?;
        }
        if s.looping {
            let start = (self.cycle - s.interval.cycles()).max(prior.map_or(0, |p| p.cycle));
            for cycle in start..self.cycle {
                emit(cycle, Completed)?;
            }
        } else if self.local >= crate::time::key_time(s.period)
            && prior.is_none_or(|p| p.phase != PlaybackPhase::Ended)
        {
            emit(0, Completed)?;
        }
        if s.ended && prior.is_none_or(|p| p.phase != PlaybackPhase::Ended) {
            emit(self.cycle, Ended)?;
        }
        Ok(())
    }
}
