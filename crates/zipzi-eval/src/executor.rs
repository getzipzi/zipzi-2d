//! Playback decisions shared by frozen authoring sources and runtime plans.
use std::{collections::BTreeMap, sync::Arc};

/// Append-only within one frozen source. Readers and checkpoints share
/// immutable blocks and keep their own catalogue when a new slot is added.
pub struct Bindings<T> {
    inner: Arc<Catalogue<T>>,
}
type Catalogue<T> = (BTreeMap<String, usize>, Vec<Arc<T>>);
impl<T> Default for Bindings<T> {
    fn default() -> Self {
        Self {
            inner: Default::default(),
        }
    }
}
impl<T> Clone for Bindings<T> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}
impl<T> Bindings<T> {
    pub fn bind<E>(
        &mut self,
        id: &str,
        prepare: impl FnOnce() -> Result<T, E>,
    ) -> Result<usize, E> {
        if let Some(&slot) = self.inner.0.get(id) {
            return Ok(slot);
        }
        let block = Arc::new(prepare()?);
        let (keys, blocks) = Arc::make_mut(&mut self.inner);
        let slot = blocks.len();
        keys.insert(id.to_owned(), slot);
        blocks.push(block);
        Ok(slot)
    }
    pub fn block(&self, slot: usize) -> &T {
        &self.inner.1[slot]
    }
    pub fn estimated_bytes(&self, bytes: impl Fn(&T) -> usize) -> usize {
        self.inner
            .0
            .keys()
            .map(|id| id.capacity() + 512)
            .sum::<usize>()
            + self
                .inner
                .1
                .iter()
                .map(|v| bytes(v) + std::mem::size_of::<T>() + 32)
                .sum::<usize>()
    }
}
#[test]
fn failed_append_keeps_the_original_catalogue_and_slots() {
    let mut set = Bindings::default();
    let first = set.bind("first", || Ok::<_, ()>(1)).unwrap();
    let old = set.clone();
    assert!(set.bind("late", || Err(())).is_err());
    assert!(Arc::ptr_eq(&old.inner, &set.inner));
    assert_eq!(set.bind("late", || Ok::<_, ()>(2)), Ok(1));
    assert_eq!(set.bind("first", || Err(())), Ok(first));
    assert!(std::ptr::eq(old.block(first), set.block(first)));
    assert_eq!(old.inner.1.len(), 1);
}

mod schedule;
pub(crate) use schedule::Transitions;
pub use schedule::{due, Clock, Interruption, Queue, Sample, Scheduler, Timing};
mod history;
pub use history::{replay, CheckpointTime, SeekCache, SeekCacheStats};
mod expression;
pub use expression::{Expression, ExpressionSample, ExpressionTransition, Expressions, Weights};
mod control;
pub use control::{controls, input, Stage};

/// A request carries mutable history only while advancing. Observations
/// re-enter at the rig projection with a read-only copy of its inputs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Output {
    History,
    Display,
    Observe,
}

/// A failed control or rig pass cannot publish a new display. A hidden
/// update still resolves every dependency of the next integration step.
#[inline]
pub fn frame<S, E>(
    state: &mut S,
    output: Output,
    controls: impl FnOnce(&mut S) -> Result<(), E>,
    solve: impl FnOnce(&mut S, bool) -> Result<(), E>,
    publish: impl FnOnce(&mut S),
) -> Result<(), E> {
    if output != Output::Observe {
        controls(state)?;
    }
    solve(state, output != Output::History)?;
    if output == Output::Display {
        publish(state);
    }
    Ok(())
}

#[test]
fn inspection_and_hidden_steps_cannot_republish_or_reintegrate() {
    let mut counts = [0; 3];
    for output in [Output::History, Output::Display, Output::Observe] {
        frame(
            &mut counts,
            output,
            |c| {
                c[0] += 1;
                Ok::<_, ()>(())
            },
            |c, draw| {
                c[1] += usize::from(draw);
                Ok(())
            },
            |c| c[2] += 1,
        )
        .unwrap();
    }
    assert_eq!(counts, [2, 2, 1]);
    assert!(frame(
        &mut counts,
        Output::Display,
        |_| Ok(()),
        |_, _| Err(()),
        |_| panic!()
    )
    .is_err());
}
