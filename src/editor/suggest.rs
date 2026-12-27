//! What is offered beside the cursor while typing: blocks after a slash, emoji after a
//! colon, and files and headings in a link that is being written.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{
    AnyElement, Context, HighlightStyle, MouseButton, Role, ScrollStrategy, SharedString,
    StyledText, UniformListScrollHandle, Window, anchored, deferred, div, point, prelude::*,
    uniform_list,
};

use super::Editor;
use crate::buffer::Selection;
use crate::commands::Command;
use crate::lang::{say, text, word};
use crate::md::{self, Kind, Markdown};
use crate::page::Mode;
use crate::theme::{Theme, ui};
use crate::{emoji, file, files, picker};

const ROW: f32 = 30.;

pub struct Suggest {
    /// Where what was typed for it starts, which is replaced.
    from: usize,
    /// What closes the link it is in.
    close: Option<&'static str>,
    rows: Vec<Row>,
    at: usize,
    scroll: UniformListScrollHandle,
}

#[derive(Clone)]
struct Row {
    sign: SharedString,
    title: String,
    detail: String,
    lit: Vec<usize>,
    put: Put,
}

#[derive(Clone)]
enum Put {
    /// Lines, with the cursor where `§` is.
    Block(&'static str),
    Run(Command),
    Text(String),
}

/// The files that a link can lead to, and the folder they were looked for in.
pub type Names = Rc<(PathBuf, Vec<PathBuf>)>;

const BLOCKS: &[(&str, &str, &str, Put)] = &[
    ("H1", text!("Heading 1"), "", Put::Run(Command::Heading1)),
    ("H2", text!("Heading 2"), "", Put::Run(Command::Heading2)),
    ("H3", text!("Heading 3"), "", Put::Run(Command::Heading3)),
    ("•", text!("Bullet list"), "", Put::Block("- §")),
    ("1.", text!("Numbered list"), "", Put::Block("1. §")),
    (
        "☑",
        text!("Checklist"),
        text!("tasks to do"),
        Put::Block("- [ ] §"),
    ),
    ("❝", text!("Quote"), "", Put::Block("> §")),
    ("{ }", text!("Code block"), "", Put::Block("```\n§\n```")),
    (
        "▦",
        text!("Table"),
        "",
        Put::Block(
            "| §    |     |     |\n| --- | --- | --- |\n|     |     |     |\n|     |     |     |",
        ),
    ),
    (
        "—",
        text!("Rule"),
        text!("a line across"),
        Put::Block("---\n\n§"),
    ),
    (
        "i",
        text!("Note"),
        text!("callout"),
        Put::Block("> [!NOTE]\n> §"),
    ),
    (
        "i",
        text!("Tip"),
        text!("callout"),
        Put::Block("> [!TIP]\n> §"),
    ),
    (
        "!",
        text!("Important"),
        text!("callout"),
        Put::Block("> [!IMPORTANT]\n> §"),
    ),
    (
        "!",
        text!("Warning"),
        text!("callout"),
        Put::Block("> [!WARNING]\n> §"),
    ),
    (
        "!",
        text!("Caution"),
        text!("callout"),
        Put::Block("> [!CAUTION]\n> §"),
    ),
    (
        "▤",
        text!("Table of contents"),
        "",
        Put::Run(Command::Contents),
    ),
    ("↗", text!("Link"), "", Put::Run(Command::Link)),
    ("▣", text!("Picture"), "", Put::Block("![](§)")),
    (
        "∑",
        text!("Math"),
        text!("formula"),
        Put::Block("$$\n§\n$$"),
    ),
    ("H4", text!("Heading 4"), "", Put::Run(Command::Heading4)),
    ("H5", text!("Heading 5"), "", Put::Run(Command::Heading5)),
    ("H6", text!("Heading 6"), "", Put::Run(Command::Heading6)),
];

/// What is being typed before the cursor, and where it starts in the line.
#[derive(Debug, PartialEq)]
enum Typing<'a> {
    Block(&'a str),
    Emoji(&'a str),
    /// In `[[ ]]`, or else in a link's brackets.
    File {
        typed: &'a str,
        wiki: bool,
        picture: bool,
    },
    /// In a file, or in this one if that is empty.
    Heading {
        file: &'a str,
        typed: &'a str,
        wiki: bool,
    },
}

fn typing(line: &str, at: usize) -> Option<(usize, Typing<'_>)> {
    let before = &line[..at];
    let start = md::marks(line).text.min(at);
    if let Some(typed) = before[start..].strip_prefix('/')
        && typed.chars().all(|c| c.is_alphanumeric() || c == ' ')
        && !typed.starts_with(' ')
        && line[at..].trim().is_empty()
    {
        return Some((start, Typing::Block(typed)));
    }
    let link = |from: usize, wiki: bool, picture: bool| {
        let typed = &before[from..];
        Some(match typed.split_once('#') {
            Some((file, typed)) => {
                let from = at - typed.len();
                (from, Typing::Heading { file, typed, wiki })
            }
            None => (
                from,
                Typing::File {
                    typed,
                    wiki,
                    picture,
                },
            ),
        })
    };
    if let Some(open) = before.rfind("[[")
        && !before[open..].contains([']', '|'])
    {
        return link(open + 2, true, before[..open].ends_with('!'));
    }
    if let Some(open) = before.rfind("](")
        && !before[open..].contains([')', ' '])
        && !before[open..].contains("://")
    {
        let picture = before[..open]
            .rfind('[')
            .is_some_and(|i| before[..i].ends_with('!'));
        return link(open + 2, false, picture);
    }
    let colon = before.rfind(':')?;
    let typed = &before[colon + 1..];
    let free = !before[..colon].ends_with(|c: char| c.is_alphanumeric() || c == ':' || c == '/');
    (free && typed.len() > 1 && typed.chars().all(emoji::in_name))
        .then_some((colon, Typing::Emoji(typed)))
}

/// The way from a folder to a file, as links have it.
fn way(from: &Path, to: &Path) -> String {
    let (mut here, mut there) = (from.components().peekable(), to.components().peekable());
    while here.peek().is_some() && here.peek() == there.peek() {
        here.next();
        there.next();
    }
    let up = here.map(|_| "..".to_owned());
    let down = there.map(|c| c.as_os_str().to_string_lossy().into_owned());
    up.chain(down).collect::<Vec<_>>().join("/")
}

/// The best ones first, and all of them if nothing was typed.
fn best(typed: &str, rows: impl Iterator<Item = Row>, most: usize) -> Vec<Row> {
    let mut found: Vec<(i32, Row)> = rows
        .filter_map(|mut row| {
            let (score, lit, _) = picker::fits(typed, &row.title, &row.detail)?;
            row.lit = lit;
            // A shorter one is nearer to what was typed.
            let begins = row.title.get(..typed.len());
            let begins = begins.is_some_and(|t| t.eq_ignore_ascii_case(typed)) as i32;
            Some((score * 100 - row.title.len() as i32 + begins * 10_000, row))
        })
        .collect();
    if !typed.trim().is_empty() {
        found.sort_by_key(|(score, _)| -score);
    }
    found.truncate(most);
    found.into_iter().map(|(_, row)| row).collect()
}

impl Editor {
    /// Offers what fits what is being typed, or nothing.
    pub(super) fn suggest(&mut self, cx: &mut Context<Self>) {
        self.suggest = None;
        let head = self.selection.head;
        let kind = self.kind(head, cx);
        let raw = matches!(
            kind,
            Some(Kind::Code { .. } | Kind::Html | Kind::FrontMatter)
        );
        let document = self.document.read(cx);
        if raw || !self.selection.is_empty() || document.language().is_some() {
            return;
        }
        let buffer = &document.buffer;
        let line = buffer.line(buffer.line_of(head));
        let text = &buffer.text()[line.clone()];
        let Some((from, typing)) = typing(text, head - line.start) else {
            self.quiet = None;
            return;
        };
        let from = line.start + from;
        // Escape was pressed for this one.
        if self.quiet == Some(from) {
            return;
        }
        self.quiet = None;
        let row = |sign: &str, title: String, detail: String, put: Put| Row {
            sign: sign.to_owned().into(),
            title,
            detail,
            lit: Vec::new(),
            put,
        };
        let folder = document.path.as_deref().and_then(Path::parent);
        let close = match &typing {
            Typing::File { wiki, .. } | Typing::Heading { wiki, .. } => {
                Some(if *wiki { "]]" } else { ")" })
            }
            _ => None,
        };
        let rows = match typing {
            Typing::Block(typed) => {
                let blocks = BLOCKS.iter().map(|(sign, title, detail, put)| {
                    row(sign, word(title).into(), word(detail).into(), put.clone())
                });
                best(typed, blocks, 30)
            }
            Typing::Emoji(typed) => {
                let all = emoji::ALL.iter().map(|(name, sign)| {
                    let put = Put::Text((*sign).to_owned());
                    row(sign, (*name).to_owned(), String::new(), put)
                });
                best(typed, all, 40)
            }
            Typing::File {
                typed,
                wiki,
                picture,
            } => {
                let typed = typed.to_owned();
                let Some(names) = self.names(cx) else {
                    return;
                };
                let document = self.document.read(cx);
                let folder = document.path.as_deref().and_then(Path::parent);
                let (root, paths) = &*names;
                let paths = paths.iter().filter(|p| {
                    files::is_picture(p) == picture && document.path.as_ref() != Some(*p)
                });
                let rows = paths.map(|path| {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let inside = path.parent().and_then(|p| p.strip_prefix(root).ok());
                    let inside = inside.map_or(String::new(), |p| p.to_string_lossy().into());
                    let to = match folder {
                        Some(folder) => way(folder, path),
                        None => path.to_string_lossy().into_owned(),
                    };
                    let put = match wiki {
                        true => to.strip_suffix(".md").unwrap_or(&to).to_owned(),
                        false => file::to_link(&to),
                    };
                    row("", name.into_owned(), inside, Put::Text(put))
                });
                best(&typed, rows, 60)
            }
            Typing::Heading { file, typed, wiki } => {
                let headings = if file.is_empty() {
                    document.markdown.headings(buffer.text())
                } else {
                    let path = folder.unwrap_or(Path::new("")).join(file::from_link(file));
                    let note = path.with_added_extension("md");
                    let path = [path, note].into_iter().find(|p| p.is_file());
                    let text = path.and_then(|p| file::read(&p).ok()).map(|(text, _)| text);
                    let text = text.filter(|t| t.len() < 2_000_000).unwrap_or_default();
                    Markdown::new(&text).headings(&text)
                };
                let rows = headings.into_iter().map(|heading| {
                    let put = match wiki {
                        true => heading.text.clone(),
                        false => md::anchor(&heading.text),
                    };
                    let sign = format!("H{}", heading.level);
                    row(&sign, heading.text, String::new(), Put::Text(put))
                });
                best(typed, rows, 200)
            }
        };
        if !rows.is_empty() {
            self.suggest = Some(Suggest {
                from,
                close,
                rows,
                at: 0,
                scroll: UniformListScrollHandle::new(),
            });
        }
        cx.notify();
    }

    /// The files there are. They are looked for the first time that they are needed, and
    /// again when a new link is begun.
    fn names(&mut self, cx: &mut Context<Self>) -> Option<Names> {
        let head = self.selection.head;
        let begun = self.document.read(cx).buffer.text()[..head].ends_with(['[', '(']);
        if self.names.is_none() || begun && self.naming.is_none() {
            let folder = self
                .document
                .read(cx)
                .path
                .as_deref()
                .and_then(Path::parent);
            let root = self.root.clone().or_else(|| folder.map(Path::to_owned))?;
            let look = cx.background_executor().spawn(async move {
                let found = files::linkable(&root, 20_000);
                (root, found)
            });
            self.naming = Some(cx.spawn(async move |this, cx| {
                let found = look.await;
                let _ = this.update(cx, |this, cx| {
                    this.naming = None;
                    this.names = Some(Rc::new(found));
                    this.renew = true;
                    cx.notify();
                });
            }));
        }
        self.names.clone()
    }

    /// Whether a command was for what is offered.
    pub(super) fn run_suggest(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(suggest) = &mut self.suggest else {
            return false;
        };
        let count = suggest.rows.len();
        match command {
            Command::Down => suggest.at = (suggest.at + 1) % count,
            Command::Up => suggest.at = (suggest.at + count - 1) % count,
            Command::Newline | Command::Indent => {
                let at = suggest.at;
                self.accept(at, window, cx);
                return true;
            }
            _ => return false,
        }
        suggest
            .scroll
            .scroll_to_item(suggest.at, ScrollStrategy::Nearest);
        cx.notify();
        true
    }

    /// Puts away what is offered. False if nothing is.
    pub(super) fn no_suggest(&mut self, cx: &mut Context<Self>) -> bool {
        let shown = self.suggest.take();
        self.quiet = shown.as_ref().map(|s| s.from).or(self.quiet);
        cx.notify();
        shown.is_some()
    }

    fn accept(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(suggest) = self.suggest.take() else {
            return;
        };
        let range = suggest.from..self.selection.head;
        match suggest.rows[at].put.clone() {
            Put::Run(command) => {
                self.replace(range, "", false, window, cx);
                self.run(command, window, cx);
            }
            Put::Block(block) => {
                let buffer = &self.document.read(cx).buffer;
                let line = buffer.line(buffer.line_of(range.start));
                let goes_on = md::marks(&buffer.text()[line]).goes_on;
                let new = block.replace('\n', &format!("{}{goes_on}", buffer.eol));
                let to = new.find('§').unwrap_or(new.len());
                let new = new.replace('§', "");
                let after = Selection::at(range.start + to);
                self.edit(vec![(range, new)], after, false, window, cx);
            }
            Put::Text(mut new) => {
                let text = self.document.read(cx).buffer.text();
                // The link is closed, too, or left if it already was.
                if let Some(close) = suggest.close {
                    if text[range.end..].starts_with(close) {
                        let to = Selection::at(range.start + new.len() + close.len());
                        return self.edit(vec![(range, new)], to, false, window, cx);
                    }
                    new += close;
                }
                self.replace(range, &new, false, window, cx);
            }
        }
    }

    /// Makes an emoji of a name whose last colon was just typed.
    pub(super) fn name_emoji(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let head = self.selection.head;
        let raw = matches!(
            self.kind(head, cx),
            Some(Kind::Code { .. } | Kind::Html | Kind::FrontMatter)
        );
        let document = self.document.read(cx);
        let text = document.buffer.text();
        let line = document.buffer.line(document.buffer.line_of(head));
        let before = &text[line.start..head];
        let Some(open) = before.strip_suffix(':').and_then(|b| b.rfind(':')) else {
            return false;
        };
        // An odd number of ticks before it: this is inside code.
        let code = before[..open].matches('`').count() % 2 == 1;
        let Some((_, sign)) = emoji::at_start(&before[open..]) else {
            return false;
        };
        if raw || code || document.language().is_some() || self.mode == Mode::Source {
            return false;
        }
        self.replace(line.start + open..head, sign, false, window, cx);
        true
    }

    /// What the choice that Enter takes says, which it is and of how many.
    pub(super) fn suggest_said(&self) -> Option<(String, usize, usize)> {
        let suggest = self.suggest.as_ref()?;
        let row = suggest.rows.get(suggest.at)?;
        let said = format!("{} {}", row.title, row.detail).trim().to_owned();
        Some((said, suggest.at, suggest.rows.len()))
    }

    pub(super) fn suggestions(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let suggest = self.suggest.as_ref()?;
        let at = self.window_position(suggest.from)?;
        let theme = cx.global::<Theme>();
        let count = suggest.rows.len();
        let wide = suggest
            .rows
            .iter()
            .map(|r| r.title.len() + r.detail.len())
            .max();
        let wide = (wide.unwrap_or(0) as f32 * 7.4 + 74.).clamp(210., 420.);
        let tall = ROW * count.min(8) as f32;
        let rows = cx.processor(|this: &mut Self, range: Range<usize>, _, cx| {
            let count = this.suggest.as_ref().map_or(0, |s| s.rows.len());
            let range = range.start..range.end.min(count);
            range.map(|i| this.suggestion(i, cx)).collect::<Vec<_>>()
        });
        let list = uniform_list("suggestions", count, rows)
            .track_scroll(&suggest.scroll)
            .h(ui(tall));
        let card = div()
            .id("suggest")
            .role(Role::ListBox)
            .aria_label(say!("Suggestions"))
            .occlude()
            .w(ui(wide))
            .p(ui(5.))
            .rounded(ui(10.))
            .bg(theme.panel)
            .border_1()
            .border_color(theme.line)
            .shadow_lg()
            .text_size(ui(12.5))
            .font_family("Inter")
            .child(list);
        let below = point(at.left() - ui(12.), at.bottom() + ui(6.));
        // Where there is no room below, it goes above the line instead of over it.
        let room = self.bounds.bottom() - below.y;
        let above = room < ui(tall + 24.) && at.top() - self.bounds.top() > room;
        let place = match above {
            true => anchored()
                .anchor(gpui::Anchor::BottomLeft)
                .position(point(below.x, at.top() - ui(6.))),
            false => anchored().position(below),
        };
        let place = place.snap_to_window_with_margin(ui(10.)).child(card);
        Some(deferred(place).with_priority(1).into_any_element())
    }

    fn suggestion(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (muted, hover, accent) = (theme.muted, theme.hover, theme.accent);
        let Some(suggest) = &self.suggest else {
            return div().into_any_element();
        };
        let row = &suggest.rows[i];
        let style = HighlightStyle {
            color: Some(accent),
            ..Default::default()
        };
        let lit = row.lit.iter().map(|at| {
            let len = row.title[*at..].chars().next().map_or(1, char::len_utf8);
            (*at..*at + len, style)
        });
        let title = StyledText::new(row.title.clone()).with_highlights(lit.collect::<Vec<_>>());
        div()
            .id(i)
            .role(Role::ListBoxOption)
            .aria_label(row.title.clone())
            .aria_selected(i == suggest.at)
            .h(ui(ROW))
            .w_full()
            .px(ui(8.))
            .flex()
            .items_center()
            .gap(ui(8.))
            .rounded(ui(6.))
            .when(i == suggest.at, |d| d.bg(hover))
            .hover(move |d| d.bg(hover))
            .when(!row.sign.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .w(ui(22.))
                        .text_center()
                        .text_color(muted)
                        .child(row.sign.clone()),
                )
            })
            .child(div().flex_none().child(title))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(muted)
                    .child(row.detail.clone()),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    window.prevent_default();
                    this.accept(i, window, cx);
                }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_says_what_to_offer() {
        let at_end = |line: &'static str| typing(line, line.len());
        assert_eq!(at_end("/ta"), Some((0, Typing::Block("ta"))));
        assert_eq!(at_end("> - /"), Some((4, Typing::Block(""))));
        assert_eq!(at_end("a /ta"), None);
        assert_eq!(at_end("/usr/bin"), None);
        assert_eq!(at_end("well :smi"), Some((5, Typing::Emoji("smi"))));
        assert_eq!(at_end("at 10:30"), None);
        assert_eq!(at_end("a::b"), None);
        let file = |typed, wiki, picture| Typing::File {
            typed,
            wiki,
            picture,
        };
        assert_eq!(at_end("see [[tr"), Some((6, file("tr", true, false))));
        assert_eq!(at_end("[[a]] b"), None);
        assert_eq!(at_end("a [b](c"), Some((6, file("c", false, false))));
        assert_eq!(at_end("![b](c"), Some((5, file("c", false, true))));
        assert_eq!(at_end("[b](https://a"), None);
        let heading = Typing::Heading {
            file: "a.md",
            typed: "t",
            wiki: false,
        };
        assert_eq!(at_end("[b](a.md#t"), Some((9, heading)));
    }

    #[test]
    fn a_link_goes_by_folders() {
        let way = |from, to| way(Path::new(from), Path::new(to));
        assert_eq!(way("/a/b", "/a/b/c.md"), "c.md");
        assert_eq!(way("/a/b", "/a/c/d.md"), "../c/d.md");
    }
}
