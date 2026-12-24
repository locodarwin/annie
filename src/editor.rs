//! A view of a document: what is on the screen, the cursor, and what keys and the mouse do.
//!
//! The document is shown as a column of items, each laid out only when it comes into
//! view. An item that was never laid out has a guess for its height; the scroll position
//! is kept as an item and a way into it, so a wrong guess never moves what is on screen.

use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, FocusHandle, Focusable, GlobalElementId, Hitbox, HitboxBehavior,
    InspectorElementId, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, ScrollEvent, Style, Task, UTF16Selection, Window, div, fill, point, prelude::*,
    px, relative, size,
};

use crate::buffer::Selection;
use crate::commands::{Command, Run};
use crate::document::Document;
use crate::text::{Content, Look, Span, TextLayout};
use crate::theme::{self, Theme};
use crate::unicode;

const LINE: Pixels = px(25.);
const TEXT: Pixels = px(14.5);
/// The room above the first line.
const ABOVE: Pixels = px(20.);
const BESIDE: Pixels = px(48.);
const COLUMN: Pixels = px(880.);

struct Item {
    src: Range<usize>,
    /// As laid out, or a guess.
    height: Pixels,
    laid: Option<Rc<Laid>>,
}

/// An item as it is on the screen, from its own top left.
struct Laid {
    height: Pixels,
    text: TextLayout,
}

#[derive(Clone)]
enum Drag {
    Select { unit: Unit, from: Range<usize> },
    Bar { grip: Pixels },
}

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Letter,
    Word,
    Line,
}

pub struct Editor {
    pub document: Entity<Document>,
    focus: FocusHandle,
    pub selection: Selection,
    /// The x that moving up and down keeps to.
    goal: Option<Pixels>,
    /// What an input method is still composing.
    marked: Option<Range<usize>>,
    items: Vec<Item>,
    /// How many of the document's edits the items show.
    seen: usize,
    top: usize,
    into: Pixels,
    pub wrap: bool,
    /// How far long lines are scrolled sideways, when they don't wrap.
    aside: Pixels,
    widest: Pixels,
    bounds: Bounds<Pixels>,
    column: Pixels,
    show_cursor: bool,
    drag: Option<Drag>,
    blink: bool,
    blinking: Option<Task<()>>,
    /// A line copied without being selected, which pastes above the one it is pasted in.
    line_copied: Option<String>,
    /// A place and what comes before it in UTF-16, to count from.
    counted: std::cell::Cell<(usize, usize, usize)>,
}

impl Editor {
    pub fn new(document: Entity<Document>, cx: &mut Context<Self>) -> Self {
        cx.observe(&document, |_, _, cx| cx.notify()).detach();
        let mut editor = Editor {
            document,
            focus: cx.focus_handle(),
            selection: Selection::default(),
            goal: None,
            marked: None,
            items: Vec::new(),
            seen: 0,
            top: 0,
            into: -ABOVE,
            wrap: true,
            aside: px(0.),
            widest: px(0.),
            bounds: Bounds::default(),
            column: COLUMN,
            show_cursor: false,
            drag: None,
            blink: true,
            blinking: None,
            line_copied: None,
            counted: Default::default(),
        };
        editor.rebuild(cx);
        editor
    }

    fn rebuild(&mut self, cx: &App) {
        let buffer = &self.document.read(cx).buffer;
        self.items = (0..buffer.line_count())
            .map(|line| self.item(buffer.line(line)))
            .collect();
        self.seen = buffer.version();
    }

    fn item(&self, src: Range<usize>) -> Item {
        let rows = match self.wrap {
            true => (src.len() as f32 * 8.7 / f32::from(self.column))
                .ceil()
                .max(1.),
            false => 1.,
        };
        Item {
            height: LINE * rows,
            src,
            laid: None,
        }
    }

