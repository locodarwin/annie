//! What a screen reader is told of a document: its source with the cursor in it, or the
//! page without its marks where it is only read.

use std::collections::BTreeSet;
use std::rc::Rc;

use gpui::accesskit::ActionData;
use gpui::{
    AccessibleAction, Bounds, Context, Div, Pixels, Role, Stateful, Window, point, prelude::*, px,
};

use super::Editor;
use crate::buffer::Selection;
use crate::page::Mode;
use crate::spoken::{self, Line, Offer, Piece, Told};

/// Lines around the view and around the cursor that are told of too.
const AROUND: usize = 80;

#[derive(Default)]
pub(super) struct Spoken {
    told: Told,
    /// The page as it is read, and the version of the text it is of.
    page: Option<(usize, Rc<Vec<(usize, Option<u8>, String)>>)>,
}

impl Editor {
    /// Where a line is on the screen, if it is.
    fn area_of(&self, start: usize, end: usize) -> Option<Bounds<Pixels>> {
        let first = self.window_position(start)?;
        let last = self.window_position(end).unwrap_or(first);
        let right = self.bounds.right() - px(16.);
        let below = point(right.max(first.right()), last.bottom().max(first.bottom()));
        let area = Bounds::from_corners(first.origin, below);
        area.intersects(&self.bounds).then_some(area)
    }

    fn told_lines(&self, cx: &Context<Self>) -> Vec<Line> {
        let buffer = &self.document.read(cx).buffer;
        let mut y = -self.into;
        let shown = self.items[self.top..].iter().take_while(|item| {
            let within = y < self.bounds.size.height;
            y += item.height;
            within
        });
        let last = shown.last().map_or(0, |item| item.src.end);
        let line = |at: usize| buffer.line_of(at.min(buffer.len()));
        let mut lines = BTreeSet::new();
        let around = |from: usize, to: usize| {
            from.saturating_sub(AROUND)..=(to + AROUND).min(buffer.line_count() - 1)
        };
        lines.extend(around(line(self.items[self.top].src.start), line(last)));
        lines.extend(around(line(self.selection.head), line(self.selection.head)));
        lines.insert(line(self.selection.anchor));
        let line = |number: usize| {
            let (line, whole) = (buffer.line(number), buffer.whole_line(number));
            Line {
                number,
                at: whole.start,
                text: buffer.text()[whole].to_owned(),
                area: self.area_of(line.start, line.end),
            }
        };
        lines.into_iter().map(line).collect()
    }

    fn told_page(&mut self, cx: &Context<Self>) -> Vec<Piece> {
        let document = self.document.read(cx);
        let version = document.buffer.version();
        let page = match &self.spoken.page {
            Some((of, page)) if *of == version => page.clone(),
            _ => Rc::new(document.markdown.spoken(document.buffer.text())),
        };
        self.spoken.page = Some((version, page.clone()));
        let piece = |(at, heading, text): &(usize, Option<u8>, String)| Piece {
            at: *at,
            heading: *heading,
            text: text.clone(),
            area: self.area_of(*at, *at),
        };
        // Of a long page, only what is near.
        let top = page.partition_point(|(at, ..)| *at < self.items[self.top].src.start);
        let near = top.saturating_sub(AROUND * 2)..page.len().min(top + AROUND * 4);
        page[near].iter().map(piece).collect()
    }

    pub(super) fn speak(
        &mut self,
        it: Stateful<Div>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let reading = self.mode == Mode::Reading;
        let role = match reading {
            true => Role::Document,
            false => Role::MultilineTextInput,
        };
        let it = it.role(role);
        if !spoken::is_heard(window) {
            return it;
        }
        self.sync(cx);
        let it = it.aria_label(self.document.read(cx).name());
        let scale = window.scale_factor();
        if reading {
            let page = self.told_page(cx);
            return it.a11y_synthetic_children(move |to| spoken::page(&page, scale, to));
        }
        let mut selection = self.selection;
        if self.is_vim_on(cx) && !selection.is_empty() {
            // The cursor is on the last letter that is selected.
            let at = self.vim_at();
            selection = Selection {
                anchor: at,
                head: at,
            };
        }
        let (lines, told) = (self.told_lines(cx), self.spoken.told.clone());
        let offer = self.suggest_said().map(|(said, at, count)| Offer {
            said: said.into(),
            at,
            count,
        });
        let this = cx.entity().downgrade();
        let typed = this.clone();
        it.a11y_synthetic_children(move |to| {
            spoken::tell(&lines, selection, scale, &told, to);
            spoken::offer(offer, to);
        })
        .on_a11y_action(
            AccessibleAction::SetTextSelection,
            move |data, window, cx| {
                let Some(ActionData::SetTextSelection(asked)) = data else {
                    return;
                };
                let _ = this.update(cx, |this, cx| {
                    if let Some(selection) = this.spoken.told.selection(asked) {
                        this.touched = true;
                        this.select(selection, window, cx);
                    }
                });
            },
        )
        .on_a11y_action(
            AccessibleAction::ReplaceSelectedText,
            move |data, window, cx| {
                let Some(ActionData::Value(new)) = data else {
                    return;
                };
                let _ = typed.update(cx, |this, cx| {
                    this.replace(this.selection.range(), new, false, window, cx);
                });
            },
        )
    }
}
