//! The panel at the right: the document's headings, what links to it, the tags of the
//! folder, and earlier versions of the file.

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    HighlightStyle, Role, ScrollStrategy, SharedString, StyledText, Subscription, Task,
    UniformListScrollHandle, Window, div, prelude::*, svg, uniform_list,
};

use super::toolbar::tipped;
use crate::commands::{self, Command, Run};
use crate::diagram::{MONTHS, days};
use crate::diff::{diff, lines, plain};
use crate::document::{self, Document};
use crate::editor::Editor;
use crate::file::Stamp;
use crate::lang::{say, word};
use crate::notes::{self, Group, Notes, Seen};
use crate::outline::Outline;
use crate::settings::Settings;
use crate::sys;
use crate::theme::{Theme, ui};
use crate::versions::{self, Version};

const ROW: f32 = 27.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    Headings,
    Backlinks,
    Tags,
    Versions,
}

const VIEWS: [(View, &str); 4] = [
    (View::Headings, "icons/headings.svg"),
    (View::Backlinks, "icons/link.svg"),
    (View::Tags, "icons/tag.svg"),
    (View::Versions, "icons/clock.svg"),
];

impl View {
    pub fn command(self) -> Command {
        match self {
            View::Headings => Command::Headings,
            View::Backlinks => Command::Backlinks,
            View::Tags => Command::Tags,
            View::Versions => Command::Versions,
        }
    }

    pub fn of(command: Command) -> Option<View> {
        let mut views = VIEWS.iter().map(|(view, _)| *view);
        views.find(|view| view.command() == command)
    }

    fn title(self) -> &'static str {
        match self {
            View::Headings => say!("Headings"),
            View::Backlinks => say!("Links here"),
            View::Tags => say!("Tags"),
            View::Versions => say!("Versions"),
        }
    }
}

pub enum Event {
    /// To a place in a file.
    Go(PathBuf, Range<usize>),
    /// To compare the document with a version of it, and when that is from.
    Compare(PathBuf, String),
    Leave,
}

impl EventEmitter<Event> for Side {}

/// A version as it is listed, and how many lines it has that the one before it hasn't, and
/// the other way round.
struct Saved {
    version: Version,
    when: String,
    changed: Option<(usize, usize)>,
}

pub struct Side {
    pub view: View,
    pub outline: Entity<Outline>,
    document: Entity<Document>,
    folder: Option<PathBuf>,
    notes: Arc<Notes>,
    links: Vec<Group>,
    tags: Vec<Group>,
    saved: Vec<Saved>,
    /// The links that are folded up, and the tags that are not.
    folded: HashSet<SharedString>,
    unfolded: HashSet<SharedString>,
    /// A group and what is under it.
    rows: Vec<(usize, Option<usize>)>,
    at: usize,
    /// What the lists were made of, and whether that is over.
    seen: Option<(Option<PathBuf>, usize, Stamp)>,
    read: bool,
    reading: Option<Task<()>>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    _watch: Subscription,
}

/// When something was, as one would say it.
fn when(at: u64) -> String {
    let (t, now) = (sys::local(at / 1000), sys::now());
    let time = format!("{:02}:{:02}", t.hour, t.minute);
    let day = |t: &sys::Time| days(t.year.into(), t.month.into(), t.day.into());
    let month = word(MONTHS[(t.month as usize - 1) % 12]);
    match day(&now) - day(&t) {
        0 => say!("Today, {time}", time),
        1 => say!("Yesterday, {time}", time),
        _ if t.year == now.year => say!("{day} {month}, {time}", day = t.day, month, time),
        _ => say!(
            "{day} {month} {year}, {time}",
            day = t.day,
            month,
            year = t.year,
            time
        ),
    }
}

/// How many lines came and went between two texts.
fn changed(old: &str, new: &str) -> (usize, usize) {
    let bare = |text| lines(text).into_iter().map(plain).collect::<Vec<_>>();
    let hunks = diff(&bare(old), &bare(new)).into_iter();
    hunks.fold((0, 0), |(more, less), (a, b)| {
        (more + b.len(), less + a.len())
    })
}

fn saved(path: Option<&Path>) -> Vec<Saved> {
    /// Longer texts take too long to compare for a number.
    const LONGEST: usize = 400_000;
    let versions = path.map_or(Vec::new(), versions::of);
    let mut before: Option<String> = None;
    let mut out = Vec::new();
    for version in versions.into_iter().rev() {
        let text = versions::read(&version.file);
        let short = |text: &&String| text.len() < LONGEST;
        let pair = before
            .as_ref()
            .filter(short)
            .zip(text.as_ref().filter(short));
        out.push(Saved {
            when: when(version.at),
            changed: pair.map(|(old, new)| changed(old, new)),
            version,
        });
        before = text;
    }
    out.reverse();
    out
}

