//! Looking through many files at once: every file in the folder, or the ones that are
//! open, where what was found can be replaced, one tick at a time.

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    HighlightStyle, Role, ScrollStrategy, SharedString, StyledText, Subscription, Task, Toggled,
    UniformListScrollHandle, WeakEntity, Window, div, prelude::*, svg, uniform_list,
};

use crate::buffer::Selection;
use crate::commands::{Command, Run};
use crate::document::{self, Document};
use crate::field::{Changed, Field};
use crate::files;
use crate::find::{boxed, button, made, places};
use crate::regex::{Regex, filled};
use crate::spoken::{Offer, aloud};
use crate::theme::{Theme, ui};

/// More than this are too many to read.
const MOST: usize = 5000;
const LARGEST: u64 = 4_000_000;
const ROW: f32 = 26.;

pub enum Event {
    /// To a match in a file, or in an open document that has none.
    Go(Option<PathBuf>, WeakEntity<Document>, Range<usize>),
    Tell(String),
    Leave,
}

impl EventEmitter<Event> for Search {}

struct Hit {
    range: Range<usize>,
    /// From 0.
    line: usize,
    /// A part of its line, and where the match is in that.
    shown: SharedString,
    lit: Range<usize>,
    ticked: bool,
}

struct Group {
    name: SharedString,
    path: Option<PathBuf>,
    /// If it is open, with the version of its text that was searched.
    document: WeakEntity<Document>,
    version: usize,
    hits: Vec<Hit>,
}

pub struct Search {
    folder: PathBuf,
    /// Only the open files, to replace in them.
    open: bool,
    field: Entity<Field>,
    with: Entity<Field>,
    regex: bool,
    wrong: Option<String>,
    groups: Vec<Group>,
    /// The groups that are folded up.
    folded: HashSet<usize>,
    /// Rows, as a group and one of its matches.
    rows: Vec<(usize, Option<usize>)>,
    at: usize,
    searching: Option<Task<()>>,
    /// What is listed was edited, so it is looked up again, and what isn't ticked stays so.
    again: bool,
    scroll: UniformListScrollHandle,
    _changes: Subscription,
}

/// The text to look through.
enum Source {
    File(PathBuf),
    Open(Option<PathBuf>, String, WeakEntity<Document>, usize, String),
}

/// The line a match is in, cut to what is around it.
fn hit(text: &str, range: Range<usize>, line: usize) -> Hit {
    let start = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let indent = text[start..range.start].len() - text[start..range.start].trim_start().len();
    let start = start + indent;
    let mut from = start;
    if range.start - start > 26 {
        from = text.floor_char_boundary(range.start - 20);
        from += text[from..range.start].find(' ').map_or(0, |i| i + 1);
    }
    let end = text[range.start..]
        .find('\n')
        .map_or(text.len(), |i| range.start + i);
    let to = text
        .floor_char_boundary(end.min(range.start + 160))
        .max(range.start);
    let before = if from > start { "…" } else { "" };
    let shown = format!("{before}{}", text[from..to].trim_end().replace('\t', " "));
    let lit = range.start - from + before.len()..range.end.min(to) - from + before.len();
    let lit = lit.start.min(shown.len())..lit.end.min(shown.len());
    Hit {
        range,
        line,
        shown: shown.into(),
        lit,
        ticked: true,
    }
}

fn look(source: Source, regex: &Regex, folder: &Path, room: usize) -> Option<Group> {
    let (path, name, document, version, text) = match source {
        Source::Open(path, name, document, version, text) => (path, name, document, version, text),
        Source::File(path) => {
            let size = std::fs::metadata(&path).ok()?.len();
            let (text, _) = (size < LARGEST).then(|| crate::file::read(&path).ok())??;
            let name = path.strip_prefix(folder).unwrap_or(&path);
            let name = name.to_string_lossy().into_owned();
            (Some(path), name, WeakEntity::new_invalid(), 0, text)
        }
    };
    let (mut line, mut counted) = (0, 0);
    let hits = places(regex, &text).into_iter().take(room).map(|range| {
        line += text[counted..range.start].matches('\n').count();
        counted = range.start;
        hit(&text, range, line)
    });
    let hits: Vec<Hit> = hits.collect();
    (!hits.is_empty()).then(|| Group {
        name: name.into(),
        path,
        document,
        version,
        hits,
    })
}

