//! A view of a document: what is on the screen, the cursor, and what keys and the mouse do.
//!
//! The document is shown as a column of items, each laid out only when it comes into
//! view. An item that was never laid out has a guess for its height; the scroll position
//! is kept as an item and a way into it, so a wrong guess never moves what is on screen.

mod count;
mod fold;
mod form;
mod grid;
mod media;
mod picture;
mod slide;
mod spoken;
mod suggest;
mod typing;
mod vim;
pub mod write;

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, ExternalPaths, FocusHandle,
    Focusable, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, LayoutId, Modifiers,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels, Point,
    ScrollEvent, Style, Task, UTF16Selection, Window, div, fill, point, prelude::*, px, relative,
    size,
};

use typing::Lines;

use crate::buffer::Selection;
use crate::code::Tones;
use crate::commands::{Command, Run};
use crate::diagram::Drawing;
use crate::document::Document;
use crate::lang::say;
use crate::md::{self, Kind, Notes};
use crate::page::{self, Hot, Item, Laid, Mode, Pictures, Setting};
use crate::settings::{self, Settings};
use crate::theme::{self, Theme};
use crate::unicode;
use crate::windows;

/// The room above the first line.
const ABOVE: Pixels = px(20.);

/// How large the map is beside the page.
const MAP: f32 = 0.11;

static NO_TONES: Tones = Vec::new();

#[derive(Clone)]
enum Drag {
    Select {
        unit: Unit,
        from: Range<usize>,
    },
    Bar {
        grip: Pixels,
    },
    Map {
        last: Pixels,
    },
    /// The corner of a picture: where it is in the source, the place in the window that it
    /// grows from, and its width. One in the middle grows to both sides.
    Picture {
        src: Range<usize>,
        from: Pixels,
        both: bool,
        width: Pixels,
    },
}

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Letter,
    Word,
    Line,
}

/// What a view asks of the window it is in.
pub enum Event {
    /// A link to something that isn't on the web.
    Follow(String),
    /// A preview was scrolled, to this place.
    Scrolled(f32),
    /// It goes somewhere else in the document, from what was selected and at the top.
    Leapt(Selection, f32),
    /// The pointer rests on a link, or no longer does.
    Rested(Option<(String, Bounds<Pixels>)>),
    /// Asked for its menu, at a place in the window and maybe on a link; true for a page
    /// that is only read.
    Menu(Point<Pixels>, Option<String>, bool),
    /// Something to tell.
    Say(String),
    /// To be closed, saved or not.
    Quit(bool),
    /// A picture was clicked.
    Picture(PathBuf),
    Diagram(Rc<Drawing>),
}

impl EventEmitter<Event> for Editor {}

pub struct Editor {
    pub mode: Mode,
    /// The rendered page beside the source, in the live preview.
    preview: Option<Entity<Editor>>,
    /// Whether this is such a page itself.
    beside: bool,
    /// Whether it can have a map along its side.
    pub mapped: bool,
    /// Whether it was scrolled here, and not by the view beside it.
    scrolled: bool,
    pub document: Entity<Document>,
    focus: FocusHandle,
    pub selection: Selection,
    /// What was looked for, wherever it is.
    pub hits: Vec<Range<usize>>,
    /// The x that moving up and down keeps to.
    goal: Option<Pixels>,
    /// What an input method is still composing.
    marked: Option<Range<usize>>,
    items: Vec<Item>,
    /// How many of them are the footnotes at the end, which are out of order.
    tail: usize,
    notes: Notes,
    copied: Option<usize>,
    pictures: Pictures,
    /// Looks for changes in what is embedded.
    watch: Option<Task<()>>,
    /// Where to be scrolled to, once it is known how wide the page is.
    start: Option<f32>,
    /// How many of the document's edits the items show.
    seen: usize,
    top: usize,
    into: Pixels,
    pub wrap: bool,
    /// Where markdown shows, in live mode: around the cursor, or where it was when
    /// something began to be selected.
    open: Option<usize>,
    /// Whether anything was done here yet. Until then the page shows no markdown.
    touched: bool,
    /// Whether front matter is unfolded.
    front: bool,
    /// How far wide blocks are scrolled sideways, and how far they can be, by where they
    /// start.
    asides: HashMap<usize, (Pixels, Pixels)>,
    /// How far long lines are scrolled sideways, when they don't wrap.
    aside: Pixels,
    widest: Pixels,
    bounds: Bounds<Pixels>,
    column: Pixels,
    show_cursor: bool,
    drag: Option<Drag>,
    /// The link under the pointer, and the wait until it is shown what it leads to.
    over: Option<String>,
    resting: Option<Task<()>>,
    blink: bool,
    blinking: Option<Task<()>>,
    /// A line copied without being selected, which pastes above the one it is pasted in.
    line_copied: Option<String>,
    /// What is offered beside the cursor while typing.
    suggest: Option<suggest::Suggest>,
    /// Where it was put away with Escape.
    quiet: Option<usize>,
    /// The folder whose files links can lead to.
    pub root: Option<std::path::PathBuf>,
    names: Option<suggest::Names>,
    naming: Option<Task<()>>,
    /// They were just read, for what is being typed.
    renew: bool,
    /// Whether the bar over the selection shows, and the wait until it does.
    tools: bool,
    tooling: Option<Task<()>>,
    folds: fold::Folds,
    tally: count::Tally,
    /// The digits of the last line's number, where the lines have numbers.
    digits: usize,
    pub vim: vim::Vim,
    spoken: spoken::Spoken,
    /// A place and what comes before it in UTF-16, to count from.
    counted: std::cell::Cell<(usize, usize, usize)>,
}

impl Editor {
    pub fn new(document: Entity<Document>, cx: &mut Context<Self>) -> Self {
        cx.observe(&document, |_, _, cx| cx.notify()).detach();
        let mode = match document.read(cx).language() {
            Some(_) => Mode::Source,
            None => Mode::Live,
        };
        let mut editor = Editor {
            document,
            mode,
            preview: None,
            beside: false,
            mapped: false,
            scrolled: false,
            open: None,
            touched: false,
            front: false,
            asides: HashMap::new(),
            focus: cx.focus_handle(),
            selection: Selection::default(),
            hits: Vec::new(),
            goal: None,
            marked: None,
            items: Vec::new(),
            tail: 0,
            notes: Notes::new(),
            copied: None,
            pictures: Pictures::default(),
            watch: None,
            start: None,
            seen: 0,
            top: 0,
            into: -ABOVE,
            wrap: cx.global::<Settings>().wrap,
            aside: px(0.),
            widest: px(0.),
            bounds: Bounds::default(),
            column: theme::column(false),
            show_cursor: false,
            drag: None,
            over: None,
            resting: None,
            suggest: None,
            quiet: None,
            root: None,
            names: None,
            naming: None,
            renew: false,
            tools: false,
            tooling: None,
            blink: true,
            blinking: None,
            line_copied: None,
            folds: Default::default(),
            tally: Default::default(),
            digits: 0,
            vim: Default::default(),
            spoken: Default::default(),
            counted: Default::default(),
        };
        editor.rebuild(cx);
        editor
    }

    fn rebuild(&mut self, cx: &App) {
        let document = self.document.read(cx);
        let buffer = &document.buffer;
        self.items = match self.mode {
            Mode::Source => (0..buffer.line_count())
                .map(|line| self.line(buffer.line(line)))
                .collect(),
            _ => self.page_items(0..buffer.len(), cx),
        };
        self.seen = buffer.version();
        self.tail = 0;
        self.number(cx);
        if !self.folds.is_empty() {
            self.refold(cx);
        }
    }

    /// Numbers the footnotes, and puts them after a page that is read.
    fn number(&mut self, cx: &App) {
        let document = self.document.read(cx);
        let text = document.buffer.text();
        let notes = md::notes(text, &document.markdown.refs);
        let numbers = |n: &Notes| n.values().map(|(n, _)| *n).sum::<usize>();
        let moved = notes.len() != self.notes.len()
            || numbers(&notes) != numbers(&self.notes)
            || notes
                .iter()
                .any(|(k, (n, _))| self.notes.get(k).is_none_or(|(m, _)| m != n));
        self.notes = notes;
        if moved && self.mode != Mode::Source {
            self.forget_layout();
        }
        if self.mode == Mode::Reading {
            let tail = page::notes(text, &document.markdown, &self.notes, self.column);
            self.tail = tail.len();
            self.items.extend(tail);
        }
    }

    fn page_items(&self, region: Range<usize>, cx: &App) -> Vec<Item> {
        let document = self.document.read(cx);
        page::items(
            document.buffer.text(),
            &document.markdown,
            region,
            self.mode,
            self.front,
            self.column,
        )
    }

    fn line(&self, src: Range<usize>) -> Item {
        let rows = match self.wrap {
            true => (src.len() as f32 * f32::from(theme::px(8.7)) / f32::from(self.column))
                .ceil()
                .max(1.),
            false => 1.,
        };
        Item {
            height: page::source_line() * rows,
            src,
            laid: None,
            leaf: None,
        }
    }

    /// Catches up with the document's edits, made here or in another view of it.
    fn sync(&mut self, cx: &App) {
        let document = self.document.read(cx);
        let buffer = &document.buffer;
        let Some(edit) = buffer.since(self.seen) else {
            return;
        };
        let region = document.parsed_since(self.seen).unwrap_or(edit);
        if document.refs_moved > self.seen || document.language().is_some() {
            self.forget_layout();
        }
        self.seen = buffer.version();
        self.items.truncate(self.items.len() - self.tail);
        self.tail = 0;
        self.top = self.top.min(self.items.len() - 1);
        let (range, new) = match self.mode {
            Mode::Source => {
                let first = self.items.partition_point(|i| i.src.end < edit.at);
                let end = edit.at + edit.old;
                let last = self.items.partition_point(|i| i.src.start <= end);
                let from = buffer.line_of(self.items[first].src.start.min(edit.at));
                let to = buffer.line_of(edit.at + edit.new);
                // Lines that weren't touched can still mean something else now.
                let near = self.items.partition_point(|i| i.src.start < region.at);
                for item in &mut self.items[near..] {
                    if item.src.start > region.at + region.old {
                        break;
                    }
                    item.laid = None;
                }
                let new = (from..=to).map(|l| self.line(buffer.line(l))).collect();
                (first..last, new)
            }
            _ => {
                let end = region.at + region.new;
                let range = page::replaced(&self.items, region, end == buffer.len());
                (range, self.page_items(region.at..end, cx))
            }
        };
        let mut new: Vec<Item> = new;
        // What is the same as before is as tall as before.
        let old = &self.items[range.clone()];
        let same = |a: &Item, b: &Item| a.src.len() == b.src.len();
        let front = old.iter().zip(&mut new).take_while(|(a, b)| same(a, b));
        let front = front.map(|(a, b)| b.height = a.height).count();
        let back = old[front..].iter().rev().zip(new[front..].iter_mut().rev());
        back.take_while(|(a, b)| same(a, b))
            .for_each(|(a, b)| b.height = a.height);

        for item in &mut self.items[range.end..] {
            item.src.start = item.src.start - edit.old + edit.new;
            item.src.end = item.src.end - edit.old + edit.new;
        }
        let top = edit.carry(self.items[self.top].src.start);
        let added = new.len();
        self.items.splice(range.clone(), new);
        if self.top >= range.end {
            self.top = self.top - range.len() + added;
        } else if self.top >= range.start {
            self.top = self.item_of(top);
        }
        self.selection = self.selection.after(edit);
        self.folds.carry(edit);
        for hit in &mut self.hits {
            *hit = edit.carry(hit.start)..edit.carry(hit.end);
        }
        self.open = self.open.map(|o| edit.carry(o));
        if !self.asides.is_empty() {
            let asides = std::mem::take(&mut self.asides);
            self.asides = asides
                .into_iter()
                .map(|(at, a)| (edit.carry(at), a))
                .collect();
        }
        self.marked = None;
        self.number(cx);
    }