    /// Catches up with the document's edits, made here or in another view of it.
    fn sync(&mut self, cx: &App) {
        let buffer = &self.document.read(cx).buffer;
        let Some(edit) = buffer.since(self.seen) else {
            return;
        };
        self.seen = buffer.version();
        let first = self.items.partition_point(|i| i.src.end < edit.at);
        let last = self
            .items
            .partition_point(|i| i.src.start <= edit.at + edit.old);
        let from = buffer.line_of(self.items[first].src.start.min(edit.at));
        let to = buffer.line_of(edit.at + edit.new);
        for item in &mut self.items[last..] {
            item.src.start = item.src.start - edit.old + edit.new;
            item.src.end = item.src.end - edit.old + edit.new;
            // Its layout says where in the document each letter is.
            if edit.old != edit.new {
                item.laid = None;
            }
        }
        let new: Vec<Item> = (from..=to).map(|l| self.item(buffer.line(l))).collect();
        let added = new.len();
        self.items.splice(first..last, new);
        if self.top >= last {
            self.top = self.top - (last - first) + added;
        } else if self.top > first {
            self.top = self.top.min(first + added - 1);
        }
        self.selection = self.selection.after(edit);
        self.marked = None;
    }

    /// Everything has to be laid out again, as when the theme or the width changes.
    pub fn forget_layout(&mut self) {
        for item in &mut self.items {
            item.laid = None;
        }
        self.widest = px(0.);
    }

    fn lay(&mut self, index: usize, window: &Window, cx: &App) -> Rc<Laid> {
        if let Some(laid) = &self.items[index].laid {
            return laid.clone();
        }
        let theme = cx.global::<Theme>();
        let look = Look {
            font: theme::mono(),
            size: TEXT,
            color: theme.text,
            back: None,
            underline: None,
            strike: false,
            raise: px(0.),
        };
        let src = self.items[index].src.clone();
        let text = &self.document.read(cx).buffer.text()[src.clone()];
        let mut spans = Vec::new();
        let mut at = src.start;
        for (i, part) in text.split('\t').enumerate() {
            if i > 0 {
                spans.push(Span {
                    content: Content::Tab,
                    src: at..at + 1,
                    look: look.clone(),
                });
                at += 1;
            }
            if !part.is_empty() {
                spans.push(Span {
                    content: Content::Text(part.to_owned().into()),
                    src: at..at + part.len(),
                    look: look.clone(),
                });
                at += part.len();
            }
        }
        let width = self.wrap.then_some(self.column);
        let text = TextLayout::new(&spans, src, &look, LINE, width, window);
        self.widest = self.widest.max(text.width);
        let laid = Rc::new(Laid {
            height: text.height,
            text,
        });
        let item = &mut self.items[index];
        item.height = laid.height;
        item.laid = Some(laid.clone());
        laid
    }

    fn item_of(&self, offset: usize) -> usize {
        let after = self.items.partition_point(|i| i.src.start <= offset);
        after.saturating_sub(1)
    }

    // ---- scrolling

    pub fn scroll_by(&mut self, by: Pixels, window: &Window, cx: &App) {
        self.into += by;
        self.settle(window, cx);
    }

    /// Makes the scroll position one that there is: an item, and a way into that item.
    fn settle(&mut self, window: &Window, cx: &App) {
        while self.into < px(0.) && self.top > 0 {
            self.top -= 1;
            let height = self.lay(self.top, window, cx).height;
            self.into += height;
        }
        while self.top + 1 < self.items.len() {
            let height = self.lay(self.top, window, cx).height;
            if self.into < height {
                break;
            }
            self.into -= height;
            self.top += 1;
        }
        if self.top == 0 {
            self.into = self.into.max(-ABOVE);
        }
        // The end can be scrolled up to the middle, and no further.
        let view = self.bounds.size.height;
        let mut left = view * 0.5;
        let mut index = self.items.len();
        while index > 0 && left > px(0.) {
            index -= 1;
            left -= self.lay(index, window, cx).height;
        }
        if index == 0 {
            let all: Pixels = self.items.iter().map(|i| i.height).sum();
            if all + ABOVE <= view {
                (self.top, self.into) = (0, -ABOVE);
                return;
            }
        }
        if (self.top, -left) > (index, self.into) && self.top > index
            || self.top == index && self.into > -left
        {
            (self.top, self.into) = (index, (-left).max(-ABOVE));
        }
    }