impl Side {
    pub fn new(
        editor: &Entity<Editor>,
        view: View,
        folder: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        let document = editor.read(cx).document.clone();
        let mut side = Side {
            view,
            outline: cx.new(|cx| Outline::new(editor, cx)),
            _watch: cx.observe(&document, |this, _, cx| this.follow(cx)),
            document,
            folder,
            notes: Arc::default(),
            links: Vec::new(),
            tags: Vec::new(),
            saved: Vec::new(),
            folded: HashSet::new(),
            unfolded: HashSet::new(),
            rows: Vec::new(),
            at: 0,
            seen: None,
            read: false,
            reading: None,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
        };
        side.look(false, cx);
        side
    }

    /// Another document is in front, or the folder is another.
    pub fn turn_to(
        &mut self,
        editor: &Entity<Editor>,
        folder: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.outline
            .update(cx, |outline, cx| outline.turn_to(editor, cx));
        let document = editor.read(cx).document.clone();
        if document == self.document && folder == self.folder {
            return self.follow(cx);
        }
        if folder != self.folder {
            (self.notes, self.tags) = (Arc::default(), Vec::new());
        }
        self._watch = cx.observe(&document, |this, _, cx| this.follow(cx));
        (self.document, self.folder) = (document, folder);
        self.links.clear();
        self.saved.clear();
        self.at = 0;
        self.read = false;
        self.fold(cx);
        self.look(false, cx);
    }

    pub fn show(&mut self, view: View, cx: &mut Context<Self>) {
        if self.view != view {
            self.view = view;
            self.at = 0;
            self.seen = None;
            self.read = false;
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
            self.fold(cx);
        }
        self.look(false, cx);
    }

    fn now(&self, cx: &App) -> (Option<PathBuf>, usize, Stamp) {
        let document = self.document.read(cx);
        let version = match self.view {
            View::Versions => 0,
            _ => document.buffer.version(),
        };
        (document.path.clone(), version, document.stamp)
    }

