//! The text of a document: the only copy there is. Every edit is a splice of it, and every
//! view catches up from the list of edits.

use std::ops::Range;
use std::time::{Duration, Instant};

/// What a cursor has selected: from where it was put, to where it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn at(offset: usize) -> Self {
        Selection {
            anchor: offset,
            head: offset,
        }
    }

    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// Where it is once `edit` is made.
    pub fn after(&self, edit: Edit) -> Self {
        Selection {
            anchor: edit.carry(self.anchor),
            head: edit.carry(self.head),
        }
    }
}

/// `old` bytes at `at` became `new` bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edit {
    pub at: usize,
    pub old: usize,
    pub new: usize,
}

impl Edit {
    /// This edit and then `next`, as one.
    pub fn then(self, next: Edit) -> Edit {
        let at = self.at.min(next.at);
        let end = (self.at + self.new).max(next.at + next.old);
        Edit {
            at,
            old: end - self.new + self.old - at,
            new: end - next.old + next.new - at,
        }
    }

    pub fn carry(&self, offset: usize) -> usize {
        if offset <= self.at {
            offset
        } else if offset >= self.at + self.old {
            offset - self.old + self.new
        } else {
            self.at + self.new
        }
    }
}

struct Change {
    at: usize,
    old: String,
    new: String,
}

/// What one undo takes back.
struct Step {
    changes: Vec<Change>,
    before: Selection,
    after: Selection,
}

pub struct Buffer {
    text: String,
    /// Where each line starts.
    lines: Vec<usize>,
    edits: Vec<Edit>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// How many steps were made when the text was last on disk, if undo can go back there.
    saved: Option<usize>,
    /// When the last step was typed into, while typing may still add to it.
    typing: Option<Instant>,
    pub eol: &'static str,
}

