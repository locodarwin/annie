//! The bar over a selection, and what is done to lines and with what is pasted.

use std::ops::Range;
use std::time::Duration;

use gpui::{
    AnyElement, Context, FontWeight, MouseButton, Role, Toggled, Window, anchored, deferred, div,
    point, prelude::*, px, svg,
};

use super::media::Taken;
use super::{Editor, Event, carried};
use crate::buffer::Selection;
use crate::commands::{self, Command};
use crate::contents;
use crate::lang::say;
use crate::md::{self, Kind, Span};
use crate::page::Mode;
use crate::settings::Settings;
use crate::theme::{Theme, ui};

/// A paragraph and the headings, by their level.
pub const HEADINGS: [Command; 7] = [
    Command::Paragraph,
    Command::Heading1,
    Command::Heading2,
    Command::Heading3,
    Command::Heading4,
    Command::Heading5,
    Command::Heading6,
];

/// The buttons of the bar; None is a line between them.
const TOOLS: &[Option<(Command, &str)>] = {
    use Command::*;
    &[
        Some((Bold, "B")),
        Some((Italic, "I")),
        Some((Strike, "S")),
        Some((Code, "icons/code.svg")),
        Some((Link, "icons/link.svg")),
        None,
        Some((Heading1, "H1")),
        Some((Heading2, "H2")),
        Some((Heading3, "H3")),
        None,
        Some((BulletList, "icons/list.svg")),
        Some((TaskList, "icons/task.svg")),
        Some((Quote, "icons/quote.svg")),
    ]
};

/// An address and nothing else.
fn is_address(text: &str) -> bool {
    let web = ["http://", "https://", "ftp://", "mailto:"];
    web.iter()
        .any(|w| text.starts_with(w) && text.len() > w.len())
        && !text.contains(|c: char| c.is_whitespace() || matches!(c, '<' | '>'))
}

/// What the toolbar shows of an editor, and of the place in it where the cursor is.
pub struct Here {
    /// How the document is shown.
    pub mode: Command,
    /// Whether it can be changed, and what is typed is markdown.
    pub marks: bool,
    /// What the text is: a heading, or a paragraph.
    pub kind: Command,
    /// What would be taken away again.
    pub on: Vec<Command>,
}

impl Editor {
    pub fn here(&self, cx: &gpui::App) -> Here {
        let document = self.document.read(cx);
        let buffer = &document.buffer;
        let mut here = Here {
            mode: self.place().0,
            marks: self.mode != Mode::Reading && document.language().is_none(),
            kind: Command::Paragraph,
            on: Vec::new(),
        };
        let range = self.selection.range();
        // Another view may have made the document shorter a moment ago.
        if !here.marks || buffer.text().get(range.clone()).is_none() {
            return here;
        }
        let text = buffer.text();
        for inline in document.markdown.around(text, &range) {
            here.on.extend(match inline.span {
                Span::Strong => Some(Command::Bold),
                Span::Emphasis => Some(Command::Italic),
                Span::Strike => Some(Command::Strike),
                Span::Code => Some(Command::Code),
                Span::Link(_) => Some(Command::Link),
                _ => None,
            });
        }
        match document.markdown.leaf_at(range.start).map(|(_, b)| &b.kind) {
            Some(Kind::Heading { level, .. }) => {
                here.kind = HEADINGS[*level as usize];
            }
            Some(Kind::Code { .. }) => {
                here.on.push(Command::CodeBlock);
                return here;
            }
            Some(Kind::Table { .. }) => here.on.push(Command::Table),
            _ => {}
        }
        let line = &text[buffer.line(buffer.line_of(range.start))];
        let marks = md::marks(line);
        let mark = &line[marks.last..marks.text];
        match mark.trim_start().as_bytes() {
            _ if marks.next.is_none() => {}
            _ if mark.contains('[') => here.on.push(Command::TaskList),
            [b'0'..=b'9', ..] => here.on.push(Command::NumberedList),
            _ => here.on.push(Command::BulletList),
        }
        if line.trim_start().starts_with('>') {
            here.on.push(Command::Quote);
        }
        here
    }