    /// The document was edited or saved.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if self.view != View::Headings && self.seen != Some(self.now(cx)) && self.reading.is_none()
        {
            self.look(true, cx);
        }
    }

    /// Reads again what the list is made of. `later` leaves time for more changes.
    pub fn look(&mut self, later: bool, cx: &mut Context<Self>) {
        if self.view == View::Headings {
            return;
        }
        let folder = self.folder.clone();
        self.reading = Some(cx.spawn(async move |this, cx| {
            if later {
                let pause = Duration::from_millis(500);
                cx.background_executor().timer(pause).await;
            }
            let work = this.update(cx, |this, cx| {
                this.seen = Some(this.now(cx));
                let path = this.document.read(cx).path.clone();
                let old = this.notes.clone();
                let mut open = Vec::new();
                if this.view != View::Versions
                    && let Some(folder) = &this.folder
                {
                    for document in document::all(cx) {
                        let (id, document) = (document.entity_id(), document.read(cx));
                        let within = |p: &&PathBuf| p.starts_with(folder);
                        let Some(path) = document.path.as_ref().filter(within) else {
                            continue;
                        };
                        if document.language().is_none() {
                            let seen = Seen::Open(id, document.buffer.version());
                            let text = (!notes::known(&old, path, &seen))
                                .then(|| document.buffer.text().to_owned());
                            open.push((path.clone(), seen, text));
                        }
                    }
                }
                (this.view, path, old, open)
            });
            let Ok((view, path, old, open)) = work else {
                return;
            };
            let read = cx.background_executor().spawn(async move {
                match folder.filter(|_| view != View::Versions) {
                    Some(folder) => {
                        let (notes, files) = notes::gather(&folder, &old, open);
                        let links = path.filter(|_| view == View::Backlinks);
                        let links = links.map(|p| notes::linking(&notes, &files, &folder, &p));
                        let tags = notes::tagged(&notes, &folder);
                        (Some(notes), links.unwrap_or_default(), tags, Vec::new())
                    }
                    None if view == View::Versions => {
                        (None, Vec::new(), Vec::new(), saved(path.as_deref()))
                    }
                    None => Default::default(),
                }
            });
            let (notes, links, tags, saved) = read.await;
            let _ = this.update(cx, |this, cx| {
                this.reading = None;
                this.read = true;
                if view != this.view {
                    return;
                }
                if let Some(notes) = notes {
                    this.notes = Arc::new(notes);
                }
                match view {
                    View::Versions => this.saved = saved,
                    View::Backlinks => (this.links, this.tags) = (links, tags),
                    _ => this.tags = tags,
                }
                this.fold(cx);
                // It went on meanwhile.
                this.follow(cx);
            });
        }));
    }

    fn groups(&self) -> &[Group] {
        match self.view {
            View::Backlinks => &self.links,
            View::Tags => &self.tags,
            _ => &[],
        }
    }

    fn is_open(&self, group: &Group) -> bool {
        match self.view {
            View::Tags => self.unfolded.contains(&group.name),
            _ => !self.folded.contains(&group.name),
        }
    }

    fn fold(&mut self, cx: &mut Context<Self>) {
        let mut rows = Vec::new();
        for (g, group) in self.groups().iter().enumerate() {
            rows.push((g, None));
            if self.is_open(group) {
                rows.extend((0..group.found.len()).map(|f| (g, Some(f))));
            }
        }
        if self.view == View::Versions {
            rows.extend((0..self.saved.len()).map(|v| (v, None)));
        }
        self.at = self.at.min(rows.len().saturating_sub(1));
        self.rows = rows;
        cx.notify();
    }

    fn go(&mut self, at: usize, cx: &mut Context<Self>) {
        self.at = at;
        let Some((g, found)) = self.rows.get(at).copied() else {
            return;
        };
        if self.view == View::Versions {
            let saved = &self.saved[g];
            cx.emit(Event::Compare(
                saved.version.file.clone(),
                saved.when.clone(),
            ));
        } else if let Some(found) = found {
            let found = &self.groups()[g].found[found];
            cx.emit(Event::Go(found.path.clone(), found.hit.range.clone()));
        } else {
            let name = self.groups()[g].name.clone();
            let set = match self.view {
                View::Tags => &mut self.unfolded,
                _ => &mut self.folded,
            };
            if !set.remove(&name) {
                set.insert(name);
            }
            self.fold(cx);
        }
        cx.notify();
    }

    fn run(&mut self, command: Command, cx: &mut Context<Self>) {
        let last = self.rows.len().saturating_sub(1);
        let to = match command {
            Command::Up => self.at.saturating_sub(1),
            Command::Down => self.at + 1,
            Command::PageUp => self.at.saturating_sub(12),
            Command::PageDown => self.at + 12,
            Command::Top | Command::LineStart => 0,
            Command::Bottom | Command::LineEnd => last,
            Command::Newline => return self.go(self.at, cx),
            _ => return cx.propagate(),
        };
        self.at = to.min(last);
        self.scroll.scroll_to_item(self.at, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn said(&self, at: usize) -> String {
        let (g, found) = self.rows[at];
        if self.view == View::Versions {
            let saved = &self.saved[g];
            return match saved.changed {
                Some((more, less)) => say!(
                    "{when}, {more} more, {less} less",
                    when = saved.when,
                    more,
                    less
                ),
                None => saved.when.clone(),
            };
        }
        let group = &self.groups()[g];
        match found.map(|f| &group.found[f]) {
            Some(found) => say!(
                "{file}, line {line}: {text}",
                file = found.file,
                line = found.hit.line + 1,
                text = found.hit.shown
            ),
            None => format!("{}, {}", group.name, group.found.len()),
        }
    }

    fn row(&self, at: usize, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (text, muted, hover) = (theme.text, theme.muted, theme.hover);
        let (green, red) = (theme.green, theme.red);
        let (g, found) = self.rows[at];
        let chosen = focused && at == self.at;
        let row = div()
            .id(at)
            .role(Role::ListBoxOption)
            .aria_label(self.said(at))
            .aria_selected(chosen)
            .when(chosen, |d| d.aria_active_descendant().bg(hover))
            .h(ui(ROW))
            .w_full()
            .px(ui(12.))
            .flex()
            .items_center()
            .gap(ui(7.))
            .rounded(ui(6.))
            .text_size(ui(12.5))
            .hover(move |d| d.bg(hover.opacity(0.5)))
            .on_click(cx.listener(move |this, _, _, cx| this.go(at, cx)));
        let side = || div().flex_none().text_size(ui(11.5)).text_color(muted);
        if self.view == View::Versions {
            let saved = &self.saved[g];
            let sign = |sign: &str, n: usize, color| {
                (n > 0).then(|| div().text_color(color).child(format!("{sign}{n}")))
            };
            let (more, less) = saved.changed.unwrap_or_default();
            return row
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(saved.when.clone()),
                )
                .child(
                    side()
                        .flex()
                        .gap(ui(6.))
                        .children(sign("+", more, green))
                        .children(sign("−", less, red)),
                )
                .into_any_element();
        }
        let group = &self.groups()[g];
        let Some(found) = found.map(|f| &group.found[f]) else {
            let tag = self.view == View::Tags;
            return row
                .when(tag, |d| {
                    d.gap(ui(1.)).child(div().text_color(muted).child("#"))
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .when(!tag, |d| d.font_weight(FontWeight::MEDIUM))
                        .child(group.name.clone()),
                )
                .child(side().child(group.found.len().to_string()))
                .into_any_element();
        };
        let hit = &found.hit;
        let style = HighlightStyle {
            color: Some(text),
            ..Default::default()
        };
        let lit = (!hit.lit.is_empty()).then(|| (hit.lit.clone(), style));
        let shown = StyledText::new(hit.shown.clone()).with_highlights(lit);
        let row = row.pl(ui(21.)).text_size(ui(12.)).text_color(muted);
        match self.view {
            // Under a tag, which file it is says more than the words around it.
            View::Tags => row
                .child(
                    div()
                        .flex_none()
                        .max_w(gpui::relative(0.6))
                        .truncate()
                        .text_color(text)
                        .child(found.file.clone()),
                )
                .child(div().flex_1().min_w_0().truncate().child(hit.shown.clone())),
            _ => row.child(div().flex_1().min_w_0().truncate().child(shown)),
        }
        .into_any_element()
    }

    /// Why the list is empty.
    fn nothing(&self, cx: &App) -> String {
        let document = self.document.read(cx);
        let folder = self.folder.as_deref().and_then(Path::file_name);
        let folder = folder.map(|n| n.to_string_lossy().into_owned());
        let folder = folder.unwrap_or(say!("the folder").into());
        match self.view {
            View::Versions if !cx.global::<Settings>().keep_versions => {
                say!("They aren't kept: that is turned off in Settings.").into()
            }
            _ if self.view != View::Tags && document.path.is_none() => {
                say!("This document isn't a file yet.").into()
            }
            _ if !self.read => String::new(),
            View::Versions => {
                say!("There are none yet. annie keeps one each time you save.").into()
            }
            View::Backlinks => say!(
                "Nothing in {folder} links to {name}.",
                folder,
                name = document.name()
            ),
            _ if self.folder.is_none() => say!("Open a folder to see its tags.").into(),
            _ => say!("Nothing in {folder} has a #tag yet.", folder),
        }
    }

    fn head(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (text, muted, hover) = (theme.text, theme.muted, theme.hover);
        let button = |(view, icon): (View, &'static str)| {
            let lit = view == self.view;
            let command = view.command();
            let button = div()
                .id(icon)
                .role(Role::Tab)
                .aria_label(commands::info(command).title())
                .aria_selected(lit)
                .size(ui(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(ui(6.))
                .when(lit, |d| d.bg(hover))
                .hover(move |d| d.bg(hover))
                .child(
                    svg()
                        .path(icon)
                        .size(ui(14.))
                        .text_color(if lit { text } else { muted }),
                )
                // The one that is there already would close the panel.
                .when(!lit, |d| {
                    d.on_click(move |_, window, cx| {
                        window.dispatch_action(Box::new(Run(command)), cx)
                    })
                });
            tipped(button, command)
        };
        div()
            .flex_none()
            .h(ui(38.))
            .pl(ui(18.))
            .pr(ui(8.))
            .flex()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(ui(12.))
                    .text_color(muted)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.view.title()),
            )
            .children(VIEWS.map(button))
            .into_any_element()
    }
}

impl Focusable for Side {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.view {
            View::Headings => self.outline.focus_handle(cx),
            _ => self.focus.clone(),
        }
    }
}

