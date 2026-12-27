//! A list to choose from by typing a part of what is wanted.

use std::ops::Range;

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, HighlightStyle, Role,
    ScrollStrategy, SharedString, StyledText, UniformListScrollHandle, Window, div, prelude::*,
    uniform_list,
};

use crate::commands::{Command, Run};
use crate::field::{Changed, Field};
use crate::lang::say;
use crate::spoken::{Offer, aloud};
use crate::theme::{Theme, ui};

#[derive(Clone, Default)]
pub struct Choice {
    pub title: String,
    /// Shown after it, standing back, and matched too.
    pub detail: String,
    /// At the right.
    pub keys: String,
}

pub enum Event {
    /// The number of a choice, in the list as it was given.
    Chosen(usize),
    /// This one is under the cursor now.
    Over(usize),
    /// A number was typed, and chosen.
    Number(usize),
    /// Something else is to be done with this one.
    Also(usize, Command),
    Cancelled,
}

impl EventEmitter<Event> for Picker {}

struct Shown {
    choice: usize,
    title: Vec<usize>,
    detail: Vec<usize>,
}

pub struct Picker {
    field: Entity<Field>,
    choices: Vec<Choice>,
    shown: Vec<Shown>,
    at: usize,
    none: SharedString,
    scroll: UniformListScrollHandle,
    width: f32,
    /// Numbers up to this can be typed, which are lines.
    most: usize,
    number: Option<usize>,
    /// Said below the list.
    foot: Option<&'static str>,
    /// The commands that can be run on a choice.
    also: &'static [Command],
}

const ROW: f32 = 32.;

impl Picker {
    /// Takes less room, so that what is behind it can be seen.
    pub fn narrow(mut self) -> Self {
        self.width = 300.;
        self
    }

    /// Takes a line's number, too.
    pub fn with_lines(mut self, most: usize) -> Self {
        self.most = most;
        self
    }

    pub fn also(mut self, commands: &'static [Command], foot: &'static str) -> Self {
        (self.also, self.foot) = (commands, Some(foot));
        self
    }

