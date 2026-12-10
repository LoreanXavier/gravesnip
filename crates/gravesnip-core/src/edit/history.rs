//! Undo and redo by snapshots. The document is cheap to clone (annotations
//! are shared), so every edit pushes the state it replaced.

#[derive(Debug, Clone)]
pub struct History<T> {
    undo: Vec<T>,
    redo: Vec<T>,
    limit: usize,
    /// Number of edits since the last save; None when the saved state is
    /// no longer reachable by undo/redo.
    since_save: Option<isize>,
}

impl<T> History<T> {
    pub fn new(limit: usize) -> Self {
        History {
            undo: Vec::new(),
            redo: Vec::new(),
            limit: limit.max(1),
            since_save: Some(0),
        }
    }

    /// Records `before`, the state an edit is about to replace.
    pub fn push(&mut self, before: T) {
        self.undo.push(before);
        if self.undo.len() > self.limit {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.since_save = match self.since_save {
            Some(n) if n >= 0 => Some(n + 1),
            // The saved state was in the redo list, which is gone now.
            _ => None,
        };
    }

    /// Steps back: returns the previous state; `current` goes to redo.
    pub fn undo(&mut self, current: T) -> Result<T, T> {
        match self.undo.pop() {
            Some(prev) => {
                self.redo.push(current);
                self.since_save = self.since_save.map(|n| n - 1);
                Ok(prev)
            }
            None => Err(current),
        }
    }

    pub fn redo(&mut self, current: T) -> Result<T, T> {
        match self.redo.pop() {
            Some(next) => {
                self.undo.push(current);
                self.since_save = self.since_save.map(|n| n + 1);
                Ok(next)
            }
            None => Err(current),
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The current state is what is on disk / was last saved.
    pub fn mark_saved(&mut self) {
        self.since_save = Some(0);
    }

    /// True when the current state differs from the last saved one.
    pub fn dirty(&self) -> bool {
        self.since_save != Some(0)
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.since_save = Some(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_round_trip() {
        let mut h = History::new(10);
        let mut s = 0;
        for v in 1..=3 {
            h.push(s);
            s = v;
        }
        assert!(h.dirty());
        s = h.undo(s).unwrap();
        assert_eq!(s, 2);
        s = h.undo(s).unwrap();
        assert_eq!(s, 1);
        s = h.redo(s).unwrap();
        assert_eq!(s, 2);
        assert!(h.can_undo() && h.can_redo());
        // A new edit drops the redo branch.
        h.push(s);
        s = 9;
        assert!(!h.can_redo());
        assert_eq!(h.redo(s), Err(9));
        assert_eq!(h.undo(s), Ok(2));
    }

    #[test]
    fn limit_drops_oldest() {
        let mut h = History::new(2);
        h.push(1);
        h.push(2);
        h.push(3);
        assert_eq!(h.undo(4), Ok(3));
        assert_eq!(h.undo(3), Ok(2));
        assert_eq!(h.undo(2), Err(2));
    }

    #[test]
    fn dirty_tracking() {
        let mut h = History::new(10);
        assert!(!h.dirty());
        h.push(0);
        assert!(h.dirty());
        h.mark_saved();
        assert!(!h.dirty());
        let s = h.undo(1).unwrap();
        assert!(h.dirty());
        let s = h.redo(s).unwrap();
        assert_eq!(s, 1);
        assert!(!h.dirty());
        // Undo past the save, then edit: the saved state is unreachable.
        let s = h.undo(s).unwrap();
        h.push(s);
        assert!(h.dirty());
        h.undo(5).unwrap();
        assert!(h.dirty());
    }
}