impl Render for Side {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.global::<Theme>().muted;
        let focused = self.focus.is_focused(window);
        let whole = div().size_full().flex().flex_col().child(self.head(cx));
        if self.view == View::Headings {
            let outline = div().flex_1().min_h_0().child(self.outline.clone());
            return whole.child(outline).into_any_element();
        }
        let rows = cx.processor(move |this: &mut Self, range: Range<usize>, _, cx| {
            let range = range.start..range.end.min(this.rows.len());
            range
                .map(|at| this.row(at, focused, cx))
                .collect::<Vec<_>>()
        });
        whole
            .id("side-panel")
            .role(Role::ListBox)
            .aria_label(self.view.title())
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, Run(c): &Run, _, cx| this.run(*c, cx)))
            .on_key_down(cx.listener(|_, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    cx.emit(Event::Leave);
                }
            }))
            .map(|d| match self.rows.is_empty() {
                true => d.child(
                    div()
                        .px(ui(18.))
                        .py(ui(4.))
                        .text_size(ui(12.5))
                        .line_height(ui(19.))
                        .text_color(muted)
                        .child(self.nothing(cx)),
                ),
                false => d.child(
                    uniform_list("side", self.rows.len(), rows)
                        .track_scroll(&self.scroll)
                        .px(ui(6.))
                        .flex_1()
                        .min_h_0(),
                ),
            })
            .into_any_element()
    }
}