impl Search {
    pub fn new(folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| Field::new("", "Search", 13.5, cx));
        let with = cx.new(|cx| Field::new("", "Replace with", 13.5, cx));
        let changes = cx.subscribe_in(&field, window, |this, _, _: &Changed, _, cx| {
            this.search(true, cx)
        });
        Search {
            folder,
            open: false,
            field,
            with,
            regex: false,
            wrong: None,
            groups: Vec::new(),
            folded: HashSet::new(),
            rows: Vec::new(),
            at: 0,
            searching: None,
            again: false,
            scroll: UniformListScrollHandle::new(),
            _changes: changes,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn ask(
        &mut self,
        open: bool,
        folder: PathBuf,
        chosen: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        (self.open, self.folder) = (open, folder);
        self.field.update(cx, |field, cx| {
            if !chosen.is_empty() && !chosen.contains('\n') {
                field.set(chosen, cx);
            }
            field.select(0..field.text().len());
            cx.notify();
        });
        window.focus(&self.field.focus_handle(cx), cx);
        self.search(false, cx);
    }

    fn search(&mut self, typing: bool, cx: &mut Context<Self>) {
        self.wrong = None;
        self.again = false;
        let regex = match made(self.field.read(cx).text(), self.regex) {
            Ok(Some(regex)) => regex,
            other => {
                self.wrong = other.err();
                self.searching = None;
                self.found(Vec::new(), cx);
                return;
            }
        };
        let (open, folder) = (self.open, self.folder.clone());
        let documents = document::all(cx);
        self.searching = Some(cx.spawn(async move |this, cx| {
            if typing {
                let pause = Duration::from_millis(if open { 60 } else { 180 });
                cx.background_executor().timer(pause).await;
            }
            let sources = cx.update(|cx| {
                let source = |document: Entity<Document>| {
                    let (weak, document) = (document.downgrade(), document.read(cx));
                    let (path, buffer) = (document.path.clone(), &document.buffer);
                    let name = match path.as_ref().and_then(|p| p.strip_prefix(&folder).ok()) {
                        Some(path) => path.to_string_lossy().into_owned(),
                        None => document.name(),
                    };
                    let within = path.as_ref().is_some_and(|p| p.starts_with(&folder));
                    let text = buffer.text().to_owned();
                    let source = Source::Open(path, name, weak, buffer.version(), text);
                    (open && !document.is_told() || within).then_some(source)
                };
                documents.into_iter().filter_map(source).collect::<Vec<_>>()
            });
            let look = async move {
                let mut sources = sources;
                if !open {
                    let known = |path: &PathBuf| {
                        sources
                            .iter()
                            .any(|s| matches!(s, Source::Open(Some(p), ..) if p == path))
                    };
                    let mut files = files::under(&folder, 20_000);
                    files.retain(|path| !known(path));
                    sources.extend(files.into_iter().map(Source::File));
                }
                let mut groups: Vec<Group> = Vec::new();
                let mut room = MOST;
                for source in sources {
                    if let Some(group) = look(source, &regex, &folder, room) {
                        room -= group.hits.len();
                        groups.push(group);
                    }
                    if room == 0 {
                        break;
                    }
                }
                groups
            };
            let groups = cx.background_executor().spawn(look).await;
            let _ = this.update(cx, |this, cx| {
                this.searching = None;
                this.found(groups, cx);
            });
        }));
        cx.notify();
    }

    /// Looks again if a file that is listed was edited since.
    fn keep_up(&mut self, cx: &mut Context<Self>) {
        let edited = self.groups.iter().any(|group| {
            let document = group.document.upgrade();
            document.is_some_and(|d| d.read(cx).buffer.version() != group.version)
        });
        if edited && self.searching.is_none() {
            self.search(true, cx);
            self.again = true;
        }
    }

    fn found(&mut self, mut groups: Vec<Group>, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.again) {
            let off: HashSet<(SharedString, SharedString, usize)> = self
                .groups
                .iter()
                .flat_map(|g| g.hits.iter().map(move |h| (g, h)))
                .filter(|(_, h)| !h.ticked)
                .map(|(g, h)| (g.name.clone(), h.shown.clone(), h.lit.start))
                .collect();
            for group in &mut groups {
                for hit in &mut group.hits {
                    let same = (group.name.clone(), hit.shown.clone(), hit.lit.start);
                    hit.ticked = !off.contains(&same);
                }
            }
            self.groups = groups;
            self.fold(cx);
            self.at = self.at.min(self.rows.len().saturating_sub(1));
            return;
        }
        self.groups = groups;
        self.folded.clear();
        self.at = 0;
        self.fold(cx);
    }