    /// Scrolls no more than it takes to see the cursor.
    fn reveal(&mut self, window: &Window, cx: &App) {
        let view = self.bounds.size.height;
        if view <= px(0.) {
            return;
        }
        let index = self.item_of(self.selection.head);
        let laid = self.lay(index, window, cx);
        let (at, tall) = laid.text.caret(self.selection.head);
        let margin = (tall * 1.5).min(view / 4.);
        let mut y = at.y - self.into;
        if index < self.top {
            y = -view;
        }
        for i in self.top..index {
            y += self.lay(i, window, cx).height;
            if y > view * 2. {
                break;
            }
        }
        if y < margin {
            (self.top, self.into) = (index, at.y - margin);
        } else if y + tall > view - margin {
            (self.top, self.into) = (index, at.y + tall + margin - view);
        }
        if !self.wrap {
            let room = self.column - px(24.);
            self.aside = self
                .aside
                .clamp((at.x - room).max(px(0.)), at.x.max(px(0.)));
        }
        self.settle(window, cx);
    }

    /// The whole height, and how much of it is above the window, as far as is known.
    fn extent(&self) -> (Pixels, Pixels) {
        let above: Pixels = self.items[..self.top].iter().map(|i| i.height).sum();
        let below: Pixels = self.items[self.top..].iter().map(|i| i.height).sum();
        (
            above + below + ABOVE + self.bounds.size.height * 0.5,
            above + self.into + ABOVE,
        )
    }

    // ---- places

    fn left(&self) -> Pixels {
        let room = self.bounds.size.width - self.column;
        self.bounds.left() + (room / 2.).max(px(16.)) - self.aside
    }

    /// The place in the document nearest to a point in the window.
    fn hit(&mut self, at: Point<Pixels>, window: &Window, cx: &App) -> usize {
        let mut y = at.y - self.bounds.top() + self.into;
        let mut index = self.top;
        while y < px(0.) && index > 0 {
            index -= 1;
            y += self.lay(index, window, cx).height;
        }
        loop {
            let laid = self.lay(index, window, cx);
            if y < laid.height || index + 1 == self.items.len() {
                return laid.text.hit(point(at.x - self.left(), y));
            }
            y -= laid.height;
            index += 1;
        }
    }

    // ---- moving and selecting

    fn select(&mut self, to: Selection, window: &mut Window, cx: &mut Context<Self>) {
        if to != self.selection {
            self.document.update(cx, |d, _| d.buffer.end_step());
        }
        self.selection = to;
        self.goal = None;
        self.after_move(window, cx);
    }

