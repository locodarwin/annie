//! The editor with Vim's keys: what they do here, and the little bar that says so.

use std::collections::HashMap;
use std::ops::Range;

use gpui::{
    AnyElement, Bounds, ClipboardItem, Context, Global, Pixels, Window, div, prelude::*, px, size,
};

use super::{Editor, Event};
use crate::buffer::Selection;
use crate::commands::{Command, Run};
use crate::lang::say;
use crate::page::Mode;
use crate::regex::{self, Regex};
use crate::settings::Settings;
use crate::spoken;
use crate::theme::{Theme, ui};
use crate::unicode;
use crate::vim::{self, Key, Keys, Op, Read, What};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Normal,
    Insert,
    /// Letters are selected, from this one to the one the cursor is on.
    Letters(usize, usize),
    /// Lines are.
    Lines(usize, usize),
}

#[derive(Default)]
pub struct Vim {
    pub state: State,
    /// What was pressed and doesn't mean anything yet.
    pressed: String,
    /// The selection as it was left here, to see when something else changed it.
    left: Selection,
    /// What `.` does again: the keys, what was typed after them, and how much was selected.
    last: Option<(Keys, String, Option<Extent>)>,
    /// What is typed now, since `Insert` began, if it can be typed again.
    typed: Option<String>,
    /// How many steps undo had when it began, and how often it is to be typed.
    began: usize,
    times: usize,
    find: Option<Key>,
    marks: HashMap<char, usize>,
    /// What was looked for, and whether forward.
    search: Option<(String, bool)>,
    /// What `:s` replaced last.
    replaced: Option<(String, String, String)>,
}

/// How much `.` takes after something was done to a selection.
#[derive(Clone, Copy)]
struct Extent {
    lines: bool,
    down: usize,
    letters: usize,
}

/// What was cut or copied, by the letters it is kept under, for every window.
#[derive(Default)]
struct Registers {
    named: HashMap<char, (String, bool)>,
    last: Option<(String, bool)>,
    /// What the clipboard held then. If it holds something else now, that is newer.
    clipboard: Option<String>,
}

impl Global for Registers {}

const LEAPS: &str = "G{}()%nN*#'`";

impl Editor {
    pub fn has_vim(&self, cx: &gpui::App) -> bool {
        cx.global::<Settings>().vim && self.mode != Mode::Reading && !self.beside
    }

    /// Whether letters are keys now, and nothing that is typed.
    pub fn is_vim_on(&self, cx: &gpui::App) -> bool {
        self.has_vim(cx) && self.vim.state != State::Insert
    }

    /// Where the cursor is, which stands on a letter.
    pub(super) fn vim_at(&self) -> usize {
        match self.vim.state {
            State::Letters(_, at) | State::Lines(_, at) => at,
            _ => self.selection.head,
        }
    }

    /// The letter that the cursor covers, on the screen.
    pub(super) fn vim_cursor(&self, cx: &gpui::App) -> Option<Bounds<Pixels>> {
        let at = self.vim_at();
        let mut here = self.window_position(at)?;
        let text = self.document.read(cx).buffer.text();
        let next = match at < vim::line_end(text, at) {
            true => self.window_position(unicode::next(text, at)),
            false => None,
        };
        let wide = next.filter(|n| n.top() == here.top() && n.left() > here.left());
        let wide = wide.map_or(here.size.height * 0.42, |n| n.left() - here.left());
        here.size = size(wide, here.size.height);
        Some(here)
    }

    /// Takes up what the pointer or another command selected.
    pub(super) fn vim_meet(&mut self, cx: &mut Context<Self>) {
        let now = self.selection;
        if now == self.vim.left && self.vim.state != State::Normal {
            return;
        }
        let text = self.document.read(cx).buffer.text();
        let range = now.range();
        let last = unicode::prev(text, range.end).max(range.start);
        let head = vim::on_letter(text, now.head);
        self.vim.state = match (now.is_empty(), now.head > now.anchor) {
            // The cursor stands on a letter, and not after the last one.
            (true, _) if self.drag.is_none() => {
                self.selection = Selection::at(head);
                State::Normal
            }
            (true, _) => State::Normal,
            (_, true) => State::Letters(range.start, last),
            (_, false) => State::Letters(last, range.start),
        };
    }

    /// Letters were typed, or keys pressed that stand for them.
    pub fn vim_type(&mut self, keys: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.sync(cx);
        for key in keys.chars() {
            if self.vim.state == State::Insert {
                // `i` and what is typed may come at once.
                self.vim_typed(&key.to_string(), window, cx);
                continue;
            }
            self.vim_meet(cx);
            self.vim.pressed.push(key);
            let selecting = self.vim.state != State::Normal;
            match vim::read(&self.vim.pressed, selecting) {
                Read::More => {}
                Read::Nothing => self.vim.pressed.clear(),
                Read::Do(keys) => {
                    self.vim.pressed.clear();
                    self.vim_do(keys, window, cx);
                }
            }
        }
        self.blink = true;
        cx.notify();
    }

    fn vim_typed(&mut self, new: &str, window: &mut Window, cx: &mut Context<Self>) {
        match new {
            "\n" => self.newline(window, cx),
            new => self.replace(self.selection.range(), new, true, window, cx),
        }
        self.vim_note(new);
    }

    /// Keeps what was typed, for `.` and counts.
    pub(super) fn vim_note(&mut self, new: &str) {
        if let Some(typed) = &mut self.vim.typed {
            typed.push_str(new);
        }
    }

