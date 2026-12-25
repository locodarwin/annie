//! Front matter, filled in as a form.

use std::ops::Range;

use gpui::{Context, Window};

use super::Editor;
use crate::buffer::{Edit, Selection};
use crate::md::Kind;
use crate::page::{Field, Mode};

impl Editor {
    /// The lines of front matter between its marks.
    fn fields(&self, cx: &Context<Self>) -> Option<Range<usize>> {
        let document = self.document.read(cx);
        let top = document.markdown.tops.first()?;
        let buffer = &document.buffer;
        let last = buffer.line_of(top.start + top.block.src.end.saturating_sub(1));
        let first = buffer.line_of(top.start);
        (top.block.kind == Kind::FrontMatter).then_some(first + 1..last)
    }

    fn value_of(&self, line: usize, cx: &Context<Self>) -> Option<Range<usize>> {
        let buffer = &self.document.read(cx).buffer;
        let line = buffer.line(line);
        let field = Field::of(&buffer.text()[line.clone()])?;
        Some(line.start + field.value.start..line.start + field.value.end)
    }

    /// Goes to what the next field says, or the one before. False if the cursor isn't in
    /// front matter that shows as a form.
    pub(super) fn next_field(
        &mut self,
        back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let form = self.front && matches!(self.mode, Mode::Live);
        let Some(fields) = self.fields(cx).filter(|_| form) else {
            return false;
        };
        let line = self.document.read(cx).buffer.line_of(self.selection.head);
        if line + 1 < fields.start || line > fields.end {
            return false;
        }
        let named = |line: &usize| self.value_of(*line, cx);
        let to = match back {
            true => (fields.start..line).rev().find_map(|l| named(&l)),
            false => (line + 1..fields.end).find_map(|l| named(&l)),
        };
        match to {
            Some(to) => self.select(Selection::at(to.end), window, cx),
            None if back => {}
            None => {
                // Out of the form, to what is written.
                let buffer = &self.document.read(cx).buffer;
                let next = (fields.end + 1).min(buffer.line_count() - 1);
                let at = buffer.line(next).start;
                self.select(Selection::at(at), window, cx);
            }
        }
        true
    }

    /// Puts a line for a new field at the end of the form.
    pub(super) fn add_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fields) = self.fields(cx) else {
            return;
        };
        let buffer = &self.document.read(cx).buffer;
        let (at, eol) = (buffer.line(fields.end).start, buffer.eol);
        // One that is begun already will do.
        let last = fields.end.checked_sub(1).filter(|l| fields.contains(l));
        let last = last.map(|l| buffer.line(l));
        let empty = last.filter(|l| buffer.text()[l.clone()].trim().is_empty());
        match empty {
            Some(line) => self.select(Selection::at(line.start), window, cx),
            None => {
                let change = vec![(at..at, eol.to_owned())];
                self.edit(change, Selection::at(at), false, window, cx);
            }
        }
        window.focus(&self.focus.clone(), cx);
    }

    /// Turns a field from true to false, or back.
    pub(super) fn flip(
        &mut self,
        src: Range<usize>,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let new = if on { "false" } else { "true" };
        let edit = Edit {
            at: src.start,
            old: src.len(),
            new: new.len(),
        };
        let after = self.selection.after(edit);
        self.edit(vec![(src, new.into())], after, false, window, cx);
        self.show_cursor = false;
    }

    /// Shows the form, begun with a title if the document has none yet, or puts it away.
    pub(super) fn front_matter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.fields(cx).is_none() {
            let document = self.document.read(cx);
            let (text, eol) = (document.buffer.text(), document.buffer.eol);
            let headings = document.markdown.headings(text);
            let title = headings.first().map_or("", |h| h.text.trim());
            // These mean something else in it.
            let plain = !title.contains([':', '#', '"', '\'', '[', '{', '&', '*', '!', '|', '>']);
            let title = match plain {
                true => title.to_owned(),
                false => format!("'{}'", title.replace('\'', "''")),
            };
            let start = format!("---{eol}title: {title}");
            let space = if text.is_empty() { "" } else { eol };
            let new = format!("{start}{eol}---{eol}{space}");
            let after = Selection {
                anchor: start.len() - title.len(),
                head: start.len(),
            };
            self.front = true;
            return self.edit(vec![(0..0, new)], after, false, window, cx);
        }
        self.front = !self.front;
        self.rebuild(cx);
        let first = self.fields(cx).filter(|_| self.front);
        if let Some(value) = first.and_then(|f| f.clone().find_map(|l| self.value_of(l, cx))) {
            self.select(Selection::at(value.end), window, cx);
        }
        self.settle(window, cx);
        cx.notify();
    }
}
