//! Stable slots with independent record snapshots. An edit copies one record,
//! one page of pointers and (when shared) the page directory, not every payload.
use std::{
    ops::{Index, IndexMut, Range},
    sync::Arc,
};
use zipzi_core::SharedVec;

const PAGE_SIZE: usize = 32;

#[derive(Clone, Debug)]
pub struct SnapshotTable<T> {
    pages: SharedVec<SharedVec<Arc<T>>>,
    len: usize,
    // Read-only sections have local slots. Replacing one motion copies only
    // this short directory, never the key pages of the other motions.
    sections: Arc<Vec<(usize, Self)>>,
}
impl<T> Default for SnapshotTable<T> {
    fn default() -> Self {
        Self {
            pages: SharedVec::default(),
            len: 0,
            sections: Arc::default(),
        }
    }
}
impl<T> SnapshotTable<T> {
    pub(super) fn shares_rows(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.sections, &other.sections)
            && self.len == other.len
            && std::ptr::eq(&*self.pages, &*other.pages)
    }

    pub(super) fn set_sections(&mut self, tables: impl Iterator<Item = Self>) {
        let mut start = self.len;
        let mut sections = Vec::new();
        for table in tables.filter(|t| !t.is_empty()) {
            debug_assert!(table.sections.is_empty());
            let len = table.len;
            sections.push((start, table));
            start += len;
        }
        self.sections = Arc::new(sections);
    }

    pub fn len(&self) -> usize {
        self.sections
            .last()
            .map_or(self.len, |(start, table)| start + table.len)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn first(&self) -> Option<&T> {
        self.get(0)
    }
    pub fn get(&self, slot: usize) -> Option<&T> {
        if slot >= self.len {
            let i = self.sections.partition_point(|(start, _)| *start <= slot);
            let (start, section) = self.sections.get(i.checked_sub(1)?)?;
            return section.get(slot - start);
        }
        Some(&self.pages[slot / PAGE_SIZE][slot % PAGE_SIZE])
    }
    pub fn iter(&self) -> SnapshotIter<'_, T> {
        SnapshotIter {
            table: self,
            range: 0..self.len(),
        }
    }
    pub(crate) fn push(&mut self, value: T) -> usize
    where
        T: Clone,
    {
        // Public ObjectIndex::add can extend the scene after clips have
        // been attached. Keep clip-local slots and old snapshots intact.
        if !self.sections.is_empty() {
            for (start, _) in Arc::make_mut(&mut self.sections) {
                *start += 1;
            }
        }
        if self.len % PAGE_SIZE == 0 {
            self.pages.push(SharedVec::default());
        }
        self.pages.last_mut().unwrap().push(Arc::new(value));
        self.len += 1;
        self.len - 1
    }

    pub(super) fn truncate(&mut self, len: usize) {
        if len < self.len {
            self.pages.truncate(len.div_ceil(PAGE_SIZE));
            if len % PAGE_SIZE != 0 {
                self.pages.last_mut().unwrap().truncate(len % PAGE_SIZE);
            }
            self.len = len;
        }
    }
}
impl<T: Clone> SnapshotTable<T> {
    pub(super) fn last_mut(&mut self) -> Option<&mut T> {
        self.len.checked_sub(1).map(|slot| &mut self[slot])
    }
}
impl<T> Index<usize> for SnapshotTable<T> {
    type Output = T;
    fn index(&self, slot: usize) -> &T {
        self.get(slot).expect("object index slot")
    }
}
impl<T: Clone> IndexMut<usize> for SnapshotTable<T> {
    fn index_mut(&mut self, slot: usize) -> &mut T {
        assert!(slot < self.len, "object index slot");
        let record = &mut self.pages[slot / PAGE_SIZE][slot % PAGE_SIZE];
        #[cfg(feature = "bench-instrumentation")]
        let _span = zipzi_core::benchmark::span(if Arc::strong_count(record) > 1 {
            "editor.index_record_cow_clone"
        } else {
            "editor.index_record_unique"
        });
        Arc::make_mut(record)
    }
}

pub struct SnapshotIter<'a, T> {
    table: &'a SnapshotTable<T>,
    range: Range<usize>,
}
impl<'a, T> Iterator for SnapshotIter<'a, T> {
    type Item = &'a T;
    fn next(&mut self) -> Option<Self::Item> {
        self.range.next().map(|i| &self.table[i])
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.range.size_hint()
    }
}
impl<T> DoubleEndedIterator for SnapshotIter<'_, T> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.range.next_back().map(|i| &self.table[i])
    }
}
impl<T> ExactSizeIterator for SnapshotIter<'_, T> {}
impl<'a, T> IntoIterator for &'a SnapshotTable<T> {
    type Item = &'a T;
    type IntoIter = SnapshotIter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, rc::Rc};
    #[derive(Debug)]
    struct Record {
        value: usize,
        clones: Rc<Cell<usize>>,
    }
    impl Clone for Record {
        fn clone(&self) -> Self {
            self.clones.set(self.clones.get() + 1);
            Self {
                value: self.value,
                clones: self.clones.clone(),
            }
        }
    }
    #[test]
    fn attached_sections_follow_local_inserts_without_mutating_old_readers() {
        let mut scene = SnapshotTable::default();
        scene.push(1);
        let mut clip = SnapshotTable::default();
        clip.push(3);
        scene.set_sections([clip].into_iter());
        let before = scene.clone();
        assert_eq!(scene.push(2), 1);
        assert_eq!(scene.iter().copied().collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(before.iter().copied().collect::<Vec<_>>(), [1, 3]);
        assert!(std::ptr::eq(&before[1], &scene[2]));
    }

    #[test]
    fn retained_readers_copy_only_modified_records_across_pages() {
        let clones = Rc::new(Cell::new(0));
        let mut original = SnapshotTable::default();
        for value in 0..100 {
            original.push(Record {
                value,
                clones: clones.clone(),
            });
        }
        let mut candidate = original.clone();
        assert_eq!(clones.get(), 0);
        candidate[33].value = 999;
        candidate[33].value = 777;
        candidate[99].value = 555;
        assert_eq!(clones.get(), 2);
        assert_eq!(original[33].value, 33);
        assert_eq!(original[99].value, 99);
        assert!(std::ptr::eq(&original[0], &candidate[0]));
        assert!(std::ptr::eq(&original[34], &candidate[34]));
        assert_eq!(candidate.iter().count(), 100);
        assert_eq!(candidate.iter().next_back().unwrap().value, 555);
    }
}
