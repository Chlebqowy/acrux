//! Text and hex share immutable undo snapshots. Keep one undo step even for
//! documents too large for the normal byte budget.
use std::{collections::VecDeque, sync::Arc};

const MAX_STEPS: usize = 100;
const MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug, Default)]
pub(super) struct History<T> {
    entries: VecDeque<Arc<T>>,
    cursor: usize,
}

impl<T: AsRef<[u8]> + Clone + Eq> History<T> {
    pub fn new(value: T) -> Self {
        Self { entries: VecDeque::from([Arc::new(value)]), cursor: 0 }
    }

    pub fn same_revision(&self, other: &Self) -> bool {
        match (self.entries.get(self.cursor), other.entries.get(other.cursor)) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }

    pub fn record(&mut self, value: &T) {
        if self.entries.get(self.cursor).is_some_and(|entry| **entry == *value) {
            return;
        }
        self.entries.truncate(self.cursor + 1);
        self.entries.push_back(Arc::new(value.clone()));
        let mut bytes: usize = self.entries.iter().map(|entry| entry.as_ref().as_ref().len()).sum();
        while self.entries.len() > 2 && (bytes > MAX_BYTES || self.entries.len() > MAX_STEPS) {
            let removed = self.entries.pop_front().unwrap();
            bytes -= removed.as_ref().as_ref().len();
        }
        self.cursor = self.entries.len() - 1;
    }

    pub fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_redo(&self) -> bool {
        self.cursor + 1 < self.entries.len()
    }

    pub fn undo(&mut self) -> Option<T> {
        self.cursor = self.cursor.checked_sub(1)?;
        Some((*self.entries[self.cursor]).clone())
    }

    pub fn redo(&mut self) -> Option<T> {
        let next = self.entries.get(self.cursor + 1)?;
        self.cursor += 1;
        Some((**next).clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branching_drops_redo_and_large_snapshots_evict_the_oldest() {
        let mut history = History::new(vec![0; MAX_BYTES / 3 + 1]);
        history.record(&vec![1; MAX_BYTES / 3 + 1]);
        history.record(&vec![2; MAX_BYTES / 3 + 1]);
        assert_eq!(history.undo().unwrap()[0], 1);
        assert!(!history.can_undo());
        assert!(history.can_redo());
        history.record(&vec![3]);
        assert!(history.redo().is_none());
    }
}