    /// Escape. False if there was nothing for it to leave.
    pub(super) fn vim_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.has_vim(cx) {
            return false;
        }
        let pressed = !std::mem::take(&mut self.vim.pressed).is_empty();
        if self.vim.state == State::Insert {
            self.vim_stop_typing(window, cx);
            return true;
        }
        self.vim_meet(cx);
        if self.vim.state != State::Normal {
            let at = self.vim_at();
            self.vim_rest(at, window, cx);
            return true;
        }
        let lit = !std::mem::take(&mut self.hits).is_empty();
        cx.notify();
        pressed || lit
    }

    /// A command, while Vim's keys are on. True if it is done.
    pub(super) fn vim_run(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use Command::*;
        if self.vim.state == State::Insert {
            match command {
                Newline => self.vim_note("\n"),
                Backspace => {
                    let typed = self.vim.typed.as_mut();
                    if typed.is_some_and(|typed| typed.pop().is_none()) {
                        self.vim.typed = None;
                    }
                }
                // The cursor goes elsewhere, and `.` can't follow it.
                _ => self.vim.typed = None,
            }
            return false;
        }
        let line = self.vim.pressed.contains([':', '/', '?']);
        let key = match command {
            Backspace if !self.vim.pressed.is_empty() => {
                self.vim.pressed.pop();
                cx.notify();
                return true;
            }
            Newline => "\r",
            Indent | Outdent => return true,
            Paste if line => {
                let copied = cx.read_from_clipboard().and_then(|item| item.text());
                let copied = copied.unwrap_or_default();
                self.vim
                    .pressed
                    .push_str(copied.lines().next().unwrap_or(""));
                cx.notify();
                return true;
            }
            Left | Right | Up | Down | Delete | LineStart | LineEnd | WordLeft | WordRight
                if line =>
            {
                return true;
            }
            _ if line => return false,
            Backspace | Left => "h",
            Right => "l",
            Up => "k",
            Down => "j",
            Delete => "x",
            LineStart => "0",
            LineEnd => "$",
            WordLeft => "b",
            WordRight => "w",
            Top => "gg",
            Bottom => "G",
            HalfUp | HalfDown | PageUp | PageDown => {
                self.vim_meet(cx);
                let by = match command {
                    HalfUp | HalfDown => self.page() / 2.,
                    _ => self.page(),
                };
                let down = matches!(command, HalfDown | PageDown);
                self.scroll_by(if down { by } else { -by }, window, cx);
                self.vim_rows(down, 1, Some(by), window, cx);
                return true;
            }
            _ => return false,
        };
        self.vim_type(key, window, cx);
        true
    }

    // ---- where the cursor goes

    /// Leaves what was selected, with the cursor on a letter.
    fn vim_rest(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let State::Letters(from, to) | State::Lines(from, to) = self.vim.state {
            self.vim.marks.insert('<', from.min(to));
            self.vim.marks.insert('>', from.max(to));
        }
        let text = self.document.read(cx).buffer.text();
        let at = vim::on_letter(text, text.floor_char_boundary(at));
        self.vim.state = State::Normal;
        self.go(at, false, window, cx);
        self.vim.left = self.selection;
    }

    /// Goes somewhere, and selects up to there if something is selected.
    fn vim_go(&mut self, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.document.read(cx).buffer.text();
        let to = vim::on_letter(text, to);
        let from = match &mut self.vim.state {
            State::Letters(from, at) | State::Lines(from, at) => {
                *at = to;
                *from
            }
            _ => return self.vim_rest(to, window, cx),
        };
        let range = match self.vim.state {
            State::Lines(..) => {
                let (first, last) = (from.min(to), from.max(to));
                vim::line_start(text, first)..vim::line_end(text, last)
            }
            _ => from.min(to)..unicode::next(text, from.max(to)),
        };
        let selection = match to >= from {
            true => Selection {
                anchor: range.start,
                head: range.end,
            },
            false => Selection {
                anchor: range.end,
                head: range.start,
            },
        };
        self.select(selection, window, cx);
        self.vim.left = self.selection;
    }

    /// Goes to the next place that shows, from the cursor on.
    fn vim_seen(&mut self, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.vim_at();
        self.selection = Selection::at(at);
        // What hides at a line's start is no way out of that line.
        let ways = [to >= at, to < at];
        let seen = ways.map(|forward| self.visible(to, forward, window, cx));
        let text = self.document.read(cx).buffer.text();
        let line = vim::line_start(text, to)..=vim::line_end(text, to);
        let near = seen.iter().find(|seen| line.contains(seen));
        let to = *near.unwrap_or(&seen[0]);
        self.vim_go(to, window, cx);
    }

    /// Up or down by rows as they show.
    fn vim_rows(
        &mut self,
        down: bool,
        times: usize,
        by: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let goal = self.goal;
        let at = self.vim_at();
        self.selection = Selection::at(at);
        self.goal = goal;
        for _ in 0..times {
            self.go_vertically(down, by, false, window, cx);
        }
        let (to, goal) = (self.selection.head, self.goal);
        self.vim_go(to, window, cx);
        self.goal = goal;
    }

    /// Where a motion leads. What needs the page or a search is found here.
    fn vim_reach(&mut self, keys: &Keys, key: Key, cx: &mut Context<Self>) -> Option<vim::Reach> {
        let at = self.vim_at();
        let document = self.document.clone();
        let text = document.read(cx).buffer.text();
        let place = |to: usize| vim::Reach {
            to,
            lines: false,
            last: false,
        };
        let mut key = key;
        match key.key {
            'f' | 'F' | 't' | 'T' if !key.g => self.vim.find = Some(key),
            ';' | ',' => {
                let find = self.vim.find?;
                key = find;
                if keys.what == What::Motion(comma()) {
                    key.key = match find.key.is_lowercase() {
                        true => find.key.to_ascii_uppercase(),
                        false => find.key.to_ascii_lowercase(),
                    };
                }
                // `t` again would stay where it is.
                let from = match key.key {
                    't' => unicode::next(text, at),
                    'T' => unicode::prev(text, at),
                    _ => at,
                };
                return vim::reach(text, from, key, keys.count, keys.op);
            }
            '\'' | '`' => {
                let to = match key.to? {
                    '\'' | '`' => *self.vim.marks.get(&'\'')?,
                    name => *self.vim.marks.get(&name)?,
                };
                let to = text.floor_char_boundary(to);
                return Some(match key.key {
                    '`' => place(to),
                    _ => vim::Reach {
                        to: vim::first_letter(text, to),
                        lines: true,
                        last: false,
                    },
                });
            }
            '*' | '#' => {
                let line = at..vim::line_end(text, at);
                let from = text[line].find(|c: char| c.is_alphanumeric() || c == '_')?;
                let (word, _) = vim::object(text, at + from, 'w', false, 1)?;
                let word = text[word].to_owned();
                self.vim.search = Some((format!(r"\b{word}\b"), key.key == '*'));
                return self.vim_look(keys.count.unwrap_or(1), true, cx).map(place);
            }
            'n' | 'N' => {
                let same = key.key == 'n';
                return self.vim_look(keys.count.unwrap_or(1), same, cx).map(place);
            }
            _ => {}
        }
        vim::reach(text, at, key, keys.count, keys.op)
    }

    /// The next place with what is looked for, and lights every one.
    fn vim_look(&mut self, times: usize, same: bool, cx: &mut Context<Self>) -> Option<usize> {
        let (what, forward) = self.vim.search.clone()?;
        let small = !what.replace("\\b", "").chars().any(char::is_uppercase);
        let pattern = Regex::new(&what, small).unwrap_or_else(|_| Regex::plain(&what, small));
        let text = self.document.read(cx).buffer.text();
        let found: Vec<Range<usize>> = pattern.all(text, 20_000).iter().map(regex::whole).collect();
        let at = self.vim_at();
        let count = found.len();
        let to = (count > 0).then(|| {
            let next = match forward == same {
                true => found.partition_point(|f| f.start <= at) + times - 1,
                false => {
                    let before = found.partition_point(|f| f.start < at) + count * times;
                    before - times
                }
            };
            found[next % count].start
        });
        self.hits = found;
        if to.is_none() {
            let what = what.replace("\\b", "");
            cx.emit(Event::Say(say!("There is no {what} here", what)));
        }
        to
    }

    // ---- what the keys do

    fn vim_do(&mut self, keys: Keys, window: &mut Window, cx: &mut Context<Self>) {
        self.document.update(cx, |d, _| d.buffer.end_step());
        let before = self.document.read(cx).buffer.steps();
        self.vim.began = before;
        let times = keys.count.unwrap_or(1);
        let extent = self.vim_extent(cx);
        let changes = match (&keys.what, keys.op) {
            (_, Some(op)) => op != Op::Yank,
            (What::Act(key), _) => match key.g {
                true => matches!(key.key, 'J' | 'i'),
                false => "xXsSDCiaIAoOpPJr~".contains(key.key),
            },
            _ => false,
        };
        match keys.what.clone() {
            What::Motion(key) => {
                let rows = matches!(key.key, 'j' | 'k') && keys.op.is_none();
                if rows && (keys.count.is_none() || self.mode != Mode::Source) {
                    return self.vim_rows(key.key == 'j', times.min(1000), None, window, cx);
                }
                let Some(reach) = self.vim_reach(&keys, key, cx) else {
                    return;
                };
                let at = self.vim_at();
                if let Some(op) = keys.op {
                    let text = self.document.read(cx).buffer.text();
                    let (range, lines) = vim::taken(text, at, reach);
                    // `j` in the last line and the like have nowhere to go.
                    if reach.lines && at == reach.to && matches!(key.key, 'j' | 'k') {
                        return;
                    }
                    self.vim_operate(op, range, lines, keys.register, window, cx);
                } else if LEAPS.contains(key.key) || key.g && key.key == 'g' {
                    self.vim.marks.insert('\'', at);
                    if self.vim.state == State::Normal {
                        cx.emit(Event::Leapt(self.selection, self.scrolled_to()));
                    }
                    self.vim_seen(reach.to, window, cx);
                } else {
                    self.vim_seen(reach.to, window, cx);
                }
            }
            What::Object(what, around) => {
                let text = self.document.read(cx).buffer.text();
                let mut at = self.vim_at();
                // Once more, and it takes the next one too.
                let grown = match self.vim.state {
                    State::Letters(from, to) if from < to => "wWs".contains(what).then_some(from),
                    State::Lines(from, to) if from < to => (what == 'p').then_some(from),
                    _ => None,
                };
                if grown.is_some() {
                    at = match what {
                        'p' => vim::next_line(text, at),
                        _ => unicode::next(text, at),
                    };
                }
                let found = vim::object(text, at, what, around, times);
                let Some((mut range, lines)) = found else {
                    return;
                };
                range.start = grown.unwrap_or(range.start);
                match keys.op {
                    Some(op) => {
                        let end = match lines && range.end > range.start {
                            // The last of the lines, and not the one after.
                            true => vim::line_end(text, range.end - 1).max(range.start),
                            false => range.end,
                        };
                        self.vim_operate(op, range.start..end, lines, keys.register, window, cx)
                    }
                    None if range.is_empty() => {}
                    None => {
                        let last = unicode::prev(text, range.end);
                        self.vim.state = match lines {
                            true => State::Lines(range.start, range.start),
                            false => State::Letters(range.start, range.start),
                        };
                        self.vim_go(last, window, cx);
                    }
                }
            }
            What::Lines => {
                let at = self.vim_at();
                let text = self.document.read(cx).buffer.text();
                let last = (1..times).fold(at, |to, _| vim::next_line(text, to));
                let Some(op) = keys.op else { return };
                self.vim_operate(op, at..last, true, keys.register, window, cx);
            }
            What::Chosen => {
                let range = self.selection.range();
                let lines = matches!(self.vim.state, State::Lines(..));
                let Some(op) = keys.op else { return };
                self.vim_operate(op, range, lines, keys.register, window, cx);
            }
            What::Act(key) => self.vim_act(key, &keys, window, cx),
            What::Line(line) => self.vim_line(&line, &keys, window, cx),
        }
        if changes {
            self.vim.last = Some((keys, String::new(), extent));
            if self.vim.state != State::Insert {
                let join = |d: &mut crate::document::Document, _: &mut Context<_>| {
                    d.buffer.join_steps(before)
                };
                self.document.update(cx, join);
                self.hits.clear();
            }
        }
    }

    fn vim_extent(&self, cx: &gpui::App) -> Option<Extent> {
        let lines = match self.vim.state {
            State::Letters(..) => false,
            State::Lines(..) => true,
            _ => return None,
        };
        let text = &self.document.read(cx).buffer.text()[self.selection.range()];
        let last = text.rsplit('\n').next().unwrap_or("");
        Some(Extent {
            lines,
            down: text.matches('\n').count(),
            letters: last.chars().count(),
        })
    }

    fn vim_repeat(&mut self, count: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((mut keys, typed, extent)) = self.vim.last.clone() else {
            return;
        };
        keys.count = count.or(keys.count);
        if let Some(extent) = extent {
            let at = self.vim_at();
            let text = self.document.read(cx).buffer.text();
            let line = (0..extent.down).fold(at, |to, _| vim::next_line(text, to));
            let to = match extent.down {
                0 => at,
                _ => vim::line_start(text, line),
            };
            let letters = extent.letters.saturating_sub(1);
            let end = vim::line_end(text, to);
            let to = (0..letters).fold(to, |to, _| unicode::next(text, to).min(end));
            self.vim.state = match extent.lines {
                true => State::Lines(at, at),
                false => State::Letters(at, at),
            };
            self.vim_go(to, window, cx);
        }
        self.vim_do(keys, window, cx);
        if self.vim.state == State::Insert {
            self.vim_type_again(&typed, window, cx);
            self.vim.typed = Some(typed);
            self.vim_stop_typing(window, cx);
        }
        if let Some(last) = &mut self.vim.last {
            last.2 = extent;
        }
    }

    fn vim_type_again(&mut self, typed: &str, window: &mut Window, cx: &mut Context<Self>) {
        for (i, part) in typed.split('\n').enumerate() {
            if i > 0 {
                self.newline(window, cx);
            }
            if !part.is_empty() {
                self.replace(self.selection.range(), part, false, window, cx);
            }
        }
    }

    fn vim_begin_typing(
        &mut self,
        at: usize,
        times: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go(at, false, window, cx);
        self.vim.state = State::Insert;
        self.vim.typed = Some(String::new());
        self.vim.times = times;
        self.hits.clear();
    }

    fn vim_stop_typing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.no_suggest(cx);
        if let Some(typed) = self.vim.typed.take() {
            // `3o` opens three lines.
            let opens = self.vim.last.as_ref().is_some_and(
                |last| matches!(last.0.what, What::Act(key) if matches!(key.key, 'o' | 'O')),
            );
            for _ in 1..std::mem::take(&mut self.vim.times).min(1000) {
                if opens {
                    self.newline(window, cx);
                }
                self.vim_type_again(&typed, window, cx);
            }
            if let Some(last) = &mut self.vim.last {
                last.1 = typed;
            }
        }
        let since = self.vim.began;
        self.document.update(cx, |d, _| d.buffer.join_steps(since));
        let text = self.document.read(cx).buffer.text();
        let head = self.selection.head;
        let at = unicode::prev(text, head).max(vim::line_start(text, head));
        self.vim_rest(at, window, cx);
    }

    /// Keeps what was cut or copied.
    fn vim_keep(
        &mut self,
        register: Option<char>,
        text: String,
        lines: bool,
        yank: bool,
        cx: &mut Context<Self>,
    ) {
        if register == Some('_') {
            return;
        }
        let mut text = text.replace("\r\n", "\n");
        if lines && !text.ends_with('\n') {
            text.push('\n');
        }
        // What is copied is for other programs too. What is only taken away isn't.
        if yank && register.is_none() || matches!(register, Some('+' | '*')) {
            crate::clip::own(&text);
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        }
        let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
        let registers = cx.default_global::<Registers>();
        registers.clipboard = clipboard;
        if let Some(name) = register.filter(|name| name.is_alphanumeric()) {
            let small = name.to_ascii_lowercase();
            let kept = registers.named.entry(small).or_default();
            match name.is_uppercase() {
                true => kept.0.push_str(&text),
                false => kept.0.clone_from(&text),
            }
            kept.1 = lines || name.is_uppercase() && kept.1;
        }
        if yank && register.is_none() {
            registers.named.insert('0', (text.clone(), lines));
        }
        registers.last = Some((text, lines));
    }

    fn vim_kept(&self, register: Option<char>, cx: &mut Context<Self>) -> Option<(String, bool)> {
        let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
        let registers = cx.default_global::<Registers>();
        let outside = |text: String| {
            let lines = text.ends_with('\n');
            (text.replace("\r\n", "\n"), lines)
        };
        match register {
            Some('+' | '*') => clipboard.map(outside),
            Some(name) if name.is_alphanumeric() => {
                registers.named.get(&name.to_ascii_lowercase()).cloned()
            }
            _ if clipboard == registers.clipboard => registers.last.clone(),
            _ => clipboard.map(outside).or(registers.last.clone()),
        }
    }

    fn vim_operate(
        &mut self,
        op: Op,
        range: Range<usize>,
        lines: bool,
        register: Option<char>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.document.read(cx).buffer.text();
        let mut range = range;
        if lines {
            range.start = vim::line_start(text, range.start);
            range.end = vim::line_end(text, range.end.max(range.start));
        }
        let old = text[range.clone()].to_owned();
        let was = self.vim_at();
        match op {
            Op::Yank => {
                self.vim_keep(register, old, lines, true, cx);
                // Lines leave the cursor where it is, unless they begin above it.
                let selected = self.vim.state != State::Normal;
                let to = match lines && !selected && range.contains(&was) {
                    true => was,
                    false => range.start,
                };
                self.vim_rest(to, window, cx);
            }
            Op::Delete => {
                let mut taken = range.clone();
                if lines {
                    taken.end = vim::next_line(text, range.end);
                    if taken.end == text.len() && !text.ends_with('\n') && range.start > 0 {
                        // The last line has none after it to end before.
                        taken.start = vim::line_end(text, range.start - 1);
                    }
                }
                self.vim_keep(register, old, lines, false, cx);
                self.vim.state = State::Normal;
                self.replace(taken.clone(), "", false, window, cx);
                let text = self.document.read(cx).buffer.text();
                let to = match lines {
                    true => vim::first_letter(text, range.start.min(text.len())),
                    false => taken.start,
                };
                self.vim_rest(to, window, cx);
            }
            Op::Change => {
                if lines {
                    range.start = vim::first_letter(text, range.start).min(range.end);
                }
                self.vim_keep(register, old, lines, false, cx);
                let start = range.start;
                self.replace(range, "", false, window, cx);
                self.vim_begin_typing(start, 1, window, cx);
            }
            Op::Right | Op::Left => {
                let end = vim::line_end(text, range.end);
                let selection = Selection {
                    anchor: vim::line_start(text, range.start),
                    head: end,
                };
                let first = selection.anchor;
                self.vim.state = State::Normal;
                self.selection = selection;
                self.indent(op == Op::Left, window, cx);
                let to = vim::first_letter(self.document.read(cx).buffer.text(), first);
                self.vim_rest(to, window, cx);
            }
            Op::Upper | Op::Lower | Op::Swap => {
                self.vim.state = State::Normal;
                let start = range.start;
                self.replace(range, &vim::recased(&old, op), false, window, cx);
                self.vim_rest(if lines { was } else { start }, window, cx);
            }
        }
    }

    fn vim_put(&mut self, keys: &Keys, after: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((new, lines)) = self.vim_kept(keys.register, cx) else {
            return;
        };
        let times = keys.count.unwrap_or(1).min(1000);
        let buffer = &self.document.read(cx).buffer;
        let (text, eol) = (buffer.text(), buffer.eol);
        let new = new.repeat(times).replace('\n', eol);
        if self.vim.state != State::Normal {
            let whole = matches!(self.vim.state, State::Lines(..));
            let range = self.selection.range();
            let old = text[range.clone()].to_owned();
            let new = match (whole, lines) {
                (true, true) => new.strip_suffix(eol).unwrap_or(&new).to_owned(),
                (false, true) => format!("{eol}{new}"),
                _ => new,
            };
            self.vim_keep(None, old, whole, false, cx);
            let start = range.start;
            self.vim.state = State::Normal;
            self.replace(range, &new, false, window, cx);
            return self.vim_rest(start, window, cx);
        }
        let at = self.selection.head;
        if !lines {
            let at = match after {
                true => unicode::next(text, at).min(vim::line_end(text, at)),
                false => at,
            };
            self.replace(at..at, &new, false, window, cx);
            let text = self.document.read(cx).buffer.text();
            // At the last letter of it, or the first if it has several lines.
            let to = match new.contains('\n') {
                true => at,
                false => unicode::prev(text, at + new.len()).max(at),
            };
            return self.vim_rest(to, window, cx);
        }
        let (at, new, down) = match after {
            false => (vim::line_start(text, at), new, 0),
            true => match vim::next_line(text, at) {
                end if end == text.len() && !text.ends_with('\n') => {
                    let new = new.strip_suffix(eol).unwrap_or(&new);
                    (end, format!("{eol}{new}"), eol.len())
                }
                next => (next, new, 0),
            },
        };
        self.replace(at..at, &new, false, window, cx);
        let text = self.document.read(cx).buffer.text();
        self.vim_rest(vim::first_letter(text, at + down), window, cx);
    }

    fn vim_act(&mut self, key: Key, keys: &Keys, window: &mut Window, cx: &mut Context<Self>) {
        let times = keys.count.unwrap_or(1);
        let at = self.vim_at();
        let document = self.document.clone();
        let text = document.read(cx).buffer.text();
        let (start, end) = (vim::line_start(text, at), vim::line_end(text, at));
        let selected = self.vim.state != State::Normal;
        let run = |command: Command, window: &mut Window, cx: &mut Context<Self>| {
            window.dispatch_action(Box::new(Run(command)), cx)
        };
        if key.g {
            match key.key {
                'J' => self.vim_join(times, false, window, cx),
                'v' => {
                    // What was selected last, by its marks.
                    let marks = (self.vim.marks.get(&'<'), self.vim.marks.get(&'>'));
                    if let (Some(&from), Some(&to)) = marks {
                        self.vim.state = State::Letters(from.min(text.len()), at);
                        self.vim_go(to.min(text.len()), window, cx);
                    }
                }
                't' => run(Command::NextTab, window, cx),
                'T' => run(Command::PreviousTab, window, cx),
                'x' | 'f' | 'd' => {
                    let links = document.read(cx).markdown.links(text);
                    let link = links.into_iter().find(|l| l.src.contains(&at));
                    if let Some(link) = link {
                        self.follow(&link.url, window, cx);
                    }
                }
                'i' => {
                    let to = self.vim.marks.get(&'^').map_or(at, |to| *to);
                    let to = text.floor_char_boundary(to);
                    self.vim_begin_typing(to, times, window, cx);
                }
                _ => {}
            }
            return;
        }
        match key.key {
            'x' | 'X' | 's' | 'S' | 'D' | 'C' | 'Y' if selected => {
                // With something selected, the large ones take whole lines.
                let op = match key.key {
                    'S' | 'C' => Op::Change,
                    'Y' => Op::Yank,
                    _ => Op::Delete,
                };
                let range = self.selection.range();
                self.vim_operate(op, range, true, keys.register, window, cx);
            }
            'x' | 's' => {
                let to = (0..times.min(100_000)).try_fold(at, |to, _| {
                    let next = unicode::next(text, to).min(end);
                    if next > to { Ok(next) } else { Err(next) }
                });
                let range = at..to.unwrap_or_else(|to| to);
                let op = if key.key == 'x' {
                    Op::Delete
                } else {
                    Op::Change
                };
                if !range.is_empty() || op == Op::Change {
                    self.vim_operate(op, range, false, keys.register, window, cx);
                }
            }
            'X' => {
                let from = (0..times.min(100_000)).try_fold(at, |to, _| {
                    let next = unicode::prev(text, to).max(start);
                    if next < to { Ok(next) } else { Err(next) }
                });
                let range = from.unwrap_or_else(|from| from)..at;
                if !range.is_empty() {
                    self.vim_operate(Op::Delete, range, false, keys.register, window, cx);
                }
            }
            'D' => self.vim_operate(Op::Delete, at..end, false, keys.register, window, cx),
            'C' => self.vim_operate(Op::Change, at..end, false, keys.register, window, cx),
            'S' => self.vim_operate(Op::Change, at..at, true, keys.register, window, cx),
            'Y' => self.vim_operate(Op::Yank, at..at, true, keys.register, window, cx),
            'i' | 'I' | 'a' | 'A' if selected => {
                let range = self.selection.range();
                let to = if key.key == 'A' {
                    range.end
                } else {
                    range.start
                };
                self.vim_begin_typing(to, times, window, cx);
            }
            'i' => self.vim_begin_typing(at, times, window, cx),
            'I' => {
                // After a list's sign and the like, where the words begin.
                let words = crate::md::marks(&text[start..end]).text;
                self.vim_begin_typing(start + words, times, window, cx)
            }
            'a' => self.vim_begin_typing(unicode::next(text, at).min(end), times, window, cx),
            'A' => self.vim_begin_typing(end, times, window, cx),
            'o' if selected => {
                let (State::Letters(from, at) | State::Lines(from, at)) = self.vim.state else {
                    return;
                };
                self.vim.state = match self.vim.state {
                    State::Lines(..) => State::Lines(at, from),
                    _ => State::Letters(at, from),
                };
                self.vim_go(from, window, cx);
            }
            'o' => {
                let marks = crate::md::marks(&text[start..end]);
                let goes_on = marks.text > 0 && !text[start + marks.text..end].trim().is_empty();
                self.go(end, false, window, cx);
                // In a list or a quote the next line goes on with it.
                match goes_on {
                    true => self.newline(window, cx),
                    false => {
                        let eol = document.read(cx).buffer.eol;
                        self.replace(end..end, eol, false, window, cx)
                    }
                }
                let to = self.selection.head;
                self.vim_begin_typing(to, times, window, cx);
            }
            'O' => {
                let indent = &text[start..vim::first_letter(text, at)];
                let new = format!("{indent}{}", document.read(cx).buffer.eol);
                let to = start + indent.len();
                self.replace(start..start, &new, false, window, cx);
                self.vim_begin_typing(to, times, window, cx);
            }
            'p' | 'P' => self.vim_put(keys, key.key == 'p', window, cx),
            'J' => self.vim_join(times, true, window, cx),
            'u' => {
                self.vim.state = State::Normal;
                for _ in 0..times.min(1000) {
                    self.run_plainly(Command::Undo, window, cx);
                }
                let to = self.selection.range().start;
                self.vim_rest(to, window, cx);
            }
            '.' => self.vim_repeat(keys.count, window, cx),
            'v' | 'V' => {
                let from = match self.vim.state {
                    State::Letters(from, _) | State::Lines(from, _) => from,
                    _ => at,
                };
                let same = match self.vim.state {
                    State::Letters(..) => key.key == 'v',
                    State::Lines(..) => key.key == 'V',
                    _ => false,
                };
                if same {
                    return self.vim_rest(at, window, cx);
                }
                self.vim.state = match key.key {
                    'v' => State::Letters(from, at),
                    _ => State::Lines(from, at),
                };
                self.vim_go(at, window, cx);
            }
            '~' => {
                let to = (0..times.min(100_000)).fold(at, |to, _| unicode::next(text, to).min(end));
                let new = vim::recased(&text[at..to], Op::Swap);
                let after = at + new.len();
                self.replace(at..to, &new, false, window, cx);
                self.vim_rest(after, window, cx);
            }
            '&' => self.vim_line(":s", keys, window, cx),
            'r' => {
                let Some(new) = key.to else { return };
                let range = match selected {
                    true => self.selection.range(),
                    false => at..(0..times).fold(at, |to, _| unicode::next(text, to).min(end)),
                };
                let old = &text[range.clone()];
                if !selected && old.chars().count() < times {
                    return;
                }
                let new: String = match new {
                    '\r' => document.read(cx).buffer.eol.to_owned(),
                    new => old
                        .chars()
                        .map(|c| if matches!(c, '\n' | '\r') { c } else { new })
                        .collect(),
                };
                self.vim.state = State::Normal;
                let (start, long) = (range.start, new.len());
                self.replace(range, &new, false, window, cx);
                let text = document.read(cx).buffer.text();
                let to = if selected {
                    start
                } else {
                    unicode::prev(text, start + long)
                };
                self.vim_rest(to, window, cx);
            }
            'm' => {
                if let Some(name) = key.to {
                    self.vim.marks.insert(name, at);
                }
            }
            'z' => match key.to {
                Some('a' | 'o' | 'c') => run(Command::Fold, window, cx),
                Some('M' | 'R') => run(Command::FoldAll, window, cx),
                Some(to @ ('z' | '.' | 't' | '\r' | 'b' | '-')) => {
                    let Some(here) = self.window_position(at) else {
                        return;
                    };
                    let (view, tall) = (self.bounds, here.size.height);
                    let to = match to {
                        'z' | '.' => view.center().y - tall / 2.,
                        't' | '\r' => view.top() + tall,
                        _ => view.bottom() - tall * 2.,
                    };
                    self.scroll_by(here.top() - to, window, cx);
                }
                _ => {}
            },
            'Z' => match key.to {
                Some('Z') => cx.emit(Event::Quit(true)),
                Some('Q') => cx.emit(Event::Quit(false)),
                _ => {}
            },
            _ => {}
        }
    }

    /// Puts the lines after this one at its end.
    fn vim_join(
        &mut self,
        times: usize,
        spaced: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = self.document.clone();
        let text = document.read(cx).buffer.text();
        let range = self.selection.range();
        let chosen = text[range.clone()].matches('\n').count();
        let mut changes = Vec::new();
        let mut from = range.start;
        let mut to = range.start;
        for _ in 0..chosen.max(times.saturating_sub(1)).max(1) {
            let end = vim::line_end(text, from);
            let next = vim::next_line(text, from);
            if next == end {
                break;
            }
            let first = match spaced {
                true => vim::first_letter(text, next),
                false => next,
            };
            let bare = first == vim::line_end(text, next) || text[..end].ends_with([' ', '\t']);
            let new = if spaced && !bare { " " } else { "" };
            to = end
                - changes
                    .iter()
                    .map(|(r, n): &(Range<usize>, String)| r.len() - n.len())
                    .sum::<usize>();
            changes.push((end..first, new.to_owned()));
            from = next;
        }
        self.vim.state = State::Normal;
        if !changes.is_empty() {
            self.edit(changes, Selection::at(to), false, window, cx);
            self.vim_rest(to, window, cx);
        }
    }

    /// A line after `:`, `/` or `?`.
    fn vim_line(&mut self, line: &str, keys: &Keys, window: &mut Window, cx: &mut Context<Self>) {
        let (sign, line) = line.split_at(1);
        if sign != ":" {
            if !line.is_empty() {
                self.vim.search = Some((line.to_owned(), sign == "/"));
            }
            let at = self.vim_at();
            let Some(to) = self.vim_look(keys.count.unwrap_or(1), true, cx) else {
                return;
            };
            if let Some(op) = keys.op {
                let range = at.min(to)..at.max(to);
                return self.vim_operate(op, range, false, keys.register, window, cx);
            }
            self.vim.marks.insert('\'', at);
            cx.emit(Event::Leapt(self.selection, self.scrolled_to()));
            return self.vim_go(to, window, cx);
        }
        let line = line.trim();
        if let Ok(number) = line.parse() {
            let to = vim::line_number(self.document.read(cx).buffer.text(), number);
            cx.emit(Event::Leapt(self.selection, self.scrolled_to()));
            return self.vim_go(to, window, cx);
        }
        // All lines, those selected, or this one.
        let document = self.document.read(cx);
        let text = document.buffer.text();
        let (range, line) = match line.strip_prefix('%') {
            Some(line) => (0..text.len(), line),
            None => {
                let line = line.strip_prefix("'<,'>").unwrap_or(line);
                let range = self.selection.range();
                let end = vim::line_end(text, range.end);
                (vim::line_start(text, range.start)..end, line)
            }
        };
        if let Some(rest) = line.strip_prefix('s')
            && (rest.is_empty() || vim::substitution(rest).is_some())
        {
            return self.vim_substitute(range, rest, window, cx);
        }
        let (name, rest) = line.split_once(' ').unwrap_or((line, ""));
        let command = match name {
            "w" | "write" | "up" | "update" if rest.is_empty() => Command::Save,
            "wa" | "wall" => Command::SaveAll,
            "sav" | "saveas" | "w" => Command::SaveAs,
            "q" | "quit" | "clo" | "close" | "bd" => Command::Close,
            "qa" | "qall" => Command::Quit,
            "wq" | "x" | "xit" => return cx.emit(Event::Quit(true)),
            "q!" | "bd!" => return cx.emit(Event::Quit(false)),
            "e" | "edit" | "find" if rest.is_empty() => Command::OpenNamed,
            "e" | "edit" | "tabe" | "tabedit" => {
                return cx.emit(Event::Follow(crate::file::to_link(rest.trim())));
            }
            "enew" | "tabnew" | "new" => Command::New,
            "bn" | "bnext" | "tabn" | "tabnext" => Command::NextTab,
            "bp" | "bprevious" | "tabp" | "tabprevious" => Command::PreviousTab,
            "ls" | "buffers" => Command::Recent,
            "sp" | "split" => Command::SplitDown,
            "vs" | "vsplit" => Command::SplitRight,
            "on" | "only" => Command::OnlyPane,
            "h" | "help" => Command::Help,
            "u" | "undo" => Command::Undo,
            "red" | "redo" => Command::Redo,
            "colo" | "colorscheme" => Command::Themes,
            "se" | "set" => Command::Settings,
            "d" | "delete" => {
                return self.vim_operate(Op::Delete, range, true, keys.register, window, cx);
            }
            "y" | "yank" => {
                return self.vim_operate(Op::Yank, range, true, keys.register, window, cx);
            }
            "noh" | "nohlsearch" => {
                self.hits.clear();
                return cx.notify();
            }
            "" => return,
            // Any of annie's own commands, by its name.
            name => match crate::commands::named(name) {
                Some(command) => command,
                None => return cx.emit(Event::Say(say!("annie doesn't know :{name}", name))),
            },
        };
        window.dispatch_action(Box::new(Run(command)), cx);
    }

    fn vim_substitute(
        &mut self,
        range: Range<usize>,
        how: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !how.is_empty() {
            self.vim.replaced = vim::substitution(how);
        }
        let Some((find, put, how)) = self.vim.replaced.clone() else {
            return;
        };
        let small = how.contains('i');
        let pattern = match Regex::new(&find, small) {
            Ok(pattern) => pattern,
            Err(error) => return cx.emit(Event::Say(error)),
        };
        let document = self.document.clone();
        let buffer = &document.read(cx).buffer;
        let text = buffer.text();
        let mut changes: Vec<(Range<usize>, String)> = Vec::new();
        let mut line = usize::MAX;
        for found in pattern.all(text, usize::MAX) {
            let at = regex::whole(&found);
            let this = vim::line_start(text, at.start);
            if at.start < range.start || at.end > range.end || this == line && !how.contains('g') {
                continue;
            }
            line = this;
            changes.push((at, regex::filled(&put, text, &found, buffer.eol)));
        }
        let Some((last, _)) = changes.last() else {
            return cx.emit(Event::Say(say!("There is no {find} here", find)));
        };
        let grown: isize = changes[..changes.len() - 1]
            .iter()
            .map(|(r, new)| new.len() as isize - r.len() as isize)
            .sum();
        let to = (last.start as isize + grown) as usize;
        let count = changes.len();
        self.vim.state = State::Normal;
        self.edit(changes, Selection::at(to), false, window, cx);
        self.vim_rest(to, window, cx);
        if count > 1 {
            cx.emit(Event::Say(say!("{count} replaced", count)));
        }
    }

    /// The bar in the corner: what the keys do now, and what was pressed so far.
    pub(super) fn vim_bar(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.has_vim(cx) {
            return None;
        }
        let theme = cx.global::<Theme>();
        let pressed = &self.vim.pressed;
        let line = pressed.contains([':', '/', '?']);
        let (name, color) = match self.vim.state {
            State::Normal => (say!("Normal"), theme.muted),
            State::Insert => (say!("Insert"), theme.accent),
            State::Letters(..) => (say!("Visual"), theme.accent),
            State::Lines(..) => (say!("Visual line"), theme.accent),
        };
        let bar = div()
            .absolute()
            .left(ui(16.))
            .bottom(ui(8.))
            .px(ui(8.))
            .py(ui(3.))
            .flex()
            .items_center()
            .gap(ui(10.))
            .rounded(ui(7.))
            .text_size(ui(12.))
            .text_color(theme.muted);
        let bar = match line {
            true => bar
                .bg(theme.panel)
                .border_1()
                .border_color(theme.line)
                .shadow_md()
                .min_w(ui(280.))
                .px(ui(12.))
                .py(ui(7.))
                .text_size(ui(13.))
                .text_color(theme.text)
                .child(
                    div()
                        .flex()
                        .child(pressed.replace(' ', "\u{A0}"))
                        .child(div().w(px(1.5)).h(ui(16.)).bg(theme.accent)),
                ),
            false => bar
                .bg(theme.background.opacity(0.86))
                .child(spoken::aloud(
                    div().id("mode").text_color(color).child(name),
                    name,
                ))
                .children((!pressed.is_empty()).then(|| pressed.clone())),
        };
        Some(bar.into_any_element())
    }
}

fn comma() -> Key {
    Key {
        key: ',',
        g: false,
        to: None,
    }
}