    /// The theme, or the type, or its size is another.
    pub fn themed(&mut self, cx: &mut Context<Self>) {
        self.sync(cx);
        let (_, selection, top) = self.place();
        self.column = theme::column(self.mode == Mode::Source);
        self.forget_layout();
        self.rebuild(cx);
        self.start_at(selection, top, cx);
        if let Some(preview) = &self.preview {
            preview.update(cx, |preview, cx| preview.themed(cx));
        }
    }

    /// Everything has to be laid out again, as when the theme or the width changes.
    pub fn forget_layout(&mut self) {
        for item in &mut self.items {
            item.laid = None;
        }
        self.widest = px(0.);
        self.asides
            .values_mut()
            .for_each(|(_, most)| *most = px(0.));
    }

    /// Shows the markdown around the cursor, and no longer where it was.
    fn open_here(&mut self) {
        if self.mode != Mode::Live {
            self.open = None;
            return;
        }
        let selecting = !self.selection.is_empty() && self.open.is_some();
        if selecting || self.drag.is_some() || !self.touched {
            return;
        }
        let open = Some(self.selection.head);
        if open == self.open {
            return;
        }
        for at in [self.open, open].into_iter().flatten() {
            let index = self.item_of(at);
            self.items[index].laid = None;
        }
        self.open = open;
    }