    /// Takes the marks away that are around the cursor, or from what is selected inside of
    /// them. False if there are none.
    pub(super) fn unmark(
        &mut self,
        mark: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let document = self.document.read(cx);
        let text = document.buffer.text();
        let range = self.selection.range();
        let around = document.markdown.around(text, &range);
        let found = around.iter().rfind(|i| match mark {
            "**" => i.span == Span::Strong,
            "*" => i.span == Span::Emphasis,
            "~~" => i.span == Span::Strike,
            _ => i.span == Span::Code,
        });
        let Some(found) = found else { return false };
        let (opens, closes) = (found.src.start..found.open, found.close..found.src.end);
        // At the end of what it marks, it means to go on without.
        if range.is_empty() && range.end == found.close {
            self.select(Selection::at(found.src.end), window, cx);
            return true;
        }
        let (mut opens, mut closes) = ((opens, String::new()), (closes, String::new()));
        if !range.is_empty() && range != found.src {
            // What isn't selected keeps its marks.
            let chosen = &text[range.clone()];
            let start = range.start + chosen.len() - chosen.trim_start().len();
            let end = range.start + chosen.trim_end().len();
            let before = &text[found.open..start.max(found.open)];
            let after = &text[end.max(found.open)..found.close];
            if !before.trim().is_empty() {
                let at = found.open + before.trim_end().len();
                opens = (at..at, text[found.close..found.src.end].to_owned());
            }
            if !after.trim().is_empty() {
                let at = found.close - after.trim_start().len();
                closes = (at..at, text[found.src.start..found.open].to_owned());
            }
        }
        let changes = vec![opens, closes];
        let after = carried(&changes, self.selection);
        self.edit(changes, after, false, window, cx);
        true
    }

