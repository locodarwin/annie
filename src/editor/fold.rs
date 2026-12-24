//! Sections and lists that are folded: what is under a heading or a list item is not shown.

use std::ops::Range;

use gpui::{App, Bounds, Context, Pixels, TransformationMatrix, Window, fill, point, px, size};

use super::{Editor, Placed};
use crate::buffer::Edit;
use crate::md::Kind;
use crate::page::Mode;
use crate::theme::Theme;

/// The lines, by where they start, whose sections are folded, and what that hides.
#[derive(Default)]
pub(super) struct Folds {
    at: Vec<usize>,
    /// From the start of a line to the end of another. They don't touch.
    hidden: Vec<Range<usize>>,
    /// The line under the pointer.
    over: Option<usize>,
    /// What can be clicked to fold and unfold, as it was drawn last.
    signs: Vec<Sign>,
}

#[derive(Clone)]
struct Sign {
    area: Bounds<Pixels>,
    line: usize,
    /// The dots after what is folded, and not the arrow before it.
    dots: bool,
    folded: bool,
}

impl Folds {
    pub fn is_empty(&self) -> bool {
        self.at.is_empty()
    }

    /// Whether the line that starts here is hidden.
    pub fn hides(&self, line: usize) -> bool {
        let after = self.hidden.partition_point(|h| h.start <= line);
        after > 0 && line < self.hidden[after - 1].end
    }

    pub fn carry(&mut self, edit: Edit) {
        for at in &mut self.at {
            *at = edit.carry(*at);
        }
        for hidden in &mut self.hidden {
            *hidden = edit.carry(hidden.start)..edit.carry(hidden.end);
        }
    }

    pub fn sign_at(&self, at: gpui::Point<Pixels>) -> Option<usize> {
        let sign = self.signs.iter().find(|s| s.area.contains(&at));
        sign.map(|s| s.line)
    }
}

impl Editor {
    /// What folds under the line that starts here.
    fn folding(&self, line: usize, cx: &App) -> Option<Range<usize>> {
        let document = self.document.read(cx);
        document.markdown.under(document.buffer.text(), line)
    }

    /// Sees what is hidden now. The document was edited, or something was folded.
    pub(super) fn refold(&mut self, cx: &App) {
        let document = self.document.read(cx);
        let buffer = &document.buffer;
        let mut at = std::mem::take(&mut self.folds.at);
        for at in &mut at {
            *at = buffer.line(buffer.line_of(*at)).start;
        }
        at.sort_unstable();
        at.dedup();
        let mut hidden: Vec<Range<usize>> = Vec::new();
        at.retain(|line| {
            let Some(under) = self.folding(*line, cx) else {
                return false;
            };
            match hidden.last_mut() {
                Some(last) if under.start < last.end => last.end = last.end.max(under.end),
                _ => hidden.push(under),
            }
            true
        });
        self.folds.at = at;
        if hidden != self.folds.hidden {
            self.folds.hidden = hidden;
            self.forget_layout();
        }
        let mut items = std::mem::take(&mut self.items);
        for item in &mut items {
            if self.folds.hides(item.src.start) {
                item.height = px(0.);
            } else if item.height == px(0.) && item.laid.is_none() {
                item.height = match &item.leaf {
                    Some(_) => item.guess(self.column),
                    None => self.line(item.src.clone()).height,
                };
            }
        }
        self.items = items;
    }

    fn is_hidden(&self, index: usize) -> bool {
        self.folds.hides(self.items[index].src.start)
    }

    /// The nearest place that isn't hidden: on after it, or else back before it.
    pub(super) fn out_of_fold(&self, at: usize, forward: bool) -> usize {
        let index = self.item_of(at);
        if !self.is_hidden(index) {
            return at;
        }
        let end = self.items.len() - self.tail;
        let next = (index..end).find(|i| !self.is_hidden(*i));
        if let Some(next) = next.filter(|_| forward) {
            return self.items[next].src.start;
        }
        let before = (0..index).rfind(|i| !self.is_hidden(*i));
        before.map_or(at, |i| self.items[i].src.end)
    }

    /// Unfolds what hides a place.
    pub(super) fn unfold_at(&mut self, at: usize, cx: &App) {
        if self.folds.is_empty() || !self.is_hidden(self.item_of(at)) {
            return;
        }
        let mut lines = std::mem::take(&mut self.folds.at);
        lines.retain(|line| {
            let under = self.folding(*line, cx);
            under.is_some_and(|under| !(under.start..=under.end).contains(&at))
        });
        self.folds.at = lines;
        self.refold(cx);
    }

    pub(super) fn toggle_fold(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        match self.folds.at.iter().position(|at| *at == line) {
            Some(at) => drop(self.folds.at.remove(at)),
            None => self.folds.at.push(line),
        }
        self.folded(window, cx);
    }