    pub fn new(
        hint: &'static str,
        none: &'static str,
        choices: Vec<Choice>,
        at: usize,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| Field::new("", hint, 14.5, cx));
        cx.subscribe(&field, |this, _, _: &Changed, cx| this.filter(cx))
            .detach();
        let mut picker = Picker {
            width: 580.,
            most: 0,
            number: None,
            foot: None,
            also: &[],
            field,
            choices,
            shown: Vec::new(),
            at: 0,
            none: none.into(),
            scroll: UniformListScrollHandle::new(),
        };
        picker.filter(cx);
        picker.go(at, cx);
        picker
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let typed = self.field.read(cx).text().trim().to_owned();
        let number = typed.parse().ok().filter(|n| *n > 0 && self.most > 0);
        self.number = number.map(|n: usize| n.min(self.most));
        let choices = self.choices.iter().enumerate();
        let mut found: Vec<(i32, Shown)> = choices
            .filter_map(|(choice, c)| {
                let (score, title, detail) = fits(&typed, &c.title, &c.detail)?;
                let shown = Shown {
                    choice,
                    title,
                    detail,
                };
                Some((score, shown))
            })
            .collect();
        if !typed.is_empty() {
            found.sort_by_key(|(score, _)| -score);
        }
        self.shown = found.into_iter().map(|(_, s)| s).collect();
        self.go(0, cx);
    }

    fn go(&mut self, to: usize, cx: &mut Context<Self>) {
        self.at = to.min(self.shown.len().saturating_sub(1));
        self.scroll.scroll_to_item(self.at, ScrollStrategy::Nearest);
        if let Some(shown) = self.shown.get(self.at) {
            cx.emit(Event::Over(shown.choice));
        }
        self.tell(cx);
        cx.notify();
    }

    /// Tells a screen reader which one is under the cursor.
    fn tell(&mut self, cx: &mut Context<Self>) {
        let shown = self.shown.get(self.at);
        let offer = shown.map(|shown| Offer {
            said: self.said(shown.choice),
            at: self.at,
            count: self.shown.len(),
        });
        self.field.update(cx, |field, cx| field.offer(offer, cx));
    }

    fn said(&self, choice: usize) -> SharedString {
        let Choice {
            title,
            detail,
            keys,
        } = &self.choices[choice];
        let parts = [title, detail, keys].into_iter();
        let parts: Vec<&str> = parts.map(|p| p.trim()).filter(|p| !p.is_empty()).collect();
        parts.join(", ").into()
    }

    fn choose(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(shown) = self.shown.get(at) {
            cx.emit(Event::Chosen(shown.choice));
        }
    }

    fn run(&mut self, command: Command, cx: &mut Context<Self>) {
        let last = self.shown.len().saturating_sub(1);
        match command {
            Command::Down if self.at == last => self.go(0, cx),
            Command::Up if self.at == 0 => self.go(last, cx),
            Command::Down => self.go(self.at + 1, cx),
            Command::Up => self.go(self.at - 1, cx),
            Command::PageDown => self.go(self.at + 9, cx),
            Command::PageUp => self.go(self.at.saturating_sub(9), cx),
            Command::Top => self.go(0, cx),
            Command::Bottom => self.go(last, cx),
            Command::Newline => match self.number {
                Some(number) => cx.emit(Event::Number(number)),
                None => self.choose(self.at, cx),
            },
            command if self.also.contains(&command) => {
                if let Some(shown) = self.shown.get(self.at) {
                    cx.emit(Event::Also(shown.choice, command));
                }
            }
            _ => cx.propagate(),
        }
    }

    fn row(&self, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (muted, hover, accent) = (theme.muted, theme.hover, theme.accent);
        let shown = &self.shown[at];
        let choice = &self.choices[shown.choice];
        let lit = |text: &str, letters: &[usize]| {
            let style = HighlightStyle::color(accent);
            let next = |i: usize| i + text[i..].chars().next().map_or(1, char::len_utf8);
            let ranges = letters.iter().map(|i| (*i..next(*i), style));
            StyledText::new(text.to_owned()).with_highlights(ranges)
        };
        let key = |key: &str| {
            div()
                .px(ui(5.))
                .rounded(ui(4.))
                .bg(hover)
                .text_size(ui(11.5))
                .child(key.to_owned())
        };
        div()
            .id(at)
            .role(Role::ListBoxOption)
            .aria_label(self.said(shown.choice))
            .aria_selected(at == self.at)
            .aria_position_in_set(at)
            .aria_size_of_set(self.shown.len())
            .h(ui(ROW))
            .w_full()
            .px(ui(10.))
            .flex()
            .items_center()
            .gap(ui(10.))
            .rounded(ui(7.))
            .text_size(ui(14.))
            .when(at == self.at, |d| d.bg(hover))
            .child(div().flex_none().child(lit(&choice.title, &shown.title)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(ui(12.5))
                    .text_color(muted)
                    .child(lit(&choice.detail, &shown.detail)),
            )
            .child(
                div()
                    .flex()
                    .gap(ui(3.))
                    .text_color(muted)
                    .children(choice.keys.split_whitespace().map(key)),
            )
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.at != at {
                    this.at = at;
                    cx.emit(Event::Over(this.shown[at].choice));
                    this.tell(cx);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.choose(at, cx)))
            .into_any_element()
    }
}

/// How well the typed words fit, and the letters they fit at. Every word has to be found,
/// its letters in order.
pub fn fits(typed: &str, title: &str, detail: &str) -> Option<(i32, Vec<usize>, Vec<usize>)> {
    let (mut score, mut in_title, mut in_detail) = (0, Vec::new(), Vec::new());
    for word in typed.split_whitespace() {
        let (points, at) = match (fit(word, title), fit(word, detail)) {
            (Some(title), Some(detail)) if detail.0 > title.0 + 40 => (detail, &mut in_detail),
            (Some((points, letters)), _) => ((points + 30, letters), &mut in_title),
            (None, Some(detail)) => (detail, &mut in_detail),
            (None, None) => return None,
        };
        score += points.0;
        at.extend(points.1);
    }
    for letters in [&mut in_title, &mut in_detail] {
        letters.sort();
        letters.dedup();
    }
    Some((score, in_title, in_detail))
}