    fn fold(&mut self, cx: &mut Context<Self>) {
        self.rows.clear();
        for (g, group) in self.groups.iter().enumerate() {
            self.rows.push((g, None));
            if !self.folded.contains(&g) {
                self.rows
                    .extend((0..group.hits.len()).map(|h| (g, Some(h))));
            }
        }
        cx.notify();
    }

    fn count(&self) -> usize {
        self.groups.iter().map(|g| g.hits.len()).sum()
    }

    fn go(&mut self, at: usize, cx: &mut Context<Self>) {
        self.at = at;
        match self.rows.get(at) {
            Some((g, Some(h))) => {
                let group = &self.groups[*g];
                let range = group.hits[*h].range.clone();
                cx.emit(Event::Go(group.path.clone(), group.document.clone(), range));
            }
            Some((g, None)) => {
                if !self.folded.remove(g) {
                    self.folded.insert(*g);
                }
                self.fold(cx);
            }
            None => {}
        }
        cx.notify();
    }

    fn tick(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some((g, h)) = self.rows.get(at).copied() else {
            return;
        };
        let hits = &mut self.groups[g].hits;
        match h {
            Some(h) => hits[h].ticked ^= true,
            None => {
                let on = !hits.iter().all(|h| h.ticked);
                hits.iter_mut().for_each(|h| h.ticked = on);
            }
        }
        cx.notify();
    }

    /// Replaces what is ticked. Each file can undo it, and none is saved.
    fn replace(&mut self, cx: &mut Context<Self>) {
        let Ok(Some(regex)) = made(self.field.read(cx).text(), self.regex) else {
            return;
        };
        let with = self.with.read(cx).text().to_owned();
        let (mut count, mut files) = (0, 0);
        for group in &self.groups {
            let Some(document) = group.document.upgrade() else {
                continue;
            };
            let ticked: Vec<_> = group.hits.iter().filter(|h| h.ticked).collect();
            let Some((first, last)) = ticked.first().zip(ticked.last()) else {
                continue;
            };
            let whole = first.range.start..last.range.end;
            let new = {
                let buffer = &document.read(cx).buffer;
                if buffer.version() != group.version {
                    // What is listed isn't what is there any more.
                    let name = document.read(cx).name();
                    cx.emit(Event::Tell(format!(
                        "{name} was edited since. Look through the list again."
                    )));
                    return self.search(false, cx);
                }
                let text = buffer.text();
                let mut new = String::new();
                let mut from = whole.start;
                for hit in &ticked {
                    new += &text[from..hit.range.start];
                    match regex.find(text, hit.range.start).filter(|_| self.regex) {
                        Some(found) => new += &filled(&with, text, &found, buffer.eol),
                        None => new += &with,
                    }
                    from = hit.range.end;
                }
                new
            };
            let at = Selection::at(whole.start);
            document.update(cx, |document, cx| {
                document.edit(vec![(whole, new)], at, at, false);
                cx.notify();
            });
            count += ticked.len();
            files += 1;
        }
        let s = |n: usize| if n == 1 { "" } else { "s" };
        cx.emit(Event::Tell(format!(
            "Replaced {count} in {files} file{}, not saved yet",
            s(files)
        )));
        self.search(false, cx);
    }

    fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.rows.len().saturating_sub(1);
        let to = match command {
            Command::Down => (self.at + 1).min(last),
            Command::Up => self.at.saturating_sub(1),
            Command::PageDown => (self.at + 12).min(last),
            Command::PageUp => self.at.saturating_sub(12),
            Command::Newline if self.with.focus_handle(cx).is_focused(window) => {
                return self.replace(cx);
            }
            Command::Newline => {
                // The first is a file's name, which isn't what is meant.
                let at = match self.rows.get(self.at) {
                    Some((_, None)) if self.at == 0 => 1,
                    _ => self.at,
                };
                return self.go(at, cx);
            }
            _ => return cx.propagate(),
        };
        self.at = to;
        self.scroll.scroll_to_item(to, ScrollStrategy::Nearest);
        let offer = (to < self.rows.len()).then(|| Offer {
            said: self.row_said(to).into(),
            at: to,
            count: self.rows.len(),
        });
        self.field.update(cx, |field, cx| field.offer(offer, cx));
        cx.notify();
    }

    fn row_said(&self, at: usize) -> String {
        let (g, h) = self.rows[at];
        let group = &self.groups[g];
        match h.map(|h| &group.hits[h]) {
            Some(hit) => format!("Line {}: {}", hit.line + 1, hit.shown),
            None => format!("{}, {} found", group.name, group.hits.len()),
        }
    }

    fn row(&self, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (text, muted, hover, accent) = (theme.text, theme.muted, theme.hover, theme.accent);
        let (page, found) = (theme.background, theme.yellow.opacity(0.3));
        let (g, h) = self.rows[at];
        let group = &self.groups[g];
        let ticked = match h {
            Some(h) => group.hits[h].ticked,
            None => group.hits.iter().all(|h| h.ticked),
        };
        let tick = self.open.then(|| {
            div()
                .id("tick")
                .role(Role::CheckBox)
                .aria_label("Replace here")
                .aria_toggled(Toggled::from(ticked))
                .flex_none()
                .size(ui(14.))
                .rounded(ui(4.))
                .flex()
                .items_center()
                .justify_center()
                .map(|d| match ticked {
                    true => d
                        .bg(accent)
                        .child(svg().path("icons/check.svg").size(ui(11.)).text_color(page)),
                    false => d.border_1().border_color(muted.opacity(0.6)),
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.tick(at, cx);
                }))
        });
        let row = div()
            .id(at)
            .role(Role::ListBoxOption)
            .aria_label(self.row_said(at))
            .aria_selected(at == self.at)
            .h(ui(ROW))
            .w_full()
            .px(ui(8.))
            .flex()
            .items_center()
            .gap(ui(7.))
            .rounded(ui(6.))
            .text_size(ui(12.5))
            .when(at == self.at, |d| d.bg(hover))
            .hover(move |d| d.bg(hover.opacity(0.6)))
            .children(tick)
            .on_click(cx.listener(move |this, _, _, cx| this.go(at, cx)));
        match h {
            None => row
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(group.name.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(ui(11.5))
                        .text_color(muted)
                        .child(group.hits.len().to_string()),
                )
                .into_any_element(),
            Some(h) => {
                let hit = &group.hits[h];
                let style = HighlightStyle {
                    color: Some(text),
                    background_color: Some(found),
                    ..Default::default()
                };
                let lit = (!hit.lit.is_empty()).then(|| (hit.lit.clone(), style));
                let shown = StyledText::new(hit.shown.clone()).with_highlights(lit);
                row.when(!self.open, |d| d.pl(ui(14.)))
                    .text_color(muted)
                    .child(div().flex_1().min_w_0().truncate().child(shown))
                    .child(
                        div()
                            .flex_none()
                            .text_size(ui(11.))
                            .text_color(muted.opacity(0.7))
                            .child((hit.line + 1).to_string()),
                    )
                    .into_any_element()
            }
        }
    }

    fn said(&self, cx: &App) -> String {
        let count = self.count();
        let s = |n: usize| if n == 1 { "" } else { "s" };
        if let Some(wrong) = &self.wrong {
            return wrong.clone();
        }
        if self.field.read(cx).text().is_empty() {
            return match self.open {
                true => "Looks through the files that are open".into(),
                false => format!(
                    "Looks through every file in {}",
                    self.folder
                        .file_name()
                        .unwrap_or(self.folder.as_os_str())
                        .to_string_lossy()
                ),
            };
        }
        match count {
            0 if self.searching.is_some() => "Looking…".into(),
            0 => "Nothing was found".into(),
            MOST => format!("The first {MOST}"),
            _ => {
                let files = self.groups.len();
                format!("{count} in {files} file{}", s(files))
            }
        }
    }
}