    fn after_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_cursor = true;
        self.blink_anew(cx);
        window.invalidate_character_coordinates();
        cx.notify();
    }

    fn blink_anew(&mut self, cx: &mut Context<Self>) {
        self.blink = true;
        self.blinking = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(530))
                    .await;
                let blinked = this.update(cx, |this, cx| {
                    this.blink = !this.blink;
                    cx.notify();
                });
                if blinked.is_err() {
                    return;
                }
            }
        }));
    }

    fn go(&mut self, to: usize, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        let anchor = if extend { self.selection.anchor } else { to };
        self.select(Selection { anchor, head: to }, window, cx);
    }

    /// Up or down by a distance, keeping to the same x.
    fn go_vertically(
        &mut self,
        by: Pixels,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let head = self.selection.head;
        let mut index = self.item_of(head);
        let laid = self.lay(index, window, cx);
        let (at, tall) = laid.text.caret(head);
        let goal = self.goal.unwrap_or(at.x);
        let mut y = at.y + tall / 2. + by;
        let to = loop {
            if y < px(0.) {
                if index == 0 {
                    break 0;
                }
                index -= 1;
                y += self.lay(index, window, cx).height;
                continue;
            }
            let laid = self.lay(index, window, cx);
            if y < laid.height {
                break laid.text.hit(point(goal, y));
            }
            if index + 1 == self.items.len() {
                break self.items[index].src.end;
            }
            y -= laid.height;
            index += 1;
        };
        self.go(to, extend, window, cx);
        self.goal = Some(goal);
    }

    fn unit(&self, unit: Unit, at: usize, cx: &App) -> Range<usize> {
        let buffer = &self.document.read(cx).buffer;
        let line = buffer.line_of(at);
        match unit {
            Unit::Letter => at..at,
            Unit::Word => {
                let line = buffer.line(line);
                let word =
                    unicode::word_at(&buffer.text()[line.clone()], at.min(line.end) - line.start);
                line.start + word.start..line.start + word.end
            }
            Unit::Line => buffer.whole_line(line),
        }
    }

    // ---- editing

    /// Replaces a stretch, and puts the cursor after it.
    pub fn replace(
        &mut self,
        range: Range<usize>,
        new: &str,
        typed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let after = Selection::at(range.start + new.len());
        self.edit(vec![(range, new.to_owned())], after, typed, window, cx);
    }

    pub fn edit(
        &mut self,
        changes: Vec<(Range<usize>, String)>,
        after: Selection,
        typed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.selection;
        #[cfg(debug_assertions)]
        let started = std::time::Instant::now();
        self.document.update(cx, |document, cx| {
            document.buffer.edit(changes, before, after, typed);
            cx.notify();
        });
        self.sync(cx);
        #[cfg(debug_assertions)]
        if std::env::var_os("ANNIE_TIME").is_some() {
            eprintln!("edited in {:?}", started.elapsed());
        }
        self.selection = after;
        self.goal = None;
        self.after_move(window, cx);
    }

    /// The lines the selection touches.
    fn lines(&self, cx: &App) -> Range<usize> {
        let buffer = &self.document.read(cx).buffer;
        let range = self.selection.range();
        let first = buffer.line_of(range.start);
        let mut last = buffer.line_of(range.end);
        if last > first && buffer.line(last).start == range.end {
            last -= 1;
        }
        first..last + 1
    }

    fn indent(&mut self, out: bool, window: &mut Window, cx: &mut Context<Self>) {
        let lines = self.lines(cx);
        let buffer = &self.document.read(cx).buffer;
        let range = self.selection.range();
        if !out
            && lines.len() == 1
            && !range.contains(&buffer.line(lines.start).end)
            && range.is_empty()
        {
            let line = buffer.line(lines.start);
            let column = buffer.text()[line.start..range.start].chars().count();
            return self.replace(range, &" ".repeat(4 - column % 4), true, window, cx);
        }
        let mut changes = Vec::new();
        for line in lines {
            let line = buffer.line(line);
            let text = &buffer.text()[line.clone()];
            if out {
                let spaces = text.bytes().take(4).take_while(|b| *b == b' ').count();
                let tab = text.starts_with('\t') as usize;
                changes.push((line.start..line.start + spaces.max(tab), String::new()));
            } else if !text.is_empty() {
                changes.push((line.start..line.start, "    ".to_owned()));
            }
        }
        // The same letters stay selected.
        let carry = |offset: usize| {
            let mut to = offset;
            for (range, new) in &changes {
                if range.start <= offset {
                    to = to - (range.end.min(offset) - range.start) + new.len();
                }
            }
            to
        };
        let after = Selection {
            anchor: carry(self.selection.anchor),
            head: carry(self.selection.head),
        };
        self.edit(changes, after, false, window, cx);
    }

    fn newline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let range = self.selection.range();
        let buffer = &self.document.read(cx).buffer;
        let line = buffer.line(buffer.line_of(range.start));
        let before = &buffer.text()[line.start..range.start.min(line.end)];
        let indent = &before[..before.len() - before.trim_start_matches([' ', '\t']).len()];
        let new = format!("{}{indent}", buffer.eol);
        self.replace(range, &new, false, window, cx);
    }

    fn copy(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut range = self.selection.range();
        let whole = range.is_empty();
        if whole {
            range = self.unit(Unit::Line, range.start, cx);
        }
        let mut text = self.document.read(cx).buffer.text()[range.clone()].to_owned();
        if whole && !text.ends_with('\n') {
            text.push('\n');
        }
        self.line_copied = whole.then(|| text.clone());
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        if cut {
            self.replace(range, "", false, window, cx);
        }
    }

    pub fn paste(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let buffer = &self.document.read(cx).buffer;
        let new = text
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\n', buffer.eol);
        if self.line_copied.as_deref() == Some(text) && self.selection.is_empty() {
            let start = buffer.line(buffer.line_of(self.selection.head)).start;
            let after = Selection::at(self.selection.head + new.len());
            return self.edit(vec![(start..start, new)], after, false, window, cx);
        }
        self.replace(self.selection.range(), &new, false, window, cx);
    }

    fn page(&self) -> Pixels {
        (self.bounds.size.height - LINE * 2.).max(LINE)
    }

    /// Does what an editor does. False for a command that isn't its own.
    pub fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) -> bool {
        use Command::*;
        self.sync(cx);
        let Selection { head, .. } = self.selection;
        let range = self.selection.range();
        let document = self.document.clone();
        let text = |cx: &App, f: &dyn Fn(&str) -> usize| f(document.read(cx).buffer.text());
        match command {
            Left if !range.is_empty() => self.go(range.start, false, window, cx),
            Right if !range.is_empty() => self.go(range.end, false, window, cx),
            Left | SelectLeft => {
                let to = text(cx, &|t| unicode::prev(t, head));
                self.go(to, command == SelectLeft, window, cx)
            }
            Right | SelectRight => {
                let to = text(cx, &|t| unicode::next(t, head));
                self.go(to, command == SelectRight, window, cx)
            }
            WordLeft | SelectWordLeft => {
                let to = text(cx, &|t| unicode::word_start(t, head));
                self.go(to, command == SelectWordLeft, window, cx)
            }
            WordRight | SelectWordRight => {
                let to = text(cx, &|t| unicode::word_end(t, head));
                self.go(to, command == SelectWordRight, window, cx)
            }
            Up | SelectUp => self.go_vertically(-LINE, command == SelectUp, window, cx),
            Down | SelectDown => self.go_vertically(LINE, command == SelectDown, window, cx),
            PageUp | SelectPageUp => {
                let page = self.page();
                self.scroll_by(-page, window, cx);
                self.go_vertically(-page, command == SelectPageUp, window, cx)
            }
            PageDown | SelectPageDown => {
                let page = self.page();
                self.scroll_by(page, window, cx);
                self.go_vertically(page, command == SelectPageDown, window, cx)
            }
            LineStart | SelectLineStart => {
                let index = self.item_of(head);
                let start = self.lay(index, window, cx).text.row_start(head);
                // The first press goes to the first letter, the next to the very start.
                let end = self.items[index].src.end;
                let indent = text(cx, &|t| {
                    let rest = &t[start..end];
                    rest.len() - rest.trim_start_matches([' ', '\t']).len()
                });
                let to = if head == start + indent {
                    start
                } else {
                    start + indent
                };
                self.go(to, command == SelectLineStart, window, cx)
            }
            LineEnd | SelectLineEnd => {
                let index = self.item_of(head);
                let to = self.lay(index, window, cx).text.row_end(head);
                self.go(to, command == SelectLineEnd, window, cx)
            }
            Top | SelectTop => self.go(0, command == SelectTop, window, cx),
            Bottom | SelectBottom => {
                let to = text(cx, &|t| t.len());
                self.go(to, command == SelectBottom, window, cx)
            }
            ScrollUp | ScrollDown => {
                let by = if command == ScrollUp { -LINE } else { LINE };
                self.scroll_by(by * 2., window, cx);
                cx.notify();
            }
            SelectAll => {
                let end = text(cx, &|t| t.len());
                self.select(
                    Selection {
                        anchor: 0,
                        head: end,
                    },
                    window,
                    cx,
                );
                self.show_cursor = false;
            }
            SelectLine => {
                let end = self.unit(Unit::Line, range.end, cx).end;
                let start = self.unit(Unit::Line, range.start, cx).start;
                self.select(
                    Selection {
                        anchor: start,
                        head: end,
                    },
                    window,
                    cx,
                )
            }
            Undo | Redo => {
                let to = self.document.update(cx, |document, cx| {
                    cx.notify();
                    match command {
                        Undo => document.buffer.undo(),
                        _ => document.buffer.redo(),
                    }
                });
                self.sync(cx);
                if let Some(to) = to {
                    self.select(to, window, cx);
                }
            }
            Cut | Copy => self.copy(command == Cut, window, cx),
            Paste => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.paste(&text, window, cx);
                }
            }
            DeleteLine => {
                let lines = self.lines(cx);
                let buffer = &self.document.read(cx).buffer;
                let mut range =
                    buffer.line(lines.start).start..buffer.whole_line(lines.end - 1).end;
                if range.end == buffer.len() && lines.start > 0 {
                    range.start = buffer.line(lines.start - 1).end;
                }
                self.replace(range, "", false, window, cx)
            }
            Backspace | Delete | BackspaceWord | DeleteWord => {
                let range = match command {
                    _ if !range.is_empty() => range,
                    Backspace => text(cx, &|t| unicode::prev(t, head))..head,
                    Delete => head..text(cx, &|t| unicode::next(t, head)),
                    BackspaceWord => text(cx, &|t| unicode::word_start(t, head))..head,
                    _ => head..text(cx, &|t| unicode::word_end(t, head)),
                };
                self.replace(range, "", command == Backspace, window, cx)
            }
            Newline => self.newline(window, cx),
            Indent | Outdent => self.indent(command == Outdent, window, cx),
            Wrap => {
                self.wrap = !self.wrap;
                self.aside = px(0.);
                self.forget_layout();
                self.after_move(window, cx);
            }
            _ => return false,
        }
        true
    }

    // ---- the mouse

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.sync(cx);
        window.focus(&self.focus, cx);
        if let Some(bar) = self.bar()
            && event.position.x > self.bounds.right() - px(14.)
        {
            let grip = match bar.contains(&point(bar.left(), event.position.y)) {
                true => event.position.y - bar.top(),
                false => bar.size.height / 2.,
            };
            self.drag = Some(Drag::Bar { grip });
            return self.drag_to(event.position, window, cx);
        }
        let at = self.hit(event.position, window, cx);
        let unit = match event.click_count {
            1 => Unit::Letter,
            2 => Unit::Word,
            _ => Unit::Line,
        };
        let from = match event.modifiers.shift {
            true => self.selection.anchor..self.selection.anchor,
            false => self.unit(unit, at, cx),
        };
        self.drag = Some(Drag::Select { unit, from });
        self.drag_to(event.position, window, cx);
    }

    fn drag_to(&mut self, to: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        match self.drag.clone() {
            Some(Drag::Select { unit, from }) => {
                let at = self.hit(to, window, cx);
                let now = self.unit(unit, at, cx);
                let selection = match now.start < from.start {
                    true => Selection {
                        anchor: from.end,
                        head: now.start,
                    },
                    false => Selection {
                        anchor: from.start,
                        head: now.end.max(from.end),
                    },
                };
                if selection != self.selection || self.drag.is_none() {
                    self.select(selection, window, cx);
                    self.show_cursor = false;
                }
            }
            Some(Drag::Bar { grip }) => {
                let Some(bar) = self.bar() else { return };
                let room = self.bounds.size.height - bar.size.height;
                let part = ((to.y - grip - self.bounds.top()) / room).clamp(0., 1.);
                let (all, _) = self.extent();
                let mut left = (all - self.bounds.size.height) * part - ABOVE;
                self.top = 0;
                while self.top + 1 < self.items.len() && left > self.items[self.top].height {
                    left -= self.items[self.top].height;
                    self.top += 1;
                }
                self.into = left;
                self.settle(window, cx);
                cx.notify();
            }
            None => {}
        }
    }

    /// The scroll bar's handle, if there is more than fits.
    fn bar(&self) -> Option<Bounds<Pixels>> {
        let (all, above) = self.extent();
        let view = self.bounds.size.height;
        let content = all - view * 0.5;
        if content <= view {
            return None;
        }
        let tall = (view * (view / all)).max(px(36.));
        let y = (view - tall) * (above / (all - view)).clamp(0., 1.);
        Some(Bounds::new(
            point(self.bounds.right() - px(10.), self.bounds.top() + y),
            size(px(6.), tall),
        ))
    }

    // ---- UTF-16, which input methods count in

    fn to_utf16(&self, offset: usize, cx: &App) -> usize {
        let buffer = &self.document.read(cx).buffer;
        let text = buffer.text();
        let (version, near, units) = self.counted.get();
        let (near, units) = match version == buffer.version() {
            true => (near, units),
            false => (0, 0),
        };
        let count =
            |range: Range<usize>| -> usize { text[range].chars().map(char::len_utf16).sum() };
        let units = match offset >= near {
            true => units + count(near..offset),
            false => units - count(offset..near),
        };
        self.counted.set((buffer.version(), offset, units));
        units
    }

    fn from_utf16(&self, units: usize, cx: &App) -> usize {
        let buffer = &self.document.read(cx).buffer;
        let text = buffer.text();
        let (version, near, mut at) = self.counted.get();
        let mut offset = near;
        if version != buffer.version() || units < at {
            (offset, at) = match version == buffer.version() && at - units < at / 2 {
                true => {
                    let mut offset = near;
                    for c in text[..near].chars().rev() {
                        if at <= units {
                            break;
                        }
                        at -= c.len_utf16();
                        offset -= c.len_utf8();
                    }
                    (offset, at)
                }
                false => (0, 0),
            };
        }
        for c in text[offset..].chars() {
            if at >= units {
                break;
            }
            at += c.len_utf16();
            offset += c.len_utf8();
        }
        offset
    }

    fn range_from_utf16(&self, range: &Range<usize>, cx: &App) -> Range<usize> {
        self.from_utf16(range.start, cx)..self.from_utf16(range.end, cx)
    }

    fn range_to_utf16(&self, range: &Range<usize>, cx: &App) -> Range<usize> {
        self.to_utf16(range.start, cx)..self.to_utf16(range.end, cx)
    }

    /// Where a place is in the window, if it is laid out.
    fn window_position(&self, offset: usize) -> Option<Bounds<Pixels>> {
        let index = self.item_of(offset);
        let mut y = self.bounds.top() - self.into;
        if index < self.top {
            return None;
        }
        for item in &self.items[self.top..index] {
            y += item.laid.as_ref()?.height;
        }
        let (at, tall) = self.items[index].laid.as_ref()?.text.caret(offset);
        Some(Bounds::new(
            point(self.left() + at.x, y + at.y),
            size(px(2.), tall),
        ))
    }
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range, cx);
        *actual = Some(self.range_to_utf16(&range, cx));
        Some(self.document.read(cx).buffer.text()[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        self.sync(cx);
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selection.range(), cx),
            reversed: self.selection.head < self.selection.anchor,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.range_from_utf16(&range, cx);
        let to = Selection {
            anchor: range.start,
            head: range.end,
        };
        self.select(to, window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        let end = self.document.read(cx).buffer.len();
        Some(self.to_utf16(end, cx))
    }

    fn marked_text_range(&self, _: &mut Window, cx: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked
            .as_ref()
            .map(|range| self.range_to_utf16(range, cx))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync(cx);
        let range = range
            .map(|range| self.range_from_utf16(&range, cx))
            .or(self.marked.take())
            .unwrap_or(self.selection.range());
        self.replace(range, new, true, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync(cx);
        let range = range
            .map(|range| self.range_from_utf16(&range, cx))
            .or(self.marked.take())
            .unwrap_or(self.selection.range());
        let start = range.start;
        self.replace(range, new, true, window, cx);
        self.marked = (!new.is_empty()).then(|| start..start + new.len());
        if let Some(selected) = selected {
            let place = |units: usize| {
                let mut left = units;
                let end = new.char_indices().find(|(_, c)| {
                    let done = left == 0;
                    left = left.saturating_sub(c.len_utf16());
                    done
                });
                start + end.map_or(new.len(), |(i, _)| i)
            };
            self.selection = Selection {
                anchor: place(selected.start),
                head: place(selected.end),
            };
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let start = self.from_utf16(range.start, cx);
        self.window_position(start)
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range, bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let offset = self.hit(at, window, cx);
        Some(self.to_utf16(offset, cx))
    }
}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, Run(command): &Run, window, cx| {
                if !this.run(*command, window, cx) {
                    cx.propagate();
                }
            }))
            .child(Page {
                editor: cx.entity(),
            })
    }
}