    fn folded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refold(cx);
        // A cursor in what was folded goes to where that is.
        let head = self.out_of_fold(self.selection.head, false);
        if head != self.selection.head {
            self.go(head, false, window, cx);
            self.show_cursor = false;
        }
        self.top = self.item_of(self.out_of_fold(self.items[self.top].src.start, false));
        self.settle(window, cx);
        cx.notify();
    }

    /// Folds what the cursor is in: its list item if that has something in it, or else its
    /// section.
    pub(super) fn fold_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.document.read(cx);
        let buffer = &document.buffer;
        let mut here = buffer.line_of(match self.mode {
            Mode::Reading => self.reading_at().start,
            _ => self.selection.head,
        });
        // An empty line is a part of what is before it.
        while here > 0 && buffer.text()[buffer.line(here)].trim().is_empty() {
            here -= 1;
        }
        let head = buffer.line(here).start;
        let lines = (0..=here).rev().map(|n| buffer.line(n).start);
        let found = lines.take(20_000).find(|line| {
            let under = self.folding(*line, cx);
            under.is_some_and(|under| *line == head || under.end >= head)
        });
        if let Some(line) = found {
            self.toggle_fold(line, window, cx);
        }
    }

    /// Folds every section, down to the title's own, or unfolds all there is.
    pub(super) fn fold_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folds.is_empty() {
            let document = self.document.read(cx);
            let buffer = &document.buffer;
            let headings = document.markdown.headings(buffer.text());
            let many = |level: &u8| headings.iter().filter(|h| h.level == *level).count() > 1;
            let most = (1..=6).find(many).unwrap_or(1);
            let headings = headings.iter().filter(|h| h.level >= most);
            let lines = headings.map(|h| buffer.line(buffer.line_of(h.at)).start);
            self.folds.at = lines.collect();
        } else {
            self.folds.at.clear();
        }
        self.folded(window, cx);
    }

    /// The pointer is over the line that starts here, or over none.
    pub(super) fn point_at_line(&mut self, line: Option<usize>, cx: &mut Context<Self>) {
        if line != self.folds.over {
            let before = std::mem::replace(&mut self.folds.over, line);
            let folds = |line: usize| self.folding(line, cx).is_some();
            if before.is_some_and(folds) || line.is_some_and(folds) {
                cx.notify();
            }
        }
    }

    pub(super) fn place_signs(&mut self, items: &[Placed], cx: &App) {
        let mut signs = Vec::new();
        let left = self.left();
        for item in items.iter().filter(|i| i.laid.height > px(0.)) {
            let line = item.src.start;
            let folded = self.folds.at.contains(&line);
            if !folded && (self.folds.over != Some(line) || self.folding(line, cx).is_none()) {
                continue;
            }
            let heading = match self.mode {
                Mode::Source => true,
                _ => matches!(self.kind(line, cx), Some(Kind::Heading { .. })),
            };
            // Before the marks of a heading, and those of a list.
            let edge = item.laid.edge();
            let x = left + edge - if heading { px(20.) } else { px(38.) };
            let (at, tall) = item.laid.caret(0);
            let top = item.y + at.y;
            signs.push(Sign {
                area: Bounds::new(point(x, top), size(px(18.), tall)),
                line,
                dots: false,
                folded,
            });
            if folded {
                let (at, tall) = item.laid.caret(item.src.len());
                let middle = item.y + at.y + tall / 2.;
                let at = point(left + at.x + px(9.), middle - px(7.));
                signs.push(Sign {
                    area: Bounds::new(at, size(px(25.), px(15.))),
                    line,
                    dots: true,
                    folded,
                });
            }
        }
        self.folds.signs = signs;
    }

    pub(super) fn paint_signs(&self, window: &mut Window, cx: &App) {
        let theme = cx.global::<Theme>();
        let mouse = window.mouse_position();
        for sign in &self.folds.signs {
            let near = sign.area.contains(&mouse);
            let color = theme.muted.opacity(if near { 1. } else { 0.7 });
            if sign.dots {
                let back = if near { theme.line } else { theme.hover };
                window.paint_quad(fill(sign.area, back).corner_radii(px(5.)));
                for i in -1..=1 {
                    let at = sign.area.center() + point(px(i as f32 * 5.) - px(1.25), px(-1.25));
                    let dot = Bounds::new(at, size(px(2.5), px(2.5)));
                    window.paint_quad(fill(dot, color).corner_radii(px(1.25)));
                }
                continue;
            }
            let side = px(14.);
            let at = sign.area.center() - point(side / 2., side / 2.);
            let icon = match sign.folded {
                true => "icons/right.svg",
                false => "icons/down.svg",
            };
            let still = TransformationMatrix::unit();
            let area = Bounds::new(at, size(side, side));
            let _ = window.paint_svg(area, icon.into(), None, still, color, cx);
        }
    }
}