    /// Shows the document another way, with the cursor or the first line where it was.
    fn set_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.sync(cx);
        // Code has no page to show.
        let mode = match self.document.read(cx).language() {
            Some(_) => Mode::Source,
            None => mode,
        };
        self.preview = None;
        cx.notify();
        if mode == self.mode {
            return;
        }
        let view = self.bounds.size.height;
        let cursor = self.window_position(self.selection.head);
        let cursor = cursor.map(|at| at.top() - self.bounds.top());
        let (keep, y) = match cursor.filter(|y| *y >= px(0.) && *y < view) {
            Some(y) if self.mode != Mode::Reading => (self.selection.head, y),
            _ => {
                let item = self.items[self.top].src.start;
                let laid = self.lay(self.top, window, cx);
                let at = laid.hit(point(px(0.), self.into.max(px(0.))));
                (item + at, laid.caret(at).0.y - self.into)
            }
        };
        self.mode = mode;
        self.open = (mode == Mode::Live && self.touched).then_some(self.selection.head);
        self.asides.clear();
        self.aside = px(0.);
        self.widest = px(0.);
        self.column = self.fitting(self.bounds.size.width);
        self.rebuild(cx);
        self.top = self.item_of(keep);
        let at = self
            .lay(self.top, window, cx)
            .caret(keep - self.items[self.top].src.start);
        self.into = at.0.y - y;
        self.settle(window, cx);
        self.blink_anew(cx);
        window.invalidate_character_coordinates();
        cx.notify();
    }

    fn next_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.mode {
            Mode::Live => self.show_preview(window, cx),
            Mode::Source if self.preview.is_some() => self.set_mode(Mode::Source, window, cx),
            _ => self.set_mode(Mode::Live, window, cx),
        }
    }

    /// Source, with the page it makes beside it.
    fn show_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_mode(Mode::Source, window, cx);
        if self.document.read(cx).language().is_some() {
            return;
        }
        let document = self.document.clone();
        let preview = cx.new(|cx| {
            let mut preview = Editor::new(document, cx);
            preview.beside = true;
            preview.mode = Mode::Reading;
            preview.rebuild(cx);
            preview
        });
        cx.subscribe_in(&preview, window, |this, _, event, window, cx| match event {
            Event::Rested(link) => cx.emit(Event::Rested(link.clone())),
            Event::Leapt(selection, top) => cx.emit(Event::Leapt(*selection, *top)),
            Event::Scrolled(to) => {
                this.scroll_to(*to, window, cx);
                cx.notify();
            }
            Event::Follow(link) => cx.emit(Event::Follow(link.clone())),
            Event::Menu(at, link, _) => cx.emit(Event::Menu(*at, link.clone(), true)),
            Event::Say(what) => cx.emit(Event::Say(what.clone())),
            Event::Quit(save) => cx.emit(Event::Quit(*save)),
            Event::Picture(path) => cx.emit(Event::Picture(path.clone())),
            Event::Diagram(drawing) => cx.emit(Event::Diagram(drawing.clone())),
        })
        .detach();
        self.preview = Some(preview);
        self.scrolled = true;
    }

    /// What is at the top of the view: a place in the document, and a part of a line.
    fn scrolled_to(&self) -> f32 {
        let item = &self.items[self.top];
        let part = f32::from(self.into) / f32::from(item.height).max(1.);
        item.src.start as f32 + part.min(1.) * (item.src.len() + 1) as f32
    }

    fn scroll_to(&mut self, to: f32, window: &Window, cx: &App) {
        self.sync(cx);
        self.top = self.item_of(to.max(0.) as usize);
        let src = self.items[self.top].src.clone();
        let height = self.lay(self.top, window, cx).height;
        let part = (to - src.start as f32) / (src.len() + 1) as f32;
        self.into = height * part;
        if to < 0. {
            self.into = -ABOVE;
        }
        self.settle(window, cx);
    }

    /// The way it shows the document, as its command, what is selected, and what is at the
    /// top: enough to be the same again with `start_at`.
    pub fn place(&self) -> (Command, Selection, f32) {
        let mode = match self.mode {
            Mode::Live => Command::Live,
            Mode::Source if self.preview.is_some() => Command::Preview,
            Mode::Source => Command::Source,
            Mode::Reading => Command::Reading,
        };
        let top = self.start.unwrap_or_else(|| self.scrolled_to());
        (mode, self.selection, top)
    }

    pub fn start_at(&mut self, selection: Selection, top: f32, cx: &mut Context<Self>) {
        let text = self.document.read(cx).buffer.text();
        let within = |at: usize| text.floor_char_boundary(at);
        self.selection = Selection {
            anchor: within(selection.anchor),
            head: within(selection.head),
        };
        self.start = Some(top);
        cx.notify();
    }

    /// Goes to a heading by the name links have for it.
    pub fn go_to_heading(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.document.read(cx);
        let at = document.markdown.heading(document.buffer.text(), name);
        if let Some(at) = at {
            self.jump(at, window, cx);
        }
    }

    /// Jumps, and lets it be known, so that there is a way back.
    pub fn leap(&mut self, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(Event::Leapt(self.selection, self.scrolled_to()));
        self.jump(to, window, cx);
    }

    /// Selects a match, and brings it into view.
    pub fn show_range(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.sync(cx);
        let (anchor, head) = (range.start, range.end);
        self.select(Selection { anchor, head }, window, cx);
    }

    /// What is being read: the line with the cursor if that is in view, or else what is
    /// near the top.
    pub fn reading_at(&self) -> Range<usize> {
        let mut y = -self.into;
        let mut near = self.top;
        let head = self.selection.head;
        for (index, item) in self.items.iter().enumerate().skip(self.top) {
            if y > self.bounds.size.height {
                break;
            }
            if self.mode != Mode::Reading && (item.src.start..=item.src.end).contains(&head) {
                return item.src.clone();
            }
            if y < page::source_line() * 3. {
                near = index;
            }
            y += item.height;
        }
        self.items[near].src.clone()
    }

    pub fn next_heading(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.sync(cx);
        let here = self.reading_at();
        let document = self.document.read(cx);
        let headings = document.markdown.headings(document.buffer.text());
        let mut places = headings.iter().map(|h| h.at);
        let to = match forward {
            true => places.find(|at| *at > here.end),
            false => places.rfind(|at| *at < here.start),
        };
        if let Some(to) = to {
            self.jump(to, window, cx);
        }
    }

    /// Goes to the next picture after the cursor, or the first, and says which it is.
    pub fn next_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) -> String {
        self.sync(cx);
        let here = match self.mode {
            Mode::Reading => self.reading_at().end,
            _ => self.selection.head,
        };
        let document = self.document.read(cx);
        let mut links = document.markdown.links(document.buffer.text());
        links.retain(|l| l.picture);
        let next = links.iter().find(|l| l.src.start > here).or(links.first());
        let Some(next) = next else {
            return say!("There are no pictures here").into();
        };
        let said = match next.url.contains("://") {
            true => next.url.clone(),
            false => self.pictures.path(&next.url).display().to_string(),
        };
        self.jump(next.src.start, window, cx);
        said
    }

    /// Goes to the next problem after the cursor, or the one before it, and says what it is.
    fn next_problem(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let here = match self.mode {
            Mode::Reading => self.reading_at().start,
            _ => self.selection.range().start,
        };
        let problems = &self.document.read(cx).problems;
        let next = match forward {
            true => problems.iter().find(|p| p.src.start > here),
            false => problems.iter().rev().find(|p| p.src.start < here),
        };
        let around = if forward {
            problems.first()
        } else {
            problems.last()
        };
        let Some(next) = next.or(around).cloned() else {
            let said = match cx.global::<Settings>().checks {
                true => say!("No problems found"),
                false => say!("Looking for problems is off"),
            };
            return cx.emit(Event::Say(said.into()));
        };
        let at = next.src.start;
        self.leap(at, window, cx);
        cx.emit(Event::Say(next.said));
    }

    /// The line of the cursor, or of what is read, to be marked.
    pub fn line_here(&self, cx: &App) -> usize {
        let buffer = &self.document.read(cx).buffer;
        match self.mode {
            Mode::Reading => buffer.line_of(self.reading_at().start),
            _ => buffer.line_of(self.selection.head),
        }
    }

    /// Puts the cursor somewhere, and that place near the top of the view.
    pub fn jump(&mut self, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.sync(cx);
        self.go(to, false, window, cx);
        self.show_cursor = false;
        self.top = self.item_of(to);
        self.into = -page::source_line() * 2.;
        self.scrolled = true;
        self.settle(window, cx);
        cx.notify();
    }

    /// The least room beside the text.
    fn margin(&self) -> Pixels {
        if self.digits > 0 {
            return px(44.) + theme::px(7.6) * self.digits as f32;
        }
        px(if self.beside || self.preview.is_some() {
            32.
        } else {
            48.
        })
    }

    /// How wide the text is in a view this wide.
    fn fitting(&self, width: Pixels) -> Pixels {
        let most = theme::column(self.mode == Mode::Source);
        let other = if self.digits > 0 {
            px(32.)
        } else {
            self.margin()
        };
        (width - self.margin() - other).min(most).max(px(120.))
    }

    fn lay(&mut self, index: usize, window: &Window, cx: &App) -> Rc<Laid> {
        if let Some(laid) = &self.items[index].laid {
            return laid.clone();
        }
        if self.folds.hides(self.items[index].src.start) {
            let laid = Rc::new(Laid::nothing());
            self.items[index].height = px(0.);
            self.items[index].laid = Some(laid.clone());
            return laid;
        }
        let document = self.document.read(cx);
        let tones = document.tones().filter(|_| self.mode == Mode::Source);
        let line = document.buffer.line_of(self.items[index].src.start);
        let setting = Setting {
            text: document.buffer.text(),
            markdown: &document.markdown,
            theme: cx.global::<Theme>(),
            column: self.column,
            wrap: self.wrap,
            open: self.open,
            notes: &self.notes,
            copied: self.copied,
            pictures: &self.pictures,
            reading: self.mode == Mode::Reading,
            embeds: &self.pictures.embeds,
            folder: None,
            dragged: match &self.drag {
                Some(Drag::Picture { src, width, .. }) => Some((src.start, *width)),
                _ => None,
            },
            tones: tones.as_ref().map(|t| t.get(line).unwrap_or(&NO_TONES)),
            window,
        };
        let item = &mut self.items[index];
        let laid = Rc::new(setting.lay(item));
        match laid.wide {
            Some(_) => {
                let block = laid.block(item.src.start);
                let (_, most) = self.asides.entry(block).or_default();
                *most = (*most).max(laid.over);
            }
            None => self.widest = self.widest.max(laid.width),
        }
        item.height = laid.height;
        item.laid = Some(laid.clone());
        laid
    }

    /// How far an item is scrolled sideways.
    fn aside_of(&self, laid: &Laid, start: usize) -> Pixels {
        match laid.wide {
            Some(_) => {
                let aside = self.asides.get(&laid.block(start));
                aside.map_or(px(0.), |(aside, most)| (*aside).min(*most))
            }
            None => px(0.),
        }
    }

    /// Where the cursor is drawn for a place, from the top left of its item.
    fn caret(&mut self, offset: usize, window: &Window, cx: &App) -> (Point<Pixels>, Pixels) {
        let index = self.item_of(offset);
        let start = self.items[index].src.start;
        self.lay(index, window, cx).caret(offset - start)
    }

    fn item_of(&self, offset: usize) -> usize {
        let body = &self.items[..self.items.len() - self.tail];
        let after = body.partition_point(|i| i.src.start <= offset);
        after.saturating_sub(1)
    }

    // ---- scrolling

    pub fn scroll_by(&mut self, by: Pixels, window: &Window, cx: &App) {
        self.into += by;
        self.scrolled = true;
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

    /// Scrolls no more than it takes to see the cursor, or in typewriter mode so that its
    /// line stays at one height.
    fn reveal(&mut self, window: &Window, cx: &App) {
        self.scrolled = true;
        let view = self.bounds.size.height;
        if view <= px(0.) {
            return;
        }
        let index = self.item_of(self.selection.head);
        let (at, tall) = self.caret(self.selection.head, window, cx);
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
        if cx.global::<Settings>().typewriter && !self.beside {
            (self.top, self.into) = (index, at.y + tall / 2. - view * 0.45);
        } else if y < margin {
            (self.top, self.into) = (index, at.y - margin);
        } else if y + tall > view - margin {
            (self.top, self.into) = (index, at.y + tall + margin - view);
        }
        let start = self.items[index].src.start;
        let laid = self.lay(index, window, cx);
        if let Some((area, _)) = laid.wide
            && let Some((aside, most)) = self.asides.get_mut(&laid.block(start))
        {
            let (low, high) = (at.x - area.right() + px(24.), at.x - area.left() - px(12.));
            let aimed = (*aside).clamp(low.max(px(0.)), high.max(low).max(px(0.)));
            *aside = aimed.min((*most).max(low));
        }
        if self.mode == Mode::Source && !self.wrap {
            let room = self.column - px(24.);
            self.aside = self
                .aside
                .clamp((at.x - room).max(px(0.)), at.x.max(px(0.)));
        }
        self.settle(window, cx);
    }

    /// How tall the page is in a view this wide, if that is less than this.
    pub fn tall(&mut self, wide: Pixels, most: Pixels, window: &Window, cx: &App) -> Pixels {
        self.sync(cx);
        self.column = self.fitting(wide);
        self.forget_layout();
        let mut tall = ABOVE * 2.;
        for index in 0..self.items.len() {
            if tall >= most {
                return most;
            }
            tall += self.lay(index, window, cx).height;
        }
        tall.min(most)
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
        let least = if self.digits > 0 {
            self.margin()
        } else {
            px(16.)
        };
        self.bounds.left() + (room / 2.).max(least) - self.aside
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
                let start = self.items[index].src.start;
                let x = at.x - self.left() + self.aside_of(&laid, start);
                return self.out_of_fold(start + laid.hit(point(x, y)), false);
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
        self.touched = true;
        let all = self.selection.range().len() == self.document.read(cx).buffer.len();
        if !all || self.selection.is_empty() {
            self.unfold_at(self.selection.head, cx);
        }
        self.suggest = None;
        self.show_tools(320, cx);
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

    /// Up or down by a row, or by a distance, keeping to the same x.
    fn go_vertically(
        &mut self,
        down: bool,
        by: Option<Pixels>,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let head = self.selection.head;
        let first = self.item_of(head);
        let (at, tall) = self.caret(head, window, cx);
        let goal = self.goal.unwrap_or(at.x);
        let mut index = first;
        let mut y = match (by, down) {
            (Some(by), true) => at.y + tall / 2. + by,
            (Some(by), false) => at.y + tall / 2. - by,
            (None, true) => at.y + tall + px(2.),
            (None, false) => at.y - px(2.),
        };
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
            if y >= laid.height {
                if index + 1 == self.items.len() {
                    break self.out_of_fold(self.items[index].src.end, false);
                }
                y -= laid.height;
                index += 1;
                continue;
            }
            let to = laid.hit(point(goal, y));
            let row = laid.caret(to).0.y;
            // The room above a block isn't a row of its own.
            if by.is_none() && (index == first && row == at.y || !laid.shows(to)) {
                y += if down { px(6.) } else { px(-6.) };
                continue;
            }
            break self.items[index].src.start + to;
        };
        self.go(to, extend, window, cx);
        self.goal = Some(goal);
    }

    /// The next place, one way or the other, that the cursor shows at.
    fn visible(&mut self, to: usize, forward: bool, window: &Window, cx: &App) -> usize {
        let to = self.out_of_fold(to, forward);
        if self.mode == Mode::Source {
            return to;
        }
        let mut at = to;
        loop {
            let index = self.item_of(at);
            let start = self.items[index].src.start;
            if self.lay(index, window, cx).shows(at - start) {
                return at;
            }
            let text = self.document.read(cx).buffer.text();
            let next = match forward {
                true => unicode::next(text, at),
                false => unicode::prev(text, at),
            };
            if next == at {
                return self.selection.head;
            }
            at = next;
        }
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
        self.edit_lines(changes, after, typed, Lines::Any, window, cx);
    }

    fn edit_lines(
        &mut self,
        changes: Vec<(Range<usize>, String)>,
        mut after: Selection,
        typed: bool,
        how: Lines,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.selection;
        let numbers = self.numbers_before(&changes, how, cx);
        let sizes = changes
            .iter()
            .map(|(range, new)| (range.clone(), new.len()));
        let sizes: Vec<_> = numbers.iter().flat_map(|_| sizes.clone()).collect();
        let version = self.document.read(cx).buffer.version();
        #[cfg(debug_assertions)]
        let started = std::time::Instant::now();
        self.document.update(cx, |document, cx| {
            document.edit(changes, before, after, typed);
            cx.notify();
        });
        self.sync(cx);
        #[cfg(debug_assertions)]
        if std::env::var_os("ANNIE_TIME").is_some() {
            eprintln!("edited in {:?}", started.elapsed());
        }
        let changed = self.document.read(cx).buffer.version() != version;
        if let Some(numbers) = numbers.filter(|_| changed) {
            after = self.renumber(numbers, &sizes, after, how, cx);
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

    /// Makes the cursor's list item part of the one above it, or the next after the one it
    /// is in, with everything in it. False if the cursor isn't in an item's first line.
    fn nest(&mut self, out: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let head = self.selection.head;
        let code = matches!(self.kind(head, cx), Some(Kind::Code { .. } | Kind::Html));
        let buffer = &self.document.read(cx).buffer;
        let number = buffer.line_of(head);
        let line = &buffer.text()[buffer.line(number)];
        let marks = md::marks(line);
        if code || marks.next.is_none() || !self.selection.is_empty() {
            return false;
        }
        let near = (0..number)
            .rev()
            .take(400)
            .map(|n| md::marks(&buffer.text()[buffer.line(n)]));
        let mut items = near.filter(|m| m.next.is_some());
        let to = match out {
            true => items.find(|m| m.last < marks.last).map(|m| m.last),
            false => items
                .find(|m| m.last <= marks.last)
                .map(|m| m.goes_on.len()),
        };
        let Some(to) = to.filter(|to| *to != marks.last) else {
            return true;
        };
        // A list that begins at another number can't come right after text.
        let digits = |text: &str| {
            let rest = &text[marks.last.min(text.len())..];
            rest.bytes().take_while(u8::is_ascii_digit).count()
        };
        let mut changes = Vec::new();
        for n in number..buffer.line_count() {
            let line = buffer.line(n);
            let text = &buffer.text()[line.clone()];
            let space = text.len() - text.trim_start_matches(' ').len();
            if n > number && (space <= marks.last || space == text.len()) {
                // The items that came after it are in it now.
                let next = md::marks(text);
                let len = digits(text);
                if out && len > 0 && next.next.is_some() && next.last == marks.last {
                    let at = line.start + marks.last;
                    changes.push((at..at + len, "1".to_owned()));
                }
                break;
            }
            // In a quote, the space is after its marks.
            let at = line.start + marks.last.min(text.len());
            match to > marks.last {
                true => {
                    let len = if n == number { digits(text) } else { 0 };
                    let one = if len > 0 { "1" } else { "" };
                    changes.push((at..at + len, " ".repeat(to - marks.last) + one));
                }
                false => changes.push((at - (marks.last - to)..at, String::new())),
            }
        }
        let after = carried(&changes, Selection::at(head));
        self.edit_lines(changes, after, false, Lines::Nested, window, cx);
        true
    }

    fn indent(&mut self, out: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.nest(out, window, cx) {
            return;
        }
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
            return self.replace(
                range,
                &" ".repeat(theme::tab() - column % theme::tab()),
                true,
                window,
                cx,
            );
        }
        let mut changes = Vec::new();
        for line in lines {
            let line = buffer.line(line);
            let text = &buffer.text()[line.clone()];
            if out {
                let spaces = text
                    .bytes()
                    .take(theme::tab())
                    .take_while(|b| *b == b' ')
                    .count();
                let tab = text.starts_with('\t') as usize;
                changes.push((line.start..line.start + spaces.max(tab), String::new()));
            } else if !text.is_empty() {
                let marks = md::marks(text);
                let rest = &text[marks.last..];
                let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
                let space = " ".repeat(theme::tab());
                match changes.is_empty() && digits > 0 && marks.next.is_some() {
                    // As above, a list in another begins at 1.
                    true => {
                        let new = format!("{space}{}1", &text[..marks.last]);
                        changes.push((line.start..line.start + marks.last + digits, new));
                    }
                    false => changes.push((line.start..line.start, space)),
                }
            }
        }
        let after = carried(&changes, self.selection);
        self.edit_lines(changes, after, false, Lines::Nested, window, cx);
    }

    /// The kind of the innermost block around a place.
    fn kind(&self, at: usize, cx: &App) -> Option<Kind> {
        let document = self.document.read(cx);
        document.markdown.leaf_at(at).map(|(_, b)| b.kind.clone())
    }

    fn newline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let range = self.selection.range();
        let kind = self.kind(range.start, cx);
        let buffer = &self.document.read(cx).buffer;
        let eol = buffer.eol;
        let line = buffer.line(buffer.line_of(range.start));
        let text = &buffer.text()[line.clone()];
        let at = range.start.min(line.end) - line.start;
        let raw = matches!(
            kind,
            Some(Kind::Code { .. } | Kind::Html | Kind::FrontMatter)
        );
        let marks = md::marks(text);
        if raw || at < marks.text || range.end > line.end {
            let before = &text[..at];
            let indent = &before[..before.len() - before.trim_start_matches([' ', '\t']).len()];
            let new = format!("{eol}{indent}");
            return self.replace(range, &new, false, window, cx);
        }
        // Enter in an item or a quote with nothing in it ends it.
        if marks.text > marks.last && text[marks.text..].trim().is_empty() {
            // An item in an item becomes the next one of the outer list.
            let number = buffer.line_of(line.start);
            let outer = (0..number).rev().take(200).find_map(|n| {
                let above = &buffer.text()[buffer.line(n)];
                let outer = md::marks(above);
                (outer.last < marks.last && outer.next.is_some()).then_some(outer.next)?
            });
            let (from, new) = match outer.filter(|_| marks.next.is_some()) {
                Some(next) => (line.start, next),
                // What comes next would still be in the last item without a line between.
                None if self.mode == Mode::Live && number > 0 => {
                    let before = buffer.line(number - 1);
                    let above = &buffer.text()[before.clone()];
                    let bare = !above.trim().is_empty() && md::marks(above).text == above.len();
                    match bare && marks.next.is_none() {
                        // The quote's own empty line is what is between.
                        true => (before.start, eol.to_owned()),
                        false if above.trim().is_empty() => {
                            (line.start + marks.last, String::new())
                        }
                        false => (line.start + marks.last, eol.to_owned()),
                    }
                }
                None => (line.start + marks.last, String::new()),
            };
            return self.replace(from..line.end, &new, false, window, cx);
        }
        let new = match &marks.next {
            Some(next) => format!("{eol}{next}"),
            // A line's end alone doesn't show on the page: what Enter starts there is a
            // new paragraph.
            None if self.mode == Mode::Live && !text[marks.text..].trim().is_empty() => {
                format!("{eol}{}{eol}{}", marks.goes_on.trim_end(), marks.goes_on)
            }
            None => format!("{eol}{}", marks.goes_on),
        };
        self.replace(range, &new, false, window, cx);
    }

    /// A new line in the same paragraph.
    fn line_break(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let range = self.selection.range();
        if self.mode == Mode::Live && self.in_table(cx) {
            return self.replace(range, "<br>", false, window, cx);
        }
        let text = matches!(self.kind(range.start, cx), Some(Kind::Paragraph));
        let buffer = &self.document.read(cx).buffer;
        let line = buffer.line(buffer.line_of(range.start));
        let marks = md::marks(&buffer.text()[line]);
        let sign = if text { "\\" } else { "" };
        let new = format!("{sign}{}{}", buffer.eol, marks.goes_on);
        self.replace(range, &new, false, window, cx);
    }

    /// Ticks a checkbox, or clears it: one whose brackets are given, or the cursor's.
    fn tick(
        &mut self,
        which: Option<(Range<usize>, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let document = self.document.read(cx);
        let which = which.or_else(|| document.markdown.task_at(self.selection.head));
        let Some((src, ticked)) = which else {
            return true;
        };
        // It is a change of its own: saved at once, unless there is more to save.
        let save = !document.buffer.is_dirty() && document.path.is_some();
        let new = if ticked { " " } else { "x" }.to_owned();
        let change = vec![(src.start + 1..src.start + 2, new)];
        self.edit(change, self.selection, false, window, cx);
        self.show_cursor = false;
        if save {
            window.dispatch_action(Box::new(Run(Command::Save)), cx);
        }
        true
    }

    /// What keys do on a page that is only read.
    fn read_on(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) -> bool {
        use Command::*;
        let page = self.page();
        let by = match command {
            Up | ScrollUp => -page::source_line() * 2.,
            Down | ScrollDown => page::source_line() * 2.,
            PageUp => -page,
            PageDown => page,
            Top | LineStart => {
                (self.top, self.into) = (0, -ABOVE);
                px(0.)
            }
            Bottom | LineEnd => {
                (self.top, self.into) = (self.items.len() - 1, px(0.));
                -self.bounds.size.height * 0.6
            }
            SelectAll => {
                let head = self.document.read(cx).buffer.len();
                self.selection = Selection { anchor: 0, head };
                px(0.)
            }
            Copy => {
                if !self.selection.is_empty() {
                    self.copy(false, window, cx);
                }
                return true;
            }
            // Nothing here changes the document.
            Undo | Redo | Cut | Paste | PastePlain | BulletList | NumberedList | TaskList
            | Quote | CodeBlock | Table | Picture | Rule | Contents | Callout | Footnote
            | Diagram | DeleteLine | Newline | LineBreak | Indent | Outdent | Backspace
            | Delete | BackspaceWord | DeleteWord | Tick | Bold | Italic | Code | Strike | Link
            | Paragraph | Heading1 | Heading2 | Heading3 | Heading4 | Heading5 | Heading6
            | JumpNote => return true,
            _ => return false,
        };
        self.scroll_by(by, window, cx);
        cx.notify();
        true
    }

    /// Puts marks around the selection, or the word the cursor is in, or takes them away.
    fn surround(&mut self, mark: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.unmark(mark, window, cx) {
            return;
        }
        let text = self.document.read(cx).buffer.text();
        let mut range = self.selection.range();
        if range.is_empty() {
            let word = self.unit(Unit::Word, range.start, cx);
            if text[word.clone()].contains(char::is_alphanumeric) {
                range = word;
            }
        }
        let chosen = &text[range.clone()];
        let start = range.start + chosen.len() - chosen.trim_start().len();
        let range = start..start + chosen.trim().len();
        let chosen = &text[range.clone()];
        let sign = mark.as_bytes()[0] as char;
        // Three stars are bold and italic at once, so how many there are matters.
        let has = |count: usize| match mark {
            "*" => count % 2 == 1,
            _ => count >= mark.len(),
        };
        let count = |s: &str, end: bool| match end {
            true => s.len() - s.trim_end_matches(sign).len(),
            false => s.len() - s.trim_start_matches(sign).len(),
        };
        let outside =
            has(count(&text[..range.start], true)) && has(count(&text[range.end..], false));
        let inside =
            chosen.len() > mark.len() * 2 && has(count(chosen, false)) && has(count(chosen, true));
        let len = mark.len();
        // At the end of what it marks, it means to go on without.
        if outside && self.selection.is_empty() && self.selection.head == range.end {
            let after = range.end + len;
            return self.select(Selection::at(after), window, cx);
        }
        let (changes, from, to) = if outside {
            let before = range.start - len..range.start;
            let after = range.end..range.end + len;
            let changes = vec![(before, String::new()), (after, String::new())];
            (changes, range.start - len, range.end - len)
        } else if inside {
            let before = range.start..range.start + len;
            let after = range.end - len..range.end;
            let changes = vec![(before, String::new()), (after, String::new())];
            (changes, range.start, range.end - len * 2)
        } else if range.is_empty() {
            let at = range.start;
            (vec![(at..at, mark.repeat(2))], at + len, at + len)
        } else {
            let before = (range.start..range.start, mark.to_owned());
            let after = (range.end..range.end, mark.to_owned());
            (vec![before, after], range.start + len, range.end + len)
        };
        let after = match self.selection.is_empty() && from != to {
            // The cursor stays in its word.
            true => Selection::at(
                (self.selection.head + from)
                    .saturating_sub(range.start)
                    .clamp(from, to),
            ),
            false => Selection {
                anchor: from,
                head: to,
            },
        };
        self.edit(changes, after, false, window, cx);
    }

    /// Makes the selection a link, with the cursor where what is missing goes.
    fn link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut range = self.selection.range();
        let chosen = &self.document.read(cx).buffer.text()[range.clone()];
        range.start += chosen.len() - chosen.trim_start().len();
        let chosen = chosen.trim();
        range.end = range.start + chosen.len();
        let (new, at) = match chosen.contains("://") && !chosen.contains(char::is_whitespace) {
            true => (format!("[]({chosen})"), 1),
            false => (format!("[{chosen}]()"), chosen.len() + 3),
        };
        let at = if range.is_empty() { 1 } else { at };
        let after = Selection::at(range.start + at);
        self.edit(vec![(range, new)], after, false, window, cx);
    }

    /// Makes the selected lines headings, or plain again if that is what they are.
    fn heading(&mut self, level: usize, window: &mut Window, cx: &mut Context<Self>) {
        let on = self.here(cx).on;
        if on.contains(&Command::CodeBlock) {
            // `#` begins a comment in there. Plain text again is what it can be.
            if level == 0 {
                self.fence(window, cx);
            }
            return;
        }
        let buffer = &self.document.read(cx).buffer;
        let mut changes: Vec<(Range<usize>, String)> = Vec::new();
        for line in self.lines(cx) {
            let line = buffer.line(line);
            let text = &buffer.text()[line.clone()];
            let from = md::marks(text).text;
            // A plain item or a quote gives up its mark to be a plain paragraph.
            if level == 0 && !text[from..].starts_with('#') {
                changes.push((line.start..line.start + from, String::new()));
                continue;
            }
            let signs = text[from..].bytes().take_while(|b| *b == b'#').count();
            let space = text[from + signs..].starts_with(' ') as usize;
            let old = if signs > 0 && space > 0 { signs + 1 } else { 0 };
            let new = match level == 0 || old == level + 1 {
                true => String::new(),
                false => "#".repeat(level) + " ",
            };
            let start = line.start + from;
            changes.push((start..start + old, new));
        }
        let after = carried(&changes, self.selection);
        self.edit(changes, after, false, window, cx);
    }

    /// The item under a point in the window, and the point from its top left.
    fn under(&self, at: Point<Pixels>) -> Option<(usize, Rc<Laid>, Point<Pixels>)> {
        let mut y = at.y - self.bounds.top() + self.into;
        for (index, item) in self.items.iter().enumerate().skip(self.top) {
            let laid = item.laid.as_ref()?;
            if y < laid.height {
                let x = at.x - self.left() + self.aside_of(laid, item.src.start);
                return Some((index, laid.clone(), point(x, y)));
            }
            y -= laid.height;
        }
        None
    }

    /// Whether a click here follows a link or works something, and doesn't move the cursor.
    fn works_at(&self, at: Point<Pixels>, follow: bool) -> bool {
        self.folds.sign_at(at).is_some()
            || self.under(at).is_some_and(|(_, laid, at)| {
                laid.hot_at(at).is_some() || follow && laid.link_at(at).is_some()
            })
    }

    fn work(
        &mut self,
        at: Point<Pixels>,
        follow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((index, laid, at)) = self.under(at) else {
            return false;
        };
        let start = self.items[index].src.start;
        if let Some(url) = laid.link_at(at).filter(|_| follow) {
            let url = url.to_owned();
            self.follow(&url, window, cx);
            return true;
        }
        match laid.hot_at(at) {
            Some(Hot::Check { src, ticked }) => {
                let src = start + src.start..start + src.end;
                self.tick(Some((src, *ticked)), window, cx)
            }
            Some(Hot::FrontMatter) => {
                self.front = !self.front;
                self.rebuild(cx);
                self.settle(window, cx);
                cx.notify();
                true
            }
            Some(Hot::Flip { src, on }) => {
                let src = start + src.start..start + src.end;
                self.flip(src, *on, window, cx);
                true
            }
            Some(Hot::AddField) => {
                self.add_field(window, cx);
                true
            }
            Some(Hot::Copy) => {
                self.copy_code(start, cx);
                true
            }
            Some(Hot::Link(url)) => {
                self.follow(url, window, cx);
                true
            }
            Some(Hot::Back(label)) => {
                if let Some((_, at)) = self.notes.get(label) {
                    self.jump(*at, window, cx);
                }
                true
            }
            None => false,
        }
    }

    /// Goes where a link leads.
    pub fn follow(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        let web = ["http://", "https://", "mailto:"];
        if web.iter().any(|w| url.starts_with(w)) {
            return cx.open_url(url);
        }
        if url.starts_with(['#', '[']) {
            cx.emit(Event::Leapt(self.selection, self.scrolled_to()));
        }
        if let Some(heading) = url.strip_prefix('#') {
            self.go_to_heading(heading, window, cx)
        } else if let Some(label) = url.strip_prefix("[^") {
            self.go_to_note(label.trim_end_matches(']'), window, cx)
        } else {
            cx.emit(Event::Follow(url.to_owned()))
        }
    }

    /// Copies the code block whose first line is here.
    fn copy_code(&mut self, start: usize, cx: &mut Context<Self>) {
        let document = self.document.read(cx);
        let text = document.buffer.text();
        let line = document.buffer.line(document.buffer.line_of(start));
        let Some((base, block)) = document.markdown.leaf_at(line.end) else {
            return;
        };
        let lines = block
            .code()
            .iter()
            .map(|l| " ".repeat(l.pad) + &text[base + l.src.start..base + l.src.end]);
        let code = lines.collect::<Vec<_>>().join("\n");
        cx.write_to_clipboard(ClipboardItem::new_string(code));
        self.line_copied = None;
        self.show_copied(Some(start), cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1400))
                .await;
            let _ = this.update(cx, |this, cx| this.show_copied(None, cx));
        })
        .detach();
    }

    fn show_copied(&mut self, at: Option<usize>, cx: &mut Context<Self>) {
        for at in [self.copied, at].into_iter().flatten() {
            let index = self.item_of(at);
            self.items[index].laid = None;
        }
        self.copied = at;
        cx.notify();
    }

    /// Goes to a footnote's text.
    fn go_to_note(&mut self, label: &str, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.document.read(cx);
        let text = document.buffer.text();
        let Some((base, note)) = document.markdown.note(text, label) else {
            return;
        };
        let (at, end) = (base + note.src.start, base + note.src.end);
        if self.mode != Mode::Reading {
            let marks = text[at..].find(':').map_or(0, |i| i + 1);
            let to = (at + marks + text[at + marks..].starts_with(' ') as usize).min(end);
            return self.jump(to, window, cx);
        }
        let first = self.items.len() - self.tail;
        let note = self.items[first..]
            .iter()
            .position(|i| i.leaf.is_some() && i.src.end >= at && i.src.start <= end);
        self.top = first + note.unwrap_or(0);
        self.into = -self.bounds.size.height * 0.4;
        self.settle(window, cx);
        cx.notify();
    }

    /// From a footnote's mark to its text, or from its text to its first mark.
    fn jump_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let head = self.selection.head;
        let document = self.document.read(cx);
        let text = document.buffer.text();
        let line = document.buffer.line(document.buffer.line_of(head));
        let mark = text[line.clone()].match_indices("[^").find_map(|(i, _)| {
            let at = line.start + i;
            let end = at + text[at..line.end].find(']')?;
            let defines = text[end + 1..].starts_with(':');
            ((at..=end + 1).contains(&head) && !defines).then(|| md::fold(&text[at + 2..end]))
        });
        if let Some(label) = mark {
            return self.go_to_note(&label, window, cx);
        }
        let back = self.notes.iter().find_map(|(label, (_, used))| {
            let (base, note) = document.markdown.note(text, label)?;
            (base + note.src.start..=base + note.src.end)
                .contains(&head)
                .then_some(*used)
        });
        if let Some(at) = back {
            self.jump(at, window, cx);
        }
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
        crate::clip::own(&text);
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        if cut {
            self.replace(range, "", false, window, cx);
        }
    }

    pub fn paste(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(cell) = self.for_cell(text, cx) {
            return self.replace(self.selection.range(), &cell, false, window, cx);
        }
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
        (self.bounds.size.height - page::source_line() * 2.).max(page::source_line())
    }

    /// Does what an editor does. False for a command that isn't its own.
    pub fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) -> bool {
        use Command::*;
        self.sync(cx);
        let modes = [Live, Preview, Source, Reading, NextMode];
        if modes.contains(&command) {
            // A preview's way of showing things is that of the view it is beside.
            if self.beside {
                return false;
            }
            match command {
                Live => self.set_mode(Mode::Live, window, cx),
                Preview => self.show_preview(window, cx),
                Source => self.set_mode(Mode::Source, window, cx),
                Reading => self.set_mode(Mode::Reading, window, cx),
                _ => self.next_mode(window, cx),
            }
            return true;
        }
        match command {
            Fold => {
                self.fold_here(window, cx);
                return true;
            }
            FoldAll => {
                self.fold_all(window, cx);
                return true;
            }
            Statistics => {
                self.tally.open = !self.tally.open;
                cx.notify();
                return true;
            }
            _ => {}
        }
        if self.mode == Mode::Reading {
            return self.read_on(command, window, cx);
        }
        if self.run_suggest(command, window, cx) {
            return true;
        }
        if self.has_vim(cx) && self.vim_run(command, window, cx) {
            return true;
        }
        self.run_plainly(command, window, cx)
    }

    fn run_plainly(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use Command::*;
        let suggested = self.suggest.is_some();
        let Selection { head, .. } = self.selection;
        let range = self.selection.range();
        let document = self.document.clone();
        let text = |cx: &App, f: &dyn Fn(&str) -> usize| f(document.read(cx).buffer.text());
        match command {
            Left if !range.is_empty() => self.go(range.start, false, window, cx),
            Right if !range.is_empty() => self.go(range.end, false, window, cx),
            Left | SelectLeft => {
                let to = text(cx, &|t| unicode::prev(t, head));
                let to = self.visible(to, false, window, cx);
                self.go(to, command == SelectLeft, window, cx)
            }
            Right | SelectRight => {
                let to = text(cx, &|t| unicode::next(t, head));
                let to = self.visible(to, true, window, cx);
                self.go(to, command == SelectRight, window, cx)
            }
            WordLeft | SelectWordLeft => {
                let to = text(cx, &|t| unicode::word_start(t, head));
                let to = self.visible(to, false, window, cx);
                self.go(to, command == SelectWordLeft, window, cx)
            }
            WordRight | SelectWordRight => {
                let to = text(cx, &|t| unicode::word_end(t, head));
                let to = self.visible(to, true, window, cx);
                self.go(to, command == SelectWordRight, window, cx)
            }
            Up | SelectUp => self.go_vertically(false, None, command == SelectUp, window, cx),
            Down | SelectDown => self.go_vertically(true, None, command == SelectDown, window, cx),
            HalfUp | HalfDown => {
                let half = self.page() / 2.;
                let down = command == HalfDown;
                self.scroll_by(if down { half } else { -half }, window, cx);
                self.go_vertically(down, Some(half), false, window, cx)
            }
            PageUp | SelectPageUp => {
                let page = self.page();
                self.scroll_by(-page, window, cx);
                self.go_vertically(false, Some(page), command == SelectPageUp, window, cx)
            }
            PageDown | SelectPageDown => {
                let page = self.page();
                self.scroll_by(page, window, cx);
                self.go_vertically(true, Some(page), command == SelectPageDown, window, cx)
            }
            LineStart | SelectLineStart => {
                let index = self.item_of(head);
                let item = self.items[index].src.start;
                let start = item + self.lay(index, window, cx).row_start(head - item);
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
                let item = self.items[index].src.start;
                let to = item + self.lay(index, window, cx).row_end(head - item);
                self.go(to, command == SelectLineEnd, window, cx)
            }
            Top | SelectTop => self.go(0, command == SelectTop, window, cx),
            Bottom | SelectBottom => {
                let to = self.out_of_fold(text(cx, &|t| t.len()), false);
                self.go(to, command == SelectBottom, window, cx)
            }
            ScrollUp | ScrollDown => {
                let by = if command == ScrollUp {
                    -page::source_line()
                } else {
                    page::source_line()
                };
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
                        Undo => document.undo(),
                        _ => document.redo(),
                    }
                });
                self.sync(cx);
                if let Some(to) = to {
                    self.select(to, window, cx);
                }
            }
            Cut | Copy => self.copy(command == Cut, window, cx),
            Paste if self.paste_files(window, cx) => {}
            Paste => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text())
                    && !self.paste_address(&text, window, cx)
                    && !self.paste_page(&text, window, cx)
                {
                    self.paste(&text, window, cx);
                }
            }
            PastePlain => {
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
            Backspace | Delete | BackspaceWord | DeleteWord
                if self.keep_grid(command, window, cx) => {}
            Backspace | Delete | BackspaceWord | DeleteWord => {
                let range = match command {
                    _ if !range.is_empty() => range,
                    Backspace if let Some(pair) = self.empty_pair(cx) => pair,
                    Backspace => text(cx, &|t| unicode::prev(t, head))..head,
                    Delete => head..text(cx, &|t| unicode::next(t, head)),
                    BackspaceWord => text(cx, &|t| unicode::word_start(t, head))..head,
                    _ => head..text(cx, &|t| unicode::word_end(t, head)),
                };
                self.replace(range, "", command == Backspace, window, cx);
                if suggested {
                    self.suggest(cx);
                }
            }
            Newline if self.cell_below(window, cx) => {}
            Newline => self.newline(window, cx),
            LineBreak => self.line_break(window, cx),
            Tick => return self.tick(None, window, cx),
            JumpNote => self.jump_note(window, cx),
            Indent | Outdent if self.next_cell(command == Outdent, window, cx) => {}
            FrontMatter => self.front_matter(window, cx),
            NextProblem | PreviousProblem => self.next_problem(command == NextProblem, window, cx),
            Indent | Outdent if self.next_field(command == Outdent, window, cx) => {}
            Indent | Outdent => self.indent(command == Outdent, window, cx),
            Bold => self.surround("**", window, cx),
            Italic => self.surround("*", window, cx),
            Code => self.surround("`", window, cx),
            Strike => self.surround("~~", window, cx),
            BulletList | NumberedList | TaskList | Quote => self.mark_lines(command, window, cx),
            CodeBlock => self.fence(window, cx),
            Table => {
                let table = "| §    |     |     |\n| --- | --- | --- |\n|     |     |     |\n|     |     |     |";
                self.insert_block(table, window, cx)
            }
            RowAbove | RowBelow | MoveRowUp | MoveRowDown | RemoveRow | ColumnLeft
            | ColumnRight | MoveColumnLeft | MoveColumnRight | RemoveColumn | AlignLeft
            | AlignCenter | AlignRight | TidyTable => self.change_grid(command, window, cx),
            Rule => self.insert_block("---\n\n§", window, cx),
            Contents => self.contents(window, cx),
            Callout => self.insert_block("> [!NOTE]\n> §", window, cx),
            Footnote => self.footnote(window, cx),
            Diagram => {
                self.insert_block(
                    "```mermaid\nflowchart LR\n    A[§] --> B[End]\n```",
                    window,
                    cx,
                );
            }
            Picture => self.ask_picture(window, cx),
            Link => self.link(window, cx),
            Paragraph => self.heading(0, window, cx),
            Heading1 => self.heading(1, window, cx),
            Heading2 => self.heading(2, window, cx),
            Heading3 => self.heading(3, window, cx),
            Heading4 => self.heading(4, window, cx),
            Heading5 => self.heading(5, window, cx),
            Heading6 => self.heading(6, window, cx),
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
        if let Some(line) = self.folds.sign_at(event.position) {
            return self.toggle_fold(line, window, cx);
        }
        if self.work(
            event.position,
            self.follows(&event.modifiers, cx),
            window,
            cx,
        ) {
            return;
        }
        if self.press_picture(event, cx) {
            return;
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

    fn ask_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.sync(cx);
        window.focus(&self.focus, cx);
        let link = self.under(at);
        let link = link.and_then(|(_, laid, at)| Some(laid.link_at(at)?.to_owned()));
        let to = self.hit(at, window, cx);
        let range = self.selection.range();
        if self.mode != Mode::Reading && !(range.start..=range.end).contains(&to) {
            self.go(to, false, window, cx);
        }
        self.tooling = None;
        cx.emit(Event::Menu(at, link, self.mode == Mode::Reading));
    }

    /// Whether a click follows a link: on a page that is read, or with Ctrl.
    fn follows(&self, modifiers: &Modifiers, cx: &App) -> bool {
        self.mode == Mode::Reading || modifiers.secondary(cx)
    }

    /// The pointer is here now.
    fn point_at(&mut self, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let line = at.and_then(|at| Some(self.items[self.under(at)?.0].src.start));
        self.point_at_line(line, cx);
        let found = at.filter(|_| self.drag.is_none()).and_then(|at| {
            let (_, laid, at) = self.under(at)?;
            Some((laid.link_at(at)?.to_owned(), at, laid))
        });
        // What is wrong there, if it is no link.
        let found = found.or_else(|| {
            let (index, laid, at) = self.under(at.filter(|_| self.drag.is_none())?)?;
            let offset = self.items[index].src.start + laid.offset_at(at)?;
            let problems = &self.document.read(cx).problems;
            let problem = problems.iter().find(|p| p.src.contains(&offset))?;
            Some((format!("!{}", problem.said), at, laid))
        });
        let url = found.as_ref().map(|(url, ..)| url.clone());
        if url == self.over {
            return;
        }
        if self.over.is_some() && self.resting.take().is_none() {
            cx.emit(Event::Rested(None));
        }
        self.over = url.clone();
        let (Some(url), Some(window_at)) = (url, at) else {
            self.resting = None;
            return;
        };
        let around = found.and_then(|(_, at, laid)| {
            let mut area = laid.link_box(at)?;
            area.origin += window_at - at;
            Some(area)
        });
        let around = around.unwrap_or(Bounds::new(window_at, size(px(1.), px(12.))));
        self.resting = Some(cx.spawn(async move |this, cx| {
            let pause = Duration::from_millis(480);
            cx.background_executor().timer(pause).await;
            let _ = this.update(cx, |this, cx| {
                this.resting = None;
                cx.emit(Event::Rested(Some((url, around))));
            });
        }));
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
            Some(Drag::Map { .. }) => {}
            Some(Drag::Picture {
                src, from, both, ..
            }) => self.size_picture(src, (from, both), to.x, window, cx),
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
                self.scrolled = true;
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

    /// What focus mode doesn't dim: the paragraph the cursor is in, or all that the
    /// selection touches.
    fn lit(&self, cx: &App) -> Range<usize> {
        let document = self.document.read(cx);
        let range = self.selection.range();
        let block = document.markdown.leaf_at(range.end);
        match block.filter(|_| document.language().is_none()) {
            Some((base, block)) => {
                let (start, end) = (base + block.src.start, base + block.src.end);
                start.min(range.start)..end.max(range.end)
            }
            None => range,
        }
    }

    /// The numbers of the lines in view, and where they go.
    fn numbers(
        &self,
        items: &[Placed],
        window: &Window,
        cx: &App,
    ) -> Vec<(Point<Pixels>, Pixels, gpui::ShapedLine)> {
        if self.digits == 0 {
            return Vec::new();
        }
        let theme = cx.global::<Theme>();
        let buffer = &self.document.read(cx).buffer;
        let here = buffer.line_of(self.selection.head);
        let first = items.first().map_or(0, |i| buffer.line_of(i.src.start));
        let right = self.left() + self.aside - px(27.);
        let lines = (first..).zip(items).filter(|(_, i)| i.laid.height > px(0.));
        let lines = lines.map(|(n, item)| {
            let look = crate::text::Look {
                font: theme::mono(),
                size: theme::px(12.),
                color: match n == here {
                    true => theme.text.opacity(0.8),
                    false => theme.muted.opacity(0.6),
                },
                back: None,
                underline: None,
                strike: false,
                raise: px(0.),
            };
            let shaped = crate::text::shape((n + 1).to_string().into(), &look, window);
            let (at, tall) = item.laid.caret(0);
            (point(right - shaped.width(), item.y + at.y), tall, shaped)
        });
        lines.collect()
    }

    // ---- UTF-16, which input methods count in

    /// How far down the scroll bar the matches and the bookmarks are; true for a match.
    fn along(&self, marks: &[usize]) -> Vec<(Pixels, bool)> {
        // So many would only be a line.
        let hits = if self.hits.len() < 5000 {
            &self.hits[..]
        } else {
            &[]
        };
        let mut places: Vec<(usize, bool)> = hits.iter().map(|h| (h.start, true)).collect();
        places.extend(marks.iter().map(|at| (*at, false)));
        if places.is_empty() || self.bar().is_none() {
            return Vec::new();
        }
        places.sort_unstable();
        let (all, _) = self.extent();
        let scale = self.bounds.size.height / all;
        let mut out: Vec<(Pixels, bool)> = Vec::new();
        let mut items = self.items.iter();
        let mut item = items.next();
        let mut y = ABOVE;
        for (place, hit) in places {
            while let Some(i) = item.filter(|i| i.src.end < place) {
                y += i.height;
                item = items.next();
            }
            let at = (y * scale).round();
            if out.last() != Some(&(at, hit)) {
                out.push((at, hit));
            }
        }
        out
    }

    // ---- the map

    /// The document, very small, with the part that is in view.
    fn map(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = cx.entity();
        let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, cx: &mut App| {
            window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                editor.read(cx).paint_map(bounds, window, cx)
            });
            let pressed = editor.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase.bubble()
                    && event.button == MouseButton::Left
                    && bounds.contains(&event.position)
                {
                    cx.stop_propagation();
                    pressed.update(cx, |editor, cx| {
                        let (y, view) = (event.position.y, editor.bounds.size.height);
                        let above = editor.map_above(bounds.size.height);
                        let shown = editor.extent().1 * MAP - above;
                        // What is in view can be dragged. Elsewhere it goes there first.
                        let on = y - bounds.top() - shown;
                        if on < px(0.) || on > view * MAP {
                            let to = (y - bounds.top() + above) / MAP;
                            editor.go_down_to(to - view / 2., window, cx);
                        }
                        editor.drag = Some(Drag::Map { last: y });
                        cx.notify();
                    });
                }
            });
            let moved = editor.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                let dragged = matches!(moved.read(cx).drag, Some(Drag::Map { .. }));
                if !dragged || !phase.capture() {
                    return;
                }
                moved.update(cx, |editor, cx| {
                    let Some(Drag::Map { last }) = editor.drag else {
                        return;
                    };
                    let (all, above) = editor.extent();
                    let view = editor.bounds.size.height;
                    let room = (all * MAP).min(bounds.size.height) - view * MAP;
                    let by = (event.position.y - last) / room.max(px(1.));
                    editor.drag = Some(Drag::Map {
                        last: event.position.y,
                    });
                    editor.go_down_to(above + (all - view) * by, window, cx);
                    cx.notify();
                });
            });
        };
        let canvas = gpui::canvas(|_, _, _| (), paint).size_full();
        div().flex_none().w(px(78.)).h_full().child(canvas)
    }

    /// How much of the map is above what fits beside the page.
    fn map_above(&self, room: Pixels) -> Pixels {
        let (all, above) = self.extent();
        let more = (all * MAP - room).max(px(0.));
        let left = (all - self.bounds.size.height).max(px(1.));
        more * (above / left).clamp(0., 1.)
    }

    /// Scrolls to a place as far down the page as this.
    fn go_down_to(&mut self, to: Pixels, window: &Window, cx: &App) {
        let mut left = to - ABOVE;
        self.top = self.items.len() - 1;
        for (index, item) in self.items.iter().enumerate() {
            if left < item.height {
                self.top = index;
                break;
            }
            left -= item.height;
        }
        self.into = left;
        self.scrolled = true;
        self.settle(window, cx);
    }

    fn paint_map(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
        let theme = cx.global::<Theme>();
        let text = self.document.read(cx).buffer.text();
        let above = self.map_above(bounds.size.height);
        let (left, wide) = (bounds.left() + px(8.), bounds.size.width - px(20.));
        let row = (page::source_line() * MAP).max(px(1.));
        let letters = f32::from(self.column) / f32::from(theme::px(7.6));
        let view = Bounds::new(
            point(
                bounds.left() + px(2.),
                bounds.top() + self.extent().1 * MAP - above,
            ),
            size(bounds.size.width - px(8.), self.bounds.size.height * MAP),
        );
        window.paint_quad(fill(view, theme.text.opacity(0.07)).corner_radii(px(4.)));
        let mut y = bounds.top() + ABOVE * MAP - above;
        let mut free = bounds.top() - px(1000.);
        for item in &self.items {
            let height = item.height * MAP;
            if y + height < bounds.top() {
                y += height;
                continue;
            }
            if y > bounds.bottom() {
                break;
            }
            let sort = item.sort(text);
            let from = y;
            y += height;
            // Of what would be painted in the same place only the first is.
            if sort == page::Sort::Nothing || from < free {
                continue;
            }
            let src = &text[item.src.clone()];
            let indent = src.len() - src.trim_start_matches([' ', '\t']).len();
            let share = |letters_in: f32| (letters_in / letters).min(1.);
            let x = left + wide * share(indent.min(40) as f32);
            let bar = |y: Pixels, share: f32, tall: Pixels| {
                Bounds::new(point(x, y), size((wide * share).min(left + wide - x), tall))
            };
            match sort {
                page::Sort::Picture => {
                    let area = bar(from, 1., (height - px(1.)).max(px(1.)));
                    window.paint_quad(fill(area, theme.blue.opacity(0.3)).corner_radii(px(1.)));
                }
                page::Sort::Heading => {
                    let area = bar(from, share(src.len() as f32 * 1.5), (row * 0.8).max(px(1.)));
                    window.paint_quad(fill(area, theme.text.opacity(0.75)));
                }
                sort => {
                    let color = match sort {
                        page::Sort::Code => theme.green.opacity(0.5),
                        _ => theme.text.opacity(0.24),
                    };
                    let rows = (height / row).floor().max(1.);
                    let mut left_over = src.len() as f32;
                    for i in 0..(rows as usize).min(400) {
                        let here = share(left_over).max(0.04);
                        let area = bar(from + row * i as f32, here, (row * 0.55).max(px(1.)));
                        window.paint_quad(fill(area, color));
                        left_over -= letters;
                        if left_over <= 0. {
                            break;
                        }
                    }
                }
            }
            free = from + px(1.);
        }
    }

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
    /// Whether a place is in something drawn, where a cursor means nothing.
    fn blind_at(&self, offset: usize) -> bool {
        let item = &self.items[self.item_of(offset)];
        item.laid.as_ref().is_some_and(|laid| laid.blind)
    }

    fn window_position(&self, offset: usize) -> Option<Bounds<Pixels>> {
        let index = self.item_of(offset);
        let mut y = self.bounds.top() - self.into;
        if index < self.top {
            return None;
        }
        for item in &self.items[self.top..index] {
            y += item.laid.as_ref()?.height;
        }
        let item = &self.items[index];
        let laid = item.laid.as_ref()?;
        let (at, tall) = laid.caret(offset - item.src.start);
        let aside = self.aside_of(laid, item.src.start);
        Some(Bounds::new(
            point(self.left() + at.x - aside, y + at.y),
            size(px(2.), tall),
        ))
    }
}