/// The part of the editor that lays out and paints what is in view.
struct Page {
    editor: Entity<Editor>,
}

struct Painted {
    items: Vec<(Rc<Laid>, Range<usize>, Pixels)>,
    hitbox: Hitbox,
}

impl Element for Page {
    type RequestLayoutState = ();
    type PrepaintState = Painted;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Painted {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        #[cfg(debug_assertions)]
        let started = std::time::Instant::now();
        let items = self.editor.update(cx, |editor, cx| {
            editor.sync(cx);
            let column = (bounds.size.width - BESIDE * 2.).min(COLUMN).max(px(120.));
            let resized = editor.bounds.size != bounds.size;
            editor.bounds = bounds;
            if column != editor.column {
                editor.column = column;
                editor.forget_layout();
            }
            if resized {
                editor.settle(window, cx);
            }
            if std::mem::take(&mut editor.show_cursor) {
                editor.reveal(window, cx);
            }
            // A selection dragged past an edge scrolls on by itself.
            if let Some(Drag::Select { .. }) = editor.drag {
                let mouse = window.mouse_position();
                let past =
                    (mouse.y - bounds.bottom()).max(px(0.)) + (mouse.y - bounds.top()).min(px(0.));
                if past != px(0.) {
                    editor.scroll_by(past * 0.25, window, cx);
                    editor.drag_to(mouse, window, cx);
                    window.request_animation_frame();
                }
            }
            let mut items = Vec::new();
            let mut y = bounds.top() - editor.into;
            let mut index = editor.top;
            while y < bounds.bottom() && index < editor.items.len() {
                let laid = editor.lay(index, window, cx);
                let height = laid.height;
                items.push((laid, editor.items[index].src.clone(), y));
                y += height;
                index += 1;
            }
            items
        });
        #[cfg(debug_assertions)]
        if std::env::var_os("ANNIE_TIME").is_some() {
            eprintln!("laid out in {:?}", started.elapsed());
        }
        Painted { items, hitbox }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        painted: &mut Painted,
        window: &mut Window,
        cx: &mut App,
    ) {
        let editor = self.editor.read(cx);
        let focus = editor.focus.clone();
        let (left, selection) = (editor.left(), editor.selection);
        let marked = editor.marked.clone();
        let cursor = (focus.is_focused(window) && editor.blink)
            .then(|| editor.window_position(selection.head))
            .flatten();
        let bar = editor.bar();
        let dragging_bar = matches!(editor.drag, Some(Drag::Bar { .. }));
        let theme = cx.global::<Theme>();
        let (accent, back, text) = (theme.accent, theme.selection, theme.text);

        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );
        window.set_cursor_style(CursorStyle::IBeam, &painted.hitbox);
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            let range = selection.range();
            for (laid, src, y) in &painted.items {
                let origin = point(left, *y);
                if range.start < src.end || range.end > src.end {
                    for mut area in laid.text.boxes(&range) {
                        area.origin += origin;
                        window.paint_quad(fill(area, back));
                    }
                }
                // The line's end, when it is selected too.
                if range.start <= src.end && range.end > src.end {
                    let (at, tall) = laid.text.caret(src.end);
                    window.paint_quad(fill(Bounds::new(origin + at, size(px(7.), tall)), back));
                }
                if let Some(marked) = &marked {
                    for area in laid.text.boxes(marked) {
                        let at = point(area.left(), area.bottom() - px(3.));
                        let line = Bounds::new(origin + at, size(area.size.width, px(1.)));
                        window.paint_quad(fill(line, text));
                    }
                }
            }
            for (laid, _, y) in &painted.items {
                laid.text.paint(point(left, *y), bounds, window, cx);
            }
            if let Some(mut at) = cursor {
                let tall = at.size.height * 0.84;
                at.origin.y += (at.size.height - tall) / 2.;
                at.size.height = tall;
                window.paint_quad(fill(at, accent).corner_radii(px(1.)));
            }
            if let Some(bar) = bar {
                let near = dragging_bar
                    || bounds.contains(&window.mouse_position())
                        && window.mouse_position().x > bounds.right() - px(14.);
                let color = text.opacity(if near { 0.32 } else { 0.13 });
                window.paint_quad(fill(bar, color).corner_radii(px(3.)));
            }
        });

        let (editor, hitbox) = (self.editor.clone(), painted.hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase.bubble() && event.button == MouseButton::Left && hitbox.is_hovered(window) {
                editor.update(cx, |editor, cx| editor.mouse_down(event, window, cx));
            }
        });
        let editor = self.editor.clone();
        let near = move |x: Pixels| x > bounds.right() - px(14.);
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if !phase.bubble() {
                return;
            }
            editor.update(cx, |editor, cx| {
                if editor.drag.is_some() {
                    editor.drag_to(event.position, window, cx);
                }
                if near(event.position.x) || dragging_bar {
                    cx.notify();
                }
            });
        });
        let editor = self.editor.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase.bubble() && event.button == MouseButton::Left {
                editor.update(cx, |editor, cx| {
                    if editor.drag.take().is_some() {
                        cx.notify();
                    }
                });
            }
        });
        let (editor, hitbox) = (self.editor.clone(), painted.hitbox.clone());
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase.bubble() && hitbox.should_handle_scroll(window) {
                let delta = event.delta.pixel_delta(LINE);
                editor.update(cx, |editor, cx| {
                    editor.scroll_by(-delta.y, window, cx);
                    if !editor.wrap {
                        let most = (editor.widest - editor.column + px(24.)).max(px(0.));
                        editor.aside = (editor.aside - delta.x).clamp(px(0.), most);
                    }
                    cx.notify();
                });
            }
        });
    }
}