impl Focusable for Search {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl Render for Search {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keep_up(cx);
        let said = self.said(cx);
        let theme = cx.global::<Theme>();
        let ink = if self.wrong.is_some() {
            theme.red
        } else {
            theme.muted
        };
        let rows = cx.processor(|this: &mut Self, range: Range<usize>, _, cx| {
            let range = range.start..range.end.min(this.rows.len());
            range.map(|at| this.row(at, cx)).collect::<Vec<_>>()
        });
        let where_from = |name, word, open: bool, cx: &mut Context<Self>| {
            button(name, None, word, self.open == open, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.open = open;
                    this.search(false, cx);
                },
            ))
        };
        let ticked = self.groups.iter().flat_map(|g| &g.hits);
        let ticked = ticked.filter(|h| h.ticked).count();
        div()
            .id("search-panel")
            .role(Role::Search)
            .aria_label("Search in files")
            .size_full()
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, Run(c): &Run, window, cx| this.run(*c, window, cx)))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        cx.stop_propagation();
                        cx.emit(Event::Leave);
                    }
                    "tab" if this.open => {
                        cx.stop_propagation();
                        let in_with = this.with.focus_handle(cx).is_focused(window);
                        let to = if in_with { &this.field } else { &this.with };
                        window.focus(&to.focus_handle(cx), cx);
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .flex_none()
                    .p(ui(8.))
                    .flex()
                    .flex_col()
                    .gap(ui(6.))
                    .child(
                        div()
                            .flex()
                            .gap(ui(2.))
                            .child(where_from("folder", "Folder", false, cx))
                            .child(where_from("open", "Open files", true, cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(ui(4.))
                            .child(boxed(&self.field, cx))
                            .child(button("regex", None, ".*", self.regex, cx).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.regex = !this.regex;
                                    this.search(false, cx);
                                }),
                            )),
                    )
                    .when(self.open, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(ui(4.))
                                .child(boxed(&self.with, cx))
                                .child(
                                    button("replace", None, "Replace", ticked > 0, cx)
                                        .on_click(cx.listener(|this, _, _, cx| this.replace(cx))),
                                ),
                        )
                    })
                    .child(
                        aloud(div().id("said"), said.clone())
                            .px(ui(4.))
                            .text_size(ui(12.))
                            .text_color(ink)
                            .child(said),
                    ),
            )
            .child(
                uniform_list("found", self.rows.len(), rows)
                    .track_scroll(&self.scroll)
                    .px(ui(6.))
                    .flex_1()
                    .min_h_0(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_match_is_shown_with_what_is_around_it() {
        let text =
            "one\n\ttwo three\nthere is a very long line before the thing that é is meant\r\n";
        let regex = Regex::plain("t", true);
        let open = |text: &str| {
            let none = WeakEntity::new_invalid();
            Source::Open(None, "a".into(), none, 0, text.into())
        };
        let group = look(open(text), &regex, Path::new(""), 2).unwrap();
        let lines: Vec<_> = group.hits.iter().map(|h| (h.line, &*h.shown)).collect();
        assert_eq!(lines, [(1, "two three"), (1, "two three")]);
        assert_eq!(&group.hits[1].shown[group.hits[1].lit.clone()], "t");
        let group = look(open(text), &Regex::plain("meant", true), Path::new(""), 9).unwrap();
        let hit = &group.hits[0];
        assert_eq!(&*hit.shown, "…thing that é is meant");
        assert_eq!(&hit.shown[hit.lit.clone()], "meant");
        assert!(look(open(text), &Regex::plain("x", true), Path::new(""), 9).is_none());
    }
}