fn fit(word: &str, text: &str) -> Option<(i32, Vec<usize>)> {
    let folded = |c: char| c.to_lowercase().next().unwrap_or(c);
    let letters: Vec<(usize, char)> = text.char_indices().collect();
    let word: Vec<char> = word.chars().map(folded).collect();
    let starts = |i: usize| {
        i == 0 || {
            let (before, now) = (letters[i - 1].1, letters[i].1);
            !before.is_alphanumeric() || before.is_lowercase() && now.is_uppercase()
        }
    };
    let mut best: Option<(i32, Vec<usize>)> = None;
    for first in 0..letters.len() {
        if folded(letters[first].1) != word[0] {
            continue;
        }
        let (mut points, mut found, mut last) = (0, Vec::new(), first);
        let mut at = first;
        for (n, letter) in word.iter().enumerate() {
            let Some(next) = (at..letters.len()).find(|i| folded(letters[*i].1) == *letter) else {
                break;
            };
            points += match next {
                _ if starts(next) => 10,
                _ if n > 0 && next == last + 1 => 8,
                _ => -((next - last).min(8) as i32),
            };
            found.push(letters[next].0);
            last = next;
            at = next + 1;
        }
        if found.len() < word.len() {
            break;
        }
        points -= (first.min(20) + letters.len().min(100)) as i32 / 8;
        if best.as_ref().is_none_or(|(b, _)| points > *b) {
            best = Some((points, found));
        }
    }
    best
}

impl Focusable for Picker {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Under the bar, with the field over it and some room below.
        let most = window.viewport_size().height - ui(42. + 30. + 48.) - gpui::px(40.);
        let theme = cx.global::<Theme>();
        let (panel, line, muted) = (theme.panel, theme.line, theme.muted);
        let count = self.shown.len();
        let rows = cx.processor(|this: &mut Self, range: Range<usize>, _, cx| {
            range.map(|at| this.row(at, cx)).collect::<Vec<_>>()
        });
        div()
            .id("picker")
            .role(Role::Dialog)
            .aria_label(self.field.read(cx).hint())
            .w(ui(self.width))
            .max_w_full()
            .rounded(ui(12.))
            .bg(panel)
            .border_1()
            .border_color(line)
            .shadow_lg()
            .overflow_hidden()
            .occlude()
            .on_action(cx.listener(|this, Run(command): &Run, _, cx| this.run(*command, cx)))
            .on_key_down(cx.listener(|_, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    cx.emit(Event::Cancelled);
                }
            }))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(Event::Cancelled)))
            .child(
                div()
                    .px(ui(16.))
                    .py(ui(12.))
                    .border_b_1()
                    .border_color(line)
                    .child(self.field.clone()),
            )
            .map(|d| match count {
                _ if self.number.is_some() => d.child(
                    div()
                        .p(ui(16.))
                        .text_size(ui(14.))
                        .child(say!("Line {line}", line = self.number.unwrap_or(1))),
                ),
                0 => d.child(
                    aloud(div().id("none"), self.none.clone())
                        .p(ui(16.))
                        .text_size(ui(12.5))
                        .text_color(muted)
                        .child(self.none.clone()),
                ),
                _ => d.child(
                    uniform_list("choices", count, rows)
                        .track_scroll(&self.scroll)
                        .h(ui(ROW * count.min(11) as f32 + 12.).min(most))
                        .p(ui(6.)),
                ),
            })
            .when_some(self.foot.filter(|_| count > 0), |d, foot| {
                d.child(
                    div()
                        .px(ui(16.))
                        .py(ui(8.))
                        .border_t_1()
                        .border_color(line)
                        .text_size(ui(12.))
                        .text_color(muted)
                        .child(foot),
                )
            })
    }
}
