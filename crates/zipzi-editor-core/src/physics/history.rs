use super::PhysicsPreviewInput;
use std::sync::Arc;

const BLOCK_SIZE: usize = 64;

#[derive(Debug)]
struct Block {
    previous: Option<Arc<Block>>,
    records: Arc<Vec<Arc<PhysicsPreviewInput>>>,
}

impl Drop for Block {
    fn drop(&mut self) {
        // Releasing a long audition should use a constant amount of stack.
        let mut previous = self.previous.take();
        while let Some(block) = previous.and_then(|block| Arc::try_unwrap(block).ok()) {
            let mut block = block;
            previous = block.previous.take();
        }
    }
}

/// A frozen prefix of a live physics audition. Cloning a prefix shares its
/// completed blocks and tail. Appending copies at most one block of handles.
#[derive(Clone, Debug, Default)]
pub struct PhysicsInputHistory {
    previous: Option<Arc<Block>>,
    tail: Arc<Vec<Arc<PhysicsPreviewInput>>>,
    len: usize,
}

impl PhysicsInputHistory {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn last(&self) -> Option<&PhysicsPreviewInput> {
        self.tail.last().map(Arc::as_ref)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn push(&mut self, input: PhysicsPreviewInput) {
        self.push_shared(Arc::new(input));
    }

    fn push_shared(&mut self, input: Arc<PhysicsPreviewInput>) {
        if self.tail.len() == BLOCK_SIZE {
            self.previous = Some(Arc::new(Block {
                previous: self.previous.take(),
                records: std::mem::replace(
                    &mut self.tail,
                    Arc::new(Vec::with_capacity(BLOCK_SIZE)),
                ),
            }));
        }
        Arc::make_mut(&mut self.tail).push(input);
        self.len += 1;
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&PhysicsPreviewInput) -> bool) {
        let prefix = self.iter_handles_from(0);
        let mut first = None;
        let mut rest = Vec::new();
        for (index, input) in prefix.enumerate() {
            if keep(input) {
                if first.is_some() {
                    rest.push(input.clone());
                }
            } else if first.is_none() {
                first = Some(index);
            }
        }
        if let Some(count) = first {
            let mut branch = Self::default();
            self.iter_handles_from(0)
                .take(count)
                .cloned()
                .chain(rest)
                .for_each(|input| branch.push_shared(input));
            *self = branch;
        }
    }

    fn reverse_blocks(&self) -> impl Iterator<Item = &[Arc<PhysicsPreviewInput>]> {
        std::iter::once(self.tail.as_slice()).chain(
            std::iter::successors(self.previous.as_deref(), |block| block.previous.as_deref())
                .map(|block| block.records.as_slice()),
        )
    }

    pub(super) fn reverse(&self) -> impl Iterator<Item = &PhysicsPreviewInput> {
        self.reverse_blocks()
            .flat_map(|block| block.iter().rev().map(Arc::as_ref))
    }

    fn get(&self, index: usize) -> Option<&Arc<PhysicsPreviewInput>> {
        let mut end = self.len;
        for block in self.reverse_blocks() {
            let start = end - block.len();
            if index >= start {
                return block.get(index - start);
            }
            end = start;
        }
        None
    }

    fn iter_handles_from(&self, start: usize) -> impl Iterator<Item = &Arc<PhysicsPreviewInput>> {
        let mut end = self.len;
        let mut slices = Vec::new();
        for block in self.reverse_blocks() {
            if end <= start {
                break;
            }
            end -= block.len();
            slices.push(&block[start.saturating_sub(end)..]);
        }
        slices.into_iter().rev().flatten()
    }

    pub fn iter(&self) -> impl Iterator<Item = &PhysicsPreviewInput> {
        self.iter_handles_from(0).map(Arc::as_ref)
    }

    pub(crate) fn suffix_after<'a>(
        &'a self,
        old: &Self,
    ) -> Option<impl Iterator<Item = &'a PhysicsPreviewInput> + use<'a>> {
        if let Some(index) = old.len.checked_sub(1) {
            let old_last = old.tail.last()?;
            let new_last = self.get(index)?;
            if !Arc::ptr_eq(old_last, new_last) {
                return None;
            }
        }
        Some(self.iter_handles_from(old.len).map(Arc::as_ref))
    }
}

impl PartialEq for PhysicsInputHistory {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len
            && (Arc::ptr_eq(&self.tail, &other.tail) || self.iter().eq(other.iter()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frozen_audition_prefixes_share_each_input_and_stream_only_the_suffix() {
        let mut history = PhysicsInputHistory::default();
        let mut requests = Vec::new();
        for frame in 0..1024 {
            history.push(PhysicsPreviewInput {
                parameter: "parameter".into(),
                time: frame as f32,
                value: Some((frame % 2) as f32),
                cursor: false,
            });
            requests.push(history.clone());
        }
        for (index, old) in requests.iter().enumerate() {
            assert_eq!(old.len(), index + 1);
            assert!(std::ptr::eq(
                old.last().unwrap(),
                history.get(index).unwrap().as_ref()
            ));
        }
        let sampled = &requests[255];
        assert!(
            history
                .suffix_after(sampled)
                .unwrap()
                .map(|input| input.time as usize)
                .eq(256..1024)
        );
        assert!(sampled.suffix_after(&history).is_none());
        let retained = history.clone();
        history.retain(|input| input.time != 8.);
        assert!(history.suffix_after(sampled).is_none());
        history.clear();
        assert!(history.is_empty());
        assert_eq!(retained.len(), 1024);
        assert_eq!(retained.iter().count(), 1024);
    }
}