/// A selection of the same letters after some changes, which are in order.
fn carried(changes: &[(Range<usize>, String)], selection: Selection) -> Selection {
    let carry = |offset: usize| {
        let mut to = offset;
        for (range, new) in changes.iter().filter(|(range, _)| range.start <= offset) {
            to = to - (range.end.min(offset) - range.start) + new.len();
        }
        to
    };
    Selection {
        anchor: carry(selection.anchor),
        head: carry(selection.head),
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
        if self.mode == Mode::Reading {
            return;
        }
        if self.is_vim_on(cx) {
            return self.vim_type(new, window, cx);
        }
        if range.is_none() && self.marked.is_none() && self.type_pair(new, window, cx) {
            return self.suggest(cx);
        }
        let range = range
            .map(|range| self.range_from_utf16(&range, cx))
            .or(self.marked.take())
            .unwrap_or(self.selection.range());
        self.replace(range, new, true, window, cx);
        self.vim_note(new);
        self.smarten(new, window, cx);
        if new != ":" || !self.name_emoji(window, cx) {
            self.suggest(cx);
        }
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
        if self.mode == Mode::Reading || self.is_vim_on(cx) {
            return;
        }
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.is_vim_on(cx) {
            self.vim_meet(cx);
        }
        self.speak(div().id("editor"), window, cx)
            .size_full()
            .key_context(match self.mode {
                Mode::Reading => say!("Reading"),
                _ if self.is_vim_on(cx) => say!("Editing Normal"),
                _ => say!("Editing"),
            })
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, Run(command): &Run, window, cx| {
                if !this.run(*command, window, cx) {
                    cx.propagate();
                }
            }))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let leaves = event.keystroke.key == "[" && event.keystroke.modifiers.control;
                if event.keystroke.key != "escape" && !(leaves && this.has_vim(cx)) {
                    return;
                }
                let card = std::mem::take(&mut this.tally.open);
                let vim = this.vim_escape(window, cx);
                if this.no_suggest(cx) || this.tools || card || vim {
                    this.tools = false;
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.ask_menu(event.position, window, cx);
                }),
            )
            .can_drop(|dropped, _, _| {
                let paths = dropped.downcast_ref::<ExternalPaths>();
                paths.is_some_and(|p| p.paths().iter().all(|p| crate::files::is_picture(p)))
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.sync(cx);
                let at = this.hit(window.mouse_position(), window, cx);
                this.go(at, false, window, cx);
                let paths = paths.paths().iter().cloned();
                this.take(paths.map(media::Taken::File).collect(), window, cx);
            }))
            .relative()
            .flex()
            .child(div().flex_1().min_w_0().h_full().child(Page {
                editor: cx.entity(),
            }))
            .when(self.mapped && cx.global::<Settings>().map, |d| {
                d.child(self.map(cx))
            })
            .when_some(self.preview.clone(), |d, preview| {
                let line = cx.global::<Theme>().line;
                d.child(div().w(px(1.)).h_full().bg(line))
                    .child(div().flex_1().min_w_0().h_full().child(preview))
            })
            .children(self.corner(cx))
            .children(self.vim_bar(cx))
    }
}

