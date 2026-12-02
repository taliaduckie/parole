use std::collections::VecDeque;

use super::TextGrid;

const MAX_UNDO: usize = 32;

#[derive(Default)]
pub struct EditHistory {
    saved: Option<TextGrid>,
    undo: VecDeque<TextGrid>,
    redo: Vec<TextGrid>,
}

impl EditHistory {
    pub fn reset(&mut self, grid: &TextGrid) {
        *self = Self {
            saved: Some(grid.clone()),
            ..Self::default()
        };
    }

    pub fn mark_saved(&mut self, grid: &TextGrid) {
        self.saved = Some(grid.clone());
    }

    pub fn is_dirty(&self, grid: &TextGrid) -> bool {
        self.saved.as_ref().is_some_and(|saved| saved != grid)
    }

    pub fn record(&mut self, previous: TextGrid, current: &TextGrid) {
        if &previous != current {
            self.push_undo(previous);
            self.redo.clear();
        }
    }

    fn push_undo(&mut self, grid: TextGrid) {
        if self.undo.len() == MAX_UNDO {
            self.undo.pop_front();
        }
        self.undo.push_back(grid);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self, grid: &mut TextGrid) {
        if let Some(previous) = self.undo.pop_back() {
            self.redo.push(std::mem::replace(grid, previous));
        }
    }

    pub fn redo(&mut self, grid: &mut TextGrid) {
        if let Some(next) = self.redo.pop() {
            self.push_undo(std::mem::replace(grid, next));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotation::textgrid::{Tier, TimingEdit};

    #[test]
    fn redo_tracks_save_checkpoint_and_new_edits_clear_it() {
        let mut grid = TextGrid {
            xmin: 0.0,
            xmax: 2.0,
            tiers: vec![Tier::Point {
                name: "events".into(),
                xmin: 0.0,
                xmax: 2.0,
                points: vec![],
            }],
        };
        let mut history = EditHistory::default();
        history.reset(&grid);
        let before = grid.clone();
        grid.edit_timing(0, TimingEdit::Insert(1.0)).unwrap();
        history.record(before, &grid);
        assert!(history.is_dirty(&grid));
        history.mark_saved(&grid);
        assert!(!history.is_dirty(&grid));
        history.undo(&mut grid);
        assert!(history.is_dirty(&grid));
        history.redo(&mut grid);
        assert!(!history.is_dirty(&grid));
        history.undo(&mut grid);
        let before = grid.clone();
        history.record(before.clone(), &grid); // no change; redo is still valid
        assert!(history.can_redo());
        grid.edit_timing(0, TimingEdit::Insert(2.0)).unwrap();
        history.record(before, &grid);
        assert!(history.can_undo());
        assert!(!history.can_redo());
        history.reset(&grid);
        assert!(!history.is_dirty(&grid));
        assert!(!history.can_undo());
    }
}