    /// Asks for a picture, and puts it in as if it was dropped here.
    pub fn ask_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.read(cx).path.is_none() {
            // It says what to do first.
            return self.take(Vec::new(), window, cx);
        }
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(say!("Insert").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = paths.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    let all = paths.into_iter().map(Taken::File).collect();
                    this.take(all, window, cx)
                }
                Ok(Err(error)) => {
                    cx.emit(Event::Say(say!("Pictures can't be chosen: {error}", error)))
                }
                _ => {}
            });
        })
        .detach();
    }

    /// Shows the bar once the selection has stood for a moment.
    pub(super) fn show_tools(&mut self, pause: u64, cx: &mut Context<Self>) {
        self.tools = false;
        self.tooling = None;
        let document = self.document.read(cx);
        if self.selection.is_empty()
            || self.mode == Mode::Reading
            || document.language().is_some()
            || !cx.global::<Settings>().selection_bar
            || self.is_vim_on(cx)
        {
            return;
        }
        let text = &document.buffer.text()[self.selection.range()];
        if text.trim().is_empty() || self.selection.range().len() == document.buffer.len() {
            return;
        }
        self.tooling = Some(cx.spawn(async move |this, cx| {
            let pause = Duration::from_millis(pause);
            cx.background_executor().timer(pause).await;
            let _ = this.update(cx, |this, cx| {
                this.tooling = None;
                // While it is still being selected the bar would be in the way.
                match this.drag.is_some() {
                    true => this.show_tools(150, cx),
                    false => this.tools = true,
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn toolbar(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.tools || self.selection.is_empty() {
            return None;
        }
        let range = self.selection.range();
        let (first, last) = (
            self.window_position(range.start),
            self.window_position(range.end),
        );
        // Scrolled away from, it isn't in the way.
        let view = self.bounds;
        let within = |y| y > view.top() && y < view.bottom();
        let top = first.filter(|b| within(b.bottom()));
        let end = last.filter(|b| within(b.top()));
        let above = top.filter(|b| b.top() - view.top() > ui(44.));
        let left = |b: gpui::Bounds<gpui::Pixels>| match (first, last) {
            // One that goes on over rows is as wide as the text.
            (Some(a), Some(z)) if a.top() == z.top() => b.left(),
            _ => self.left().max(view.left() + ui(12.)),
        };
        let place = match (above, end) {
            (Some(b), _) => anchored()
                .anchor(gpui::Anchor::BottomLeft)
                .position(point(left(b) - ui(6.), b.top() - ui(7.))),
            (None, Some(b)) => anchored().position(point(left(b) - ui(6.), b.bottom() + ui(7.))),
            _ => return None,
        };
        let theme = cx.global::<Theme>();
        let (hover, line, text, accent) = (theme.hover, theme.line, theme.text, theme.accent);
        let here = self.here(cx);
        let lit = |command| here.on.contains(&command);
        let buttons = TOOLS.iter().enumerate().map(|(i, tool)| {
            let Some((command, sign)) = *tool else {
                let line = div().w(px(1.)).h(ui(16.)).mx(ui(3.)).bg(line);
                return line.into_any_element();
            };
            let ink = if lit(command) { accent } else { text };
            div()
                .id(i)
                .role(Role::Button)
                .aria_label(commands::info(command).title)
                .aria_toggled(Toggled::from(lit(command)))
                .size(ui(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(ui(6.))
                .text_color(ink)
                .hover(move |d| d.bg(hover))
                .map(|d| match command {
                    Command::Bold => d.font_weight(FontWeight::BOLD),
                    Command::Italic => d.italic(),
                    Command::Strike => d.line_through(),
                    _ => d.text_size(ui(12.5)).font_weight(FontWeight::MEDIUM),
                })
                .child(match sign.ends_with(".svg") {
                    true => svg()
                        .path(sign)
                        .size(ui(15.))
                        .text_color(ink)
                        .into_any_element(),
                    false => sign.into_any_element(),
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        window.prevent_default();
                        this.run(command, window, cx);
                        this.show_tools(1, cx);
                        this.tools = !this.selection.is_empty();
                    }),
                )
                .into_any_element()
        });
        let bar = div()
            .id("tools")
            .role(Role::Toolbar)
            .aria_label(say!("Format"))
            .occlude()
            .h(ui(36.))
            .px(ui(4.))
            .flex()
            .items_center()
            .gap(px(1.))
            .rounded(ui(10.))
            .bg(theme.panel)
            .border_1()
            .border_color(line)
            .shadow_lg()
            .text_size(ui(14.5))
            .font_family("Inter")
            .children(buttons.collect::<Vec<_>>());
        let place = place.snap_to_window_with_margin(ui(10.)).child(bar);
        Some(deferred(place).with_priority(1).into_any_element())
    }

    /// Makes the selected lines items of a list or a quote, or plain again if they all are.
    pub(super) fn mark_lines(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let buffer = &self.document.read(cx).buffer;
        let lines = self.lines(cx);
        let only = lines.len() == 1;
        let each = lines
            .map(|n| buffer.line(n))
            .map(|r| (r.start, &buffer.text()[r]));
        let each: Vec<_> = each.filter(|(_, t)| only || !t.trim().is_empty()).collect();
        let mut changes: Vec<(Range<usize>, String)> = Vec::new();
        if command == Command::Quote {
            let quoted = each.iter().all(|(_, t)| t.trim_start().starts_with('>'));
            for (start, text) in each {
                if quoted {
                    let at = start + text.len() - text.trim_start().len();
                    let len = 1 + text.trim_start()[1..].starts_with(' ') as usize;
                    changes.push((at..at + len, String::new()));
                } else {
                    changes.push((start..start, "> ".to_owned()));
                }
            }
        } else {
            let marked = |text: &str| {
                let marks = md::marks(text);
                match marks.next.is_some() {
                    true => marks.last..marks.text,
                    false => marks.text..marks.text,
                }
            };
            let is = |text: &str| {
                let mark = &text[marked(text)];
                let task = mark.contains('[');
                match command {
                    Command::TaskList => task,
                    Command::NumberedList => mark.starts_with(|c: char| c.is_ascii_digit()),
                    _ => mark.starts_with(['-', '*', '+']) && !task,
                }
            };
            let all = each.iter().all(|(_, text)| is(text));
            for (n, (start, text)) in each.iter().enumerate() {
                let old = marked(text);
                let new = match command {
                    _ if all => String::new(),
                    Command::TaskList => "- [ ] ".to_owned(),
                    Command::NumberedList => format!("{}. ", n + 1),
                    _ => "- ".to_owned(),
                };
                changes.push((start + old.start..start + old.end, new));
            }
        }
        let after = carried(&changes, self.selection);
        self.edit(changes, after, false, window, cx);
    }

    /// Puts fences around the selected lines, or takes them away from around the cursor.
    pub(super) fn fence(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.document.read(cx);
        let buffer = &document.buffer;
        let code = document.markdown.leaf_at(self.selection.range().start);
        let code = code.filter(|(_, b)| matches!(b.kind, Kind::Code { .. }));
        if let Some((top, block)) = code {
            let first = buffer.line_of(top + block.src.start);
            let last = buffer.line_of(top + block.src.end.max(block.src.start + 1) - 1);
            let fenced = |line: usize| {
                let text = &buffer.text()[buffer.line(line)];
                let text = text[md::marks(text).text..].trim();
                text.starts_with("```") || text.starts_with("~~~")
            };
            let mut changes = Vec::new();
            if fenced(first) {
                let line = buffer.line(first);
                let next = &buffer.text()[line.end..];
                let end = next.starts_with(buffer.eol) as usize * buffer.eol.len();
                changes.push((line.start..line.end + end, "".into()));
            }
            // With nothing inside, the first took the end of its line with it.
            if last > first && fenced(last) {
                let from = match last == first + 1 {
                    true => buffer.line(last).start,
                    false => buffer.line(last - 1).end,
                };
                changes.push((from..buffer.line(last).end, "".into()));
            }
            if changes.is_empty() {
                return;
            }
            let after = super::carried(&changes, self.selection);
            return self.edit(changes, after, false, window, cx);
        }
        let lines = self.lines(cx);
        let (start, end) = (
            buffer.line(lines.start).start,
            buffer.line(lines.end - 1).end,
        );
        let (eol, inside) = (buffer.eol, &buffer.text()[start..end]);
        // One more tick than there are in a row in it.
        let ticks = inside.split(|c| c != '`').map(str::len).max().unwrap_or(0);
        let fence = "`".repeat(3.max(ticks + 1));
        let opens = format!("{fence}{eol}");
        let by = opens.len();
        let changes = vec![(start..start, opens), (end..end, format!("{eol}{fence}"))];
        let after = Selection {
            anchor: self.selection.anchor + by,
            head: self.selection.head + by,
        };
        self.edit(changes, after, false, window, cx);
    }

    /// Puts a footnote at the cursor and goes to its text, at the end.
    pub(super) fn footnote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let buffer = &self.document.read(cx).buffer;
        let (text, eol) = (buffer.text(), buffer.eol);
        let free = (1..).find(|n| !text.contains(&format!("[^{n}]")));
        let sign = format!("[^{}]", free.unwrap_or(1));
        let at = self.selection.range().end;
        let gap = match text.trim_end_matches([' ', '\t']) {
            text if text.ends_with(&format!("{eol}{eol}")) => "".to_owned(),
            text if text.ends_with(eol) => eol.to_owned(),
            _ => format!("{eol}{eol}"),
        };
        let last = format!("{gap}{sign}: ");
        let end = text.len() + sign.len() + last.len();
        let changes = match at == text.len() {
            true => vec![(at..at, format!("{sign}{eol}{eol}{sign}: "))],
            false => vec![(at..at, sign), (text.len()..text.len(), last)],
        };
        let end = match changes.as_slice() {
            [(_, new)] => at + new.len(),
            _ => end,
        };
        self.edit(changes, Selection::at(end), false, window, cx);
    }

    /// Puts something on lines of its own, with the cursor where `§` is.
    pub(super) fn insert_block(
        &mut self,
        block: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let buffer = &self.document.read(cx).buffer;
        let line = buffer.line(buffer.line_of(self.selection.range().end));
        let text = &buffer.text()[line.clone()];
        let marks = md::marks(text);
        let goes_on = format!("{}{}", buffer.eol, marks.goes_on);
        let block = block.replace('\n', &goes_on);
        let (at, mut new) = match text[marks.text..].trim().is_empty() {
            true => (line.start + marks.text, block),
            false => {
                let blank = goes_on.trim_end_matches(' ');
                (line.end, format!("{blank}{goes_on}{block}"))
            }
        };
        // What comes after isn't a part of it.
        let next = &buffer.text()[line.end..];
        let next = next.strip_prefix(buffer.eol).unwrap_or(next);
        if !next.is_empty() && !next.starts_with(['\n', '\r']) {
            new += buffer.eol;
        }
        let to = new.find('§').unwrap_or(new.len());
        let new = new.replace('§', "");
        self.edit(
            vec![(at..at, new)],
            Selection::at(at + to),
            false,
            window,
            cx,
        );
    }

    /// Puts a table of contents here, or brings up to date the one that is there.
    pub(super) fn contents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.document.read(cx);
        let text = document.buffer.text();
        let headings = document.markdown.headings(text);
        match contents::found(text) {
            Some(_) => {
                let new = contents::renewed(text, &headings, document.buffer.eol);
                if let Some(change) = new {
                    let changes = vec![change];
                    let after = carried(&changes, self.selection);
                    self.edit(changes, after, false, window, cx);
                }
            }
            None => {
                let block = contents::made(&headings, document.buffer.eol);
                let block = block.replace("\r\n", "\n") + "\n\n§";
                self.insert_block(&block, window, cx)
            }
        }
    }

    /// Makes a link of the selected words, if what is pasted is an address.
    pub(super) fn paste_address(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (address, range) = (text.trim(), self.selection.range());
        let document = self.document.read(cx);
        let chosen = &document.buffer.text()[range.clone()];
        let raw = matches!(
            self.kind(range.start, cx),
            Some(Kind::Code { .. } | Kind::Html | Kind::FrontMatter)
        );
        if raw
            || document.language().is_some()
            || chosen.trim().is_empty()
            || chosen.contains(['\n', '[', ']'])
            || is_address(chosen.trim())
            || !is_address(address)
        {
            return false;
        }
        let address = address.replace('(', "%28").replace(')', "%29");
        self.replace(range, &format!("[{chosen}]({address})"), false, window, cx);
        true
    }

    /// Whether something is pasted as it is, wherever it comes from.
    fn takes_text(&self, text: &str, cx: &gpui::App) -> bool {
        let raw = matches!(
            self.kind(self.selection.range().start, cx),
            Some(Kind::Code { .. } | Kind::Html | Kind::FrontMatter)
        );
        raw || crate::clip::is_own(text)
            || self.document.read(cx).language().is_some()
            || self.for_cell(text, cx).is_some()
    }

    /// Pastes what comes from a page or a word processor as markdown, once the program it is
    /// from has said what it is. False if it is to be pasted as it is.
    pub(super) fn paste_page(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.takes_text(text, cx) {
            return false;
        }
        let path = self.document.read(cx).path.clone();
        let folder = cx.global::<crate::settings::Settings>().pictures.clone();
        let text = text.to_owned();
        let made = crate::sys::aside(move || {
            let made = crate::clip::html()
                .and_then(|html| crate::import::pasted(&html, &text, path.as_deref(), &folder));
            (made.or_else(|| crate::import::sheet(&text)), text)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (made, text) = made.await;
            let _ = this.update_in(cx, |this, window, cx| match made {
                Some(made) => this.put_blocks(&made, window, cx),
                None => this.paste(&text, window, cx),
            });
        })
        .detach();
        true
    }

    /// Puts markdown in place of the selection, with room around it if it is more than words.
    fn put_blocks(&mut self, made: &str, window: &mut Window, cx: &mut Context<Self>) {
        let range = self.selection.range();
        let text = self.document.read(cx).buffer.text();
        let blocks = made.contains("\n\n")
            || made.starts_with(['#', '|', '>', '-', '`'])
            || made.starts_with("1. ");
        let mut out = made.to_owned();
        if blocks {
            let gap = |breaks: usize| "\n".repeat(2usize.saturating_sub(breaks));
            let count = |s: &str| s.matches('\n').count();
            let before = &text[..range.start];
            let after = &text[range.end..];
            let lead = &before[before.trim_end_matches([' ', '\n', '\r']).len()..];
            let tail = &after[..after.len() - after.trim_start_matches([' ', '\n', '\r']).len()];
            if lead.len() < before.len() {
                out.insert_str(0, &gap(count(lead)));
            }
            if tail.len() < after.len() {
                out += &gap(count(tail));
            }
        }
        self.paste(&out, window, cx);
    }
}