impl Buffer {
    pub fn new(text: String) -> Self {
        let mut lines = vec![0];
        lines.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        // The line ending the file uses, for the lines typed into it.
        let eol = match text.find('\n') {
            Some(i) if text[..i].ends_with('\r') => "\r\n",
            Some(_) => "\n",
            None if cfg!(windows) => "\r\n",
            None => "\n",
        };
        Buffer {
            text,
            lines,
            edits: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            saved: Some(0),
            typing: None,
            eol,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// How many edits were ever made: what a view remembers, to catch up from.
    pub fn version(&self) -> usize {
        self.edits.len()
    }

    /// Everything since `version` as one edit.
    pub fn since(&self, version: usize) -> Option<Edit> {
        self.edits[version..].iter().copied().reduce(Edit::then)
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub fn line_of(&self, offset: usize) -> usize {
        self.lines.partition_point(|start| *start <= offset) - 1
    }

    /// A line without its ending.
    pub fn line(&self, line: usize) -> Range<usize> {
        let start = self.lines[line];
        let Some(next) = self.lines.get(line + 1) else {
            return start..self.text.len();
        };
        let end = next - 1;
        let end = end - self.text[start..end].ends_with('\r') as usize;
        start..end
    }

    /// A line with its ending.
    pub fn whole_line(&self, line: usize) -> Range<usize> {
        let end = self.lines.get(line + 1).copied();
        self.lines[line]..end.unwrap_or(self.text.len())
    }

    pub fn is_dirty(&self) -> bool {
        self.saved != Some(self.undo.len())
    }

    pub fn mark_saved(&mut self) {
        self.saved = Some(self.undo.len());
        self.typing = None;
    }

    /// How many steps undo can take.
    pub fn steps(&self) -> usize {
        self.undo.len()
    }

    /// Makes one step of all since there were this many.
    pub fn join_steps(&mut self, since: usize) {
        if self.undo.len() <= since + 1 {
            return;
        }
        self.typing = None;
        let all = self.undo.len();
        let mut later = self.undo.drain(since + 1..);
        let mut changes = Vec::new();
        let mut after = None;
        for step in &mut later {
            changes.extend(step.changes);
            after = Some(step.after);
        }
        drop(later);
        let first = &mut self.undo[since];
        first.changes.extend(changes);
        first.after = after.unwrap_or(first.after);
        self.saved = match self.saved {
            Some(saved) if saved == all => Some(since + 1),
            saved => saved.filter(|saved| *saved <= since),
        };
    }

    /// The text as it was last saved, if undo can go back there.
    pub fn saved_text(&self) -> Option<String> {
        let steps = self.undo.get(self.saved?..)?;
        let mut text = self.text.clone();
        for step in steps.iter().rev() {
            for change in step.changes.iter().rev() {
                text.replace_range(change.at..change.at + change.new.len(), &change.old);
            }
        }
        Some(text)
    }

    /// What is on disk isn't what was saved, and undo can't lead back to it.
    pub fn mark_unsaved(&mut self) {
        self.saved = None;
    }

    /// The next edit is a step of its own, even if it is typed.
    pub fn end_step(&mut self) {
        self.typing = None;
    }

    fn splice(&mut self, range: Range<usize>, new: &str) {
        self.text.replace_range(range.clone(), new);
        let first = self.lines.partition_point(|start| *start <= range.start);
        let last = self.lines.partition_point(|start| *start <= range.end);
        let (old_len, new_len) = (range.len(), new.len());
        for start in &mut self.lines[last..] {
            *start = *start - old_len + new_len;
        }
        let added = new.match_indices('\n').map(|(i, _)| range.start + i + 1);
        self.lines.splice(first..last, added);
        self.edits.push(Edit {
            at: range.start,
            old: old_len,
            new: new_len,
        });
    }

    /// Replaces each range, last first, as one step. Ranges are in order and don't overlap.
    /// `typed` edits join the step before them while the typing goes on.
    pub fn edit(
        &mut self,
        changes: Vec<(Range<usize>, String)>,
        before: Selection,
        after: Selection,
        typed: bool,
    ) {
        let mut made = Vec::new();
        for (range, new) in changes.into_iter().rev() {
            if self.text[range.clone()] == new {
                continue;
            }
            let old = self.text[range.clone()].to_owned();
            self.splice(range.clone(), &new);
            made.push(Change {
                at: range.start,
                old,
                new,
            });
        }
        if made.is_empty() {
            return;
        }
        self.redo.clear();
        if self.saved.is_some_and(|saved| saved > self.undo.len()) {
            self.saved = None;
        }
        let recent = self
            .typing
            .is_some_and(|at| at.elapsed() < Duration::from_millis(1200));
        self.typing = typed.then(Instant::now);
        if typed
            && recent
            && let [change] = &made[..]
            && let Some(step) = self.undo.last_mut()
            && let Some(last) = step.changes.last_mut()
        {
            // Typing goes on from the last letter, Backspace back from it.
            let goes_on = change.old.is_empty() && change.at == last.at + last.new.len();
            let goes_back = change.new.is_empty()
                && last.new.is_empty()
                && change.at + change.old.len() == last.at;
            if goes_on {
                last.new.push_str(&change.new);
            } else if goes_back {
                last.old.insert_str(0, &change.old);
                last.at = change.at;
            }
            if goes_on || goes_back {
                step.after = after;
                return;
            }
        }
        self.undo.push(Step {
            changes: made,
            before,
            after,
        });
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> Option<Selection> {
        let step = self.undo.pop()?;
        for change in step.changes.iter().rev() {
            self.splice(change.at..change.at + change.new.len(), &change.old);
        }
        self.typing = None;
        let selection = step.before;
        self.redo.push(step);
        Some(selection)
    }

    pub fn redo(&mut self) -> Option<Selection> {
        let step = self.redo.pop()?;
        for change in &step.changes {
            self.splice(change.at..change.at + change.old.len(), &change.new);
        }
        self.typing = None;
        let selection = step.after;
        self.undo.push(step);
        Some(selection)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(buffer: &Buffer) {
        let fresh = Buffer::new(buffer.text.clone());
        assert_eq!(buffer.lines, fresh.lines, "{:?}", buffer.text);
    }

    /// Edits at random places, then all of them taken back and made again.
    #[test]
    fn undo_goes_all_the_way_back() {
        let start = "one\r\ntwo\n\nthrée 👩‍👩‍👧\n";
        let mut buffer = Buffer::new(start.into());
        let mut seed = 7u64;
        let mut random = |below: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 33) as usize % below
        };
        for i in 0..400 {
            let mut ends = [random(buffer.len() + 1), random(buffer.len() + 1)];
            ends.sort();
            let [mut a, mut b] = ends.map(|e| buffer.text.floor_char_boundary(e));
            if i % 3 != 0 {
                (a, b) = (a, a);
            }
            b = b.min(a + 9);
            b = buffer.text.floor_char_boundary(b).max(a);
            let new = ["x", "\n", "é\r\n", "", "words\nand\nlines"][random(5)];
            let (len, version) = (buffer.len(), buffer.version());
            let changes = vec![(a..b, new.to_owned())];
            buffer.edit(changes, Selection::at(a), Selection::at(a), i % 2 == 0);
            whole(&buffer);
            if i % 9 == 0 {
                buffer.join_steps(buffer.steps().saturating_sub(4));
            }
            if let Some(edit) = buffer.since(version) {
                assert_eq!(edit.carry(len), buffer.len());
            }
        }
        let end = buffer.text.clone();
        while buffer.undo().is_some() {
            whole(&buffer);
        }
        assert_eq!(buffer.text, start);
        assert!(!buffer.is_dirty());
        while buffer.redo().is_some() {}
        assert_eq!(buffer.text, end);
    }

    #[test]
    fn edits_add_up_to_one() {
        let one = Edit {
            at: 5,
            old: 2,
            new: 4,
        };
        let two = Edit {
            at: 3,
            old: 4,
            new: 1,
        };
        // "012[34][56]789" to "012" + one letter + the two last ones of the four.
        assert_eq!(
            one.then(two),
            Edit {
                at: 3,
                old: 4,
                new: 3
            }
        );
    }
}
