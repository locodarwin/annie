//! The Headings panel: the document's headings, with the one that is being read lit.

use std::ops::Range;
use std::time::Duration;

use gpui::{
    AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, Role,
    ScrollStrategy, SharedString, Stateful, Subscription, Task, UniformListScrollHandle,
    WeakEntity, Window, div, prelude::*, uniform_list,
};

use crate::commands::{Command, Run};
use crate::editor::Editor;
use crate::files::Ghost;
use crate::md::Heading;
use crate::theme::{Theme, ui};

pub enum Event {
    /// To a place in the text.
    Go(usize),
    /// The section of a heading, before another one or to the end.
    Move(usize, Option<usize>),
    Leave,
}

impl EventEmitter<Event> for Outline {}

/// A heading that is dragged.
struct Dragged(usize);

pub struct Outline {
    editor: WeakEntity<Editor>,
    headings: Vec<Heading>,
    /// The version of the text they were read from.
    seen: usize,
    reading: Option<Task<()>>,
    /// The one that is being read.
    at: Option<usize>,
    /// The one chosen with the keys.
    chosen: Option<usize>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    _watch: Subscription,
}

const ROW: f32 = 27.;

impl Outline {
    pub fn new(editor: &Entity<Editor>, cx: &mut Context<Self>) -> Self {
        let mut outline = Outline {
            editor: editor.downgrade(),
            headings: Vec::new(),
            seen: 0,
            reading: None,
            at: None,
            chosen: None,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            _watch: cx.observe(editor, |this, _, cx| this.follow(cx)),
        };
        outline.read(cx);
        outline
    }

    pub fn turn_to(&mut self, editor: &Entity<Editor>, cx: &mut Context<Self>) {
        if self.editor != editor.downgrade() {
            self.editor = editor.downgrade();
            self._watch = cx.observe(editor, |this, _, cx| this.follow(cx));
            (self.reading, self.chosen) = (None, None);
            self.read(cx);
        }
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.upgrade() else {
            return;
        };
        let document = editor.read(cx).document.read(cx);
        self.seen = document.buffer.version();
        self.headings = match document.language() {
            Some(_) => Vec::new(),
            None => document.markdown.headings(document.buffer.text()),
        };
        self.follow(cx);
        cx.notify();
    }