/// The part of the editor that lays out and paints what is in view.
struct Page {
    editor: Entity<Editor>,
}

struct Placed {
    laid: Rc<Laid>,
    src: Range<usize>,
    y: Pixels,
    aside: Pixels,
}

struct Painted {
    items: Vec<Placed>,
    /// In focus mode, the stretch that isn't dimmed.
    lit: Option<Range<usize>>,
    /// What stands over the page beside the cursor.
    over: Option<gpui::AnyElement>,
    hitbox: Hitbox,
}

/// A wavy line under something.
fn wave(area: Bounds<Pixels>, color: gpui::Hsla, window: &mut Window) {
    let (step, tall) = (theme::px(3.), theme::px(1.3));
    let y = area.bottom() - theme::px(2.6);
    let mut path = PathBuilder::stroke(theme::px(1.1));
    let mut x = area.left();
    path.move_to(point(x, y));
    let mut up = true;
    while x < area.right() {
        let to = (x + step).min(area.right());
        let bow = if up { -tall } else { tall };
        path.curve_to(point(to, y), point((x + to) / 2., y + bow * 2.));
        (x, up) = (to, !up);
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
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
        let (items, mut over, lit) = self.editor.update(cx, |editor, cx| {
            editor.sync(cx);
            editor.document.update(cx, |d, cx| d.look_over(false, cx));
            let settings = cx.global::<Settings>();
            let numbers = settings.line_numbers && editor.mode == Mode::Source;
            editor.digits = match numbers {
                true => editor.items.len().to_string().len().max(2),
                false => 0,
            };
            let lit = (settings.focus && !editor.beside && editor.mode != Mode::Reading)
                .then(|| editor.lit(cx));
            let column = editor.fitting(bounds.size.width);
            let resized = editor.bounds.size != bounds.size;
            editor.bounds = bounds;
            if column != editor.column {
                editor.column = column;
                editor.forget_layout();
            }
            editor.open_here();
            let path = editor.document.read(cx).path.as_deref();
            let folder = path.and_then(std::path::Path::parent).map(Into::into);
            if folder != editor.pictures.folder {
                editor.pictures = Pictures::default();
                editor.pictures.folder = folder;
            }
            if editor.pictures.read(window, cx) {
                editor.forget_layout();
            }
            if resized {
                editor.settle(window, cx);
            }
            if let Some(top) = editor.start.take() {
                editor.scroll_to(top, window, cx);
                editor.scrolled = true;
                editor.show_cursor = false;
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
            if std::mem::take(&mut editor.scrolled) {
                let to = editor.scrolled_to();
                if editor.beside {
                    cx.emit(Event::Scrolled(to));
                } else if let Some(preview) = &editor.preview {
                    preview.update(cx, |preview, cx| {
                        preview.scroll_to(to, window, cx);
                        cx.notify();
                    });
                }
            }
            let mut items = Vec::new();
            let mut y = bounds.top() - editor.into;
            let mut index = editor.top;
            while y < bounds.bottom() && index < editor.items.len() {
                let laid = editor.lay(index, window, cx);
                let height = laid.height;
                let src = editor.items[index].src.clone();
                let aside = editor.aside_of(&laid, src.start);
                items.push(Placed {
                    laid,
                    src,
                    y,
                    aside,
                });
                y += height;
                index += 1;
            }
            editor.place_signs(&items, cx);
            // What came up for the first time is read now.
            editor.pictures.read(window, cx);
            editor.read_embeds(cx);
            if std::mem::take(&mut editor.renew) {
                editor.suggest(cx);
            }
            let focused = editor.focus.is_focused(window);
            let over = match focused {
                true => editor.suggestions(cx).or_else(|| editor.toolbar(cx)),
                false => None,
            };
            (items, over, lit)
        });
        if let Some(over) = &mut over {
            over.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
        }
        #[cfg(debug_assertions)]
        if std::env::var_os("ANNIE_TIME").is_some() {
            eprintln!("laid out in {:?}", started.elapsed());
        }
        Painted {
            items,
            over,
            lit,
            hitbox,
        }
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
        let numbered = editor.digits > 0;
        let numbers = editor.numbers(&painted.items, window, cx);
        let reading = editor.mode == Mode::Reading;
        let follows = editor.follows(&window.modifiers(), cx);
        let works = editor.works_at(window.mouse_position(), follows);
        let on_picture = editor.over_picture(window.mouse_position());
        let handle = editor.handle(window, cx);
        // With Vim's keys it covers a letter, and doesn't blink.
        let covers = editor.is_vim_on(cx);
        let cursor = match focus.is_focused(window) && (editor.blink || covers) && !reading {
            true if covers => editor.vim_cursor(cx),
            true => editor.window_position(selection.head),
            false => None,
        };
        let cursor = cursor.filter(|_| !editor.blind_at(selection.head));
        let bar = editor.bar();
        let dragging_bar = matches!(editor.drag, Some(Drag::Bar { .. }));
        let theme = cx.global::<Theme>();
        let (accent, back, text) = (theme.accent, theme.selection, theme.text);
        // Themes without color light a match with the text's own.
        let found = if theme.yellow == text {
            text.opacity(0.5)
        } else {
            theme.yellow
        };
        let hits = editor.hits.clone();
        let document = editor.document.read(cx);
        let line = |line: &usize| document.buffer.line(*line).start;
        let marks: Vec<usize> = document.bookmarks.iter().map(line).collect();
        let along = editor.along(&marks);
        let problems = document.problems.clone();
        let wrong = if theme.orange == text {
            text.opacity(0.6)
        } else {
            theme.orange
        };

        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );
        let style = if on_picture == Some(true) {
            CursorStyle::ResizeUpLeftDownRight
        } else if works || on_picture.is_some() {
            CursorStyle::PointingHand
        } else {
            CursorStyle::IBeam
        };
        window.set_cursor_style(style, &painted.hitbox);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let range = selection.range();
            for item in &painted.items {
                item.laid.paint_under(point(left, item.y), window, cx);
                if let Some(line) = marks
                    .iter()
                    .find(|m| (item.src.start..=item.src.end).contains(m))
                {
                    let (at, tall) = item.laid.caret(*line - item.src.start);
                    let flag = size(px(4.), (tall * 0.6).round());
                    let aside = if numbered { px(8.) } else { px(18.) };
                    let at = point(left - aside, item.y + at.y + (tall - flag.height) / 2.);
                    window.paint_quad(fill(Bounds::new(at, flag), accent).corner_radii(px(2.)));
                }
            }
            for Placed {
                laid,
                src,
                y,
                aside,
            } in &painted.items
            {
                let origin = point(left, *y);
                let shown = laid.wide.map_or(bounds, |(mut area, _)| {
                    area.origin += origin;
                    area
                });
                let from = |offset: usize| offset.clamp(src.start, src.end) - src.start;
                window.with_content_mask(Some(ContentMask { bounds: shown }), |window| {
                    let origin = origin - point(*aside, px(0.));
                    if range.start < src.end && range.end > src.start {
                        for mut area in laid.boxes(&(from(range.start)..from(range.end))) {
                            area.origin += origin;
                            window.paint_quad(fill(area, back));
                        }
                    }
                    // The line's end, when it is selected too.
                    if range.start <= src.end && range.end > src.end && laid.height > px(0.) {
                        let (at, tall) = laid.caret(src.len());
                        let end = Bounds::new(origin + at, size(px(7.), tall));
                        window.paint_quad(fill(end, back));
                    }
                    let first = hits.partition_point(|h| h.end <= src.start);
                    let here = hits[first..].iter().take_while(|h| h.start < src.end);
                    for hit in here {
                        let strong = if *hit == range { 0.55 } else { 0.24 };
                        for mut area in laid.boxes(&(from(hit.start)..from(hit.end))) {
                            area.origin += origin;
                            let lit = fill(area, found.opacity(strong));
                            window.paint_quad(lit.corner_radii(px(3.)));
                        }
                    }
                    let first = problems.partition_point(|p| p.src.end <= src.start);
                    let here = problems[first..].iter();
                    for problem in here.take_while(|p| p.src.start < src.end) {
                        let at = from(problem.src.start)..from(problem.src.end);
                        for mut area in laid.boxes(&at) {
                            area.origin += origin;
                            wave(area, wrong, window);
                        }
                    }
                    let marked = marked.as_ref();
                    if let Some(marked) = marked.filter(|m| m.start < src.end && m.end > src.start)
                    {
                        for area in laid.boxes(&(from(marked.start)..from(marked.end))) {
                            let at = point(area.left(), area.bottom() - px(3.));
                            let line = Bounds::new(origin + at, size(area.size.width, px(1.)));
                            window.paint_quad(fill(line, text));
                        }
                    }
                });
            }
            for item in &painted.items {
                let at = point(left, item.y);
                item.laid.paint(at, item.aside, bounds, window, cx);
            }
            for (at, tall, number) in &numbers {
                let _ = number.paint(*at, *tall, gpui::TextAlign::Left, None, window, cx);
            }
            if let Some(lit) = &painted.lit {
                let dim = cx.global::<Theme>().background.opacity(0.68);
                for item in &painted.items {
                    if item.src.start > lit.end || item.src.end < lit.start {
                        let at = point(bounds.left(), item.y);
                        let area = size(bounds.size.width, item.laid.height);
                        window.paint_quad(fill(Bounds::new(at, area), dim));
                    }
                }
            }
            self.editor.read(cx).paint_signs(window, cx);
            if let Some(handle) = handle {
                handle.paint(window, cx);
            }
            if let Some(mut at) = cursor {
                let tall = at.size.height * 0.84;
                at.origin.y += (at.size.height - tall) / 2.;
                at.size.height = tall;
                let color = if covers { accent.opacity(0.42) } else { accent };
                window.paint_quad(fill(at, color).corner_radii(px(if covers { 2. } else { 1. })));
            }
            for (y, hit) in along {
                let at = point(bounds.right() - px(11.), bounds.top() + y);
                let color = if hit { found } else { accent };
                window.paint_quad(fill(Bounds::new(at, size(px(8.), px(2.))), color));
            }
            if let Some(bar) = bar {
                let near = dragging_bar
                    || bounds.contains(&window.mouse_position())
                        && window.mouse_position().x > bounds.right() - px(14.);
                let color = text.opacity(if near { 0.32 } else { 0.13 });
                window.paint_quad(fill(bar, color).corner_radii(px(3.)));
            }
        });

        if let Some(over) = &mut painted.over {
            over.paint(window, cx);
        }
        let (editor, hitbox) = (self.editor.clone(), painted.hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase.bubble() && event.button == MouseButton::Left && hitbox.is_hovered(window) {
                editor.update(cx, |editor, cx| {
                    editor.point_at(None, cx);
                    editor.mouse_down(event, window, cx)
                });
            }
        });
        let (editor, over) = (self.editor.clone(), painted.hitbox.clone());
        let near = move |x: Pixels| x > bounds.right() - px(14.);
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if !phase.bubble() {
                return;
            }
            editor.update(cx, |editor, cx| {
                if editor.drag.is_some() {
                    editor.drag_to(event.position, window, cx);
                }
                let here = over.is_hovered(window).then_some(event.position);
                editor.point_at(here, cx);
                let follows = editor.follows(&event.modifiers, cx);
                if near(event.position.x)
                    || dragging_bar
                    || editor.works_at(event.position, follows) != works
                    || editor.over_picture(event.position) != on_picture
                {
                    cx.notify();
                }
            });
        });
        let editor = self.editor.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase.bubble() && event.button == MouseButton::Left {
                editor.update(cx, |editor, cx| {
                    let drag = editor.drag.take();
                    if let Some(Drag::Picture { src, width, .. }) = drag {
                        editor.keep_width(src, width, window, cx);
                    } else if drag.is_some() {
                        cx.notify();
                    }
                });
            }
        });
        let (editor, hitbox) = (self.editor.clone(), painted.hitbox.clone());
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase.bubble() && hitbox.should_handle_scroll(window) {
                let delta = event.delta.pixel_delta(page::source_line());
                if event.modifiers.control {
                    let by = (f32::from(delta.y) * 0.004).clamp(-0.1, 0.1);
                    settings::set_zoom(settings::zoom(cx) * by.exp(), cx);
                    return cx.defer(windows::themed);
                }
                editor.update(cx, |editor, cx| {
                    editor.point_at(None, cx);
                    // Sideways, when that is what is meant, only a wide block moves.
                    let aside = match event.modifiers.shift {
                        true if delta.x == px(0.) => delta.y,
                        _ if delta.x.abs() > delta.y.abs() => delta.x,
                        _ => px(0.),
                    };
                    let under = editor.under(event.position).filter(|_| aside != px(0.));
                    if let Some((index, laid, _)) = under.filter(|(_, l, _)| l.wide.is_some()) {
                        let block = laid.block(editor.items[index].src.start);
                        if let Some((at, most)) = editor.asides.get_mut(&block) {
                            *at = ((*at).min(*most) - aside).clamp(px(0.), *most);
                        }
                        return cx.notify();
                    }
                    editor.scroll_by(-delta.y, window, cx);
                    if editor.mode == Mode::Source && !editor.wrap {
                        let most = (editor.widest - editor.column + px(24.)).max(px(0.));
                        editor.aside = (editor.aside - delta.x).clamp(px(0.), most);
                    }
                    cx.notify();
                });
            }
        });
    }
}