    /// The document was edited or scrolled.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.upgrade() else {
            return;
        };
        let editor = editor.read(cx);
        if editor.document.read(cx).buffer.version() != self.seen {
            // Not at every key.
            if self.reading.is_none() {
                self.reading = Some(cx.spawn(async move |this, cx| {
                    let pause = Duration::from_millis(150);
                    cx.background_executor().timer(pause).await;
                    let _ = this.update(cx, |this, cx| {
                        this.reading = None;
                        this.read(cx);
                    });
                }));
            }
            return;
        }
        let here = editor.reading_at().end;
        let at = self.headings.partition_point(|h| h.at <= here);
        let at = at.checked_sub(1);
        if at != self.at {
            self.at = at;
            self.scroll
                .scroll_to_item(at.unwrap_or(0), ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn go(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(heading) = self.headings.get(at) {
            cx.emit(Event::Go(heading.at));
        }
    }

    fn run(&mut self, command: Command, cx: &mut Context<Self>) {
        let last = self.headings.len().saturating_sub(1);
        let at = self.chosen.or(self.at).unwrap_or(0);
        let to = match command {
            Command::Up => at.saturating_sub(1),
            Command::Down => at + 1,
            Command::PageUp => at.saturating_sub(12),
            Command::PageDown => at + 12,
            Command::Top | Command::LineStart => 0,
            Command::Bottom | Command::LineEnd => last,
            Command::Newline => {
                self.go(at, cx);
                return cx.emit(Event::Leave);
            }
            _ => return cx.propagate(),
        };
        self.chosen = Some(to.min(last));
        self.scroll
            .scroll_to_item(to.min(last), ScrollStrategy::Nearest);
        cx.notify();
    }

    fn row(&self, at: usize, least: u8, chosen: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (text, muted, hover, accent) = (theme.text, theme.muted, theme.hover, theme.accent);
        let heading = &self.headings[at];
        let here = self.at == Some(at);
        let depth = heading.level - least;
        let name = SharedString::from(heading.text.clone());
        div()
            .id(at)
            .role(Role::TreeItem)
            .aria_label(name.clone())
            .aria_level(heading.level as usize)
            .aria_selected(chosen)
            .when(chosen, |d| d.aria_active_descendant())
            .relative()
            .h(ui(ROW))
            .w_full()
            .pl(ui(12. + 13. * depth as f32))
            .pr(ui(8.))
            .flex()
            .items_center()
            .rounded(ui(6.))
            .text_size(ui(12.5))
            .text_color(if here || depth == 0 { text } else { muted })
            .when(here, |d| d.font_weight(FontWeight::MEDIUM))
            .when(chosen, |d| d.bg(hover))
            .hover(move |d| d.bg(hover.opacity(0.5)))
            .when(here, |d| {
                let mark = div().absolute().left_0().top(ui(6.)).w(ui(3.)).h(ui(15.));
                d.child(mark.rounded(ui(2.)).bg(accent))
            })
            .child(div().truncate().child(heading.text.clone()))
            .on_click(cx.listener(move |this, _, _, cx| this.go(at, cx)))
            .on_drag(Dragged(heading.at), move |_, _, _, cx| {
                let name = name.clone();
                cx.new(|_| Ghost(name))
            })
            .map(|d| self.takes(d, Some(heading.at), cx))
            .into_any_element()
    }

    /// A row that a dragged section can be put before.
    fn takes(
        &self,
        row: Stateful<Div>,
        before: Option<usize>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let accent = cx.global::<Theme>().accent;
        row.border_t_2()
            .border_color(gpui::transparent_black())
            .drag_over::<Dragged>(move |d, _, _, _| d.border_color(accent).rounded_none())
            .on_drop(cx.listener(move |_, Dragged(from): &Dragged, _, cx| {
                cx.emit(Event::Move(*from, before))
            }))
    }
}

impl Focusable for Outline {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Outline {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.global::<Theme>().muted;
        let least = self.headings.iter().map(|h| h.level).min().unwrap_or(1);
        let focused = self.focus.is_focused(window);
        let rows = cx.processor(move |this: &mut Self, range: Range<usize>, _, cx| {
            let range = range.start..range.end.min(this.headings.len() + 1);
            let chosen = this.chosen.filter(|_| focused);
            let rows = range.map(|at| match at == this.headings.len() {
                // Under the last one is where the end is.
                true => {
                    let end = div().id(at).h(ui(ROW)).w_full();
                    this.takes(end, None, cx).into_any_element()
                }
                false => this.row(at, least, chosen == Some(at), cx),
            });
            rows.collect::<Vec<_>>()
        });
        let none = self.headings.is_empty();
        div()
            .id("headings-panel")
            .role(Role::Tree)
            .aria_label("Headings")
            .size_full()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, Run(c): &Run, _, cx| this.run(*c, cx)))
            .on_key_down(cx.listener(|_, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    cx.emit(Event::Leave);
                }
            }))
            .child(
                div()
                    .flex_none()
                    .h(ui(34.))
                    .px(ui(18.))
                    .flex()
                    .items_center()
                    .text_size(ui(12.))
                    .text_color(muted)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Headings"),
            )
            .map(|d| match none {
                true => d.child(
                    div()
                        .px(ui(18.))
                        .py(ui(4.))
                        .text_size(ui(12.5))
                        .text_color(muted)
                        .child("There are none yet"),
                ),
                false => d.child(
                    uniform_list("headings", self.headings.len() + 1, rows)
                        .track_scroll(&self.scroll)
                        .px(ui(6.))
                        .flex_1()
                        .min_h_0(),
                ),
            })
    }
}
