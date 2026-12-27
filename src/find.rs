//! Find and replace in the file in front: a small bar over its corner. Every match lights
//! up as something is typed.

use std::ops::Range;

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, MouseButton, Role,
    SharedString, Subscription, Task, Toggled, WeakEntity, Window, div, prelude::*, svg,
};

use crate::commands::{Command, Run};
use crate::editor::Editor;
use crate::field::{Changed, Field};
use crate::lang::say;
use crate::regex::{Regex, filled};
use crate::spoken::aloud;
use crate::theme::{Theme, ui};

/// More than this aren't lit, or counted.
const MOST: usize = 50_000;

pub struct Closed;

impl EventEmitter<Closed> for Bar {}

pub struct Bar {
    field: Entity<Field>,
    with: Entity<Field>,
    replacing: bool,
    /// What is typed is a regular expression.
    regex: bool,
    editor: WeakEntity<Editor>,
    /// The version of the text that was searched.
    seen: usize,
    /// Where the cursor was when something began to be typed.
    from: usize,
    wrong: Option<String>,
    searching: Option<Task<()>>,
    _watch: Vec<Subscription>,
    _changes: Subscription,
}

/// What is typed, ready to be looked for. Small letters find large ones too; a large one
/// finds only itself.
pub fn made(typed: &str, regex: bool) -> Result<Option<Regex>, String> {
    if typed.is_empty() {
        return Ok(None);
    }
    // In a pattern, \W and such aren't large letters.
    let mut letters = typed.chars();
    let mut large = false;
    while let Some(c) = letters.next() {
        match c {
            '\\' if regex => {
                letters.next();
            }
            c => large |= c.is_uppercase(),
        }
    }
    match regex {
        true => Regex::new(typed, !large).map(Some),
        false => Ok(Some(Regex::plain(typed, !large))),
    }
}

impl Bar {
    pub fn new(editor: &Entity<Editor>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| Field::new("", say!("Find"), 13.5, cx));
        let with = cx.new(|cx| Field::new("", say!("Replace with"), 13.5, cx));
        let changes = cx.subscribe_in(&field, window, |this, _, _: &Changed, window, cx| {
            this.search(true, window, cx)
        });
        let mut bar = Bar {
            field,
            with,
            replacing: false,
            regex: false,
            editor: editor.downgrade(),
            seen: 0,
            from: 0,
            wrong: None,
            searching: None,
            _watch: Vec::new(),
            _changes: changes,
        };
        bar.watch(editor, window, cx);
        bar
    }

    fn watch(&mut self, editor: &Entity<Editor>, window: &mut Window, cx: &mut Context<Self>) {
        let document = editor.read(cx).document.clone();
        self._watch = vec![
            cx.observe(editor, |_, _, cx| cx.notify()),
            cx.observe_in(&document, window, |this, document, window, cx| {
                if document.read(cx).buffer.version() != this.seen {
                    this.search(false, window, cx);
                }
            }),
        ];
    }

    /// Another editor is in front.
    pub fn turn_to(
        &mut self,
        editor: &Entity<Editor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor == editor.downgrade() {
            return;
        }
        self.clear(cx);
        self.editor = editor.downgrade();
        self.watch(editor, window, cx);
        self.search(false, window, cx);
    }

    /// Nothing is lit any more.
    fn clear(&mut self, cx: &mut App) {
        let _ = self.editor.update(cx, |editor, cx| {
            editor.hits.clear();
            cx.notify();
        });
    }

    /// Lets go of the editor, but keeps what was looked for.
    pub fn rest(&mut self, cx: &mut App) {
        self.clear(cx);
        self.editor = WeakEntity::new_invalid();
        self.searching = None;
        self._watch.clear();
    }

    /// Begins anew, with what is selected if that is a part of a line.
    pub fn ask(&mut self, replacing: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.replacing = replacing;
        let Some(editor) = self.editor.upgrade() else {
            return;
        };
        let (range, chosen) = {
            let editor = editor.read(cx);
            let range = editor.selection.range();
            let text = editor.document.read(cx).buffer.text();
            (range.clone(), text[range].to_owned())
        };
        self.from = range.start;
        if !chosen.is_empty() && !chosen.contains('\n') && !self.regex {
            self.field
                .update(cx, |field, cx| field.set(chosen.clone(), cx));
        }
        self.field.update(cx, |field, cx| {
            field.select(0..field.text().len());
            cx.notify();
        });
        window.focus(&self.field.focus_handle(cx), cx);
        self.search(false, window, cx);
        cx.notify();
    }

    /// Looks for every match, and goes to the first one after where it began if `go`.
    fn search(&mut self, go: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.upgrade() else {
            return;
        };
        self.wrong = None;
        let regex = match made(self.field.read(cx).text(), self.regex) {
            Ok(Some(regex)) => regex,
            other => {
                self.wrong = other.err();
                self.searching = None;
                self.clear(cx);
                return cx.notify();
            }
        };
        let document = editor.read(cx).document.read(cx);
        let version = document.buffer.version();
        let text = document.buffer.text().to_owned();
        self.seen = version;
        self.searching = Some(cx.spawn_in(window, async move |this, cx| {
            let search = async move { places(&regex, &text) };
            let hits = cx.background_executor().spawn(search).await;
            let _ = this.update_in(cx, |this, window, cx| {
                // One for the text as it is now is on its way.
                if this.seen != version {
                    return;
                }
                this.searching = None;
                let from = this.from;
                editor.update(cx, |editor, cx| {
                    editor.hits = hits;
                    if go {
                        let next = editor.hits.partition_point(|h| h.start < from);
                        let next = editor.hits.get(next).or(editor.hits.first());
                        if let Some(hit) = next.cloned() {
                            editor.show_range(hit, window, cx);
                        }
                    }
                    cx.notify();
                });
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Goes to the next match, or the one before.
    pub fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.editor.update(cx, |editor, cx| {
            let chosen = editor.selection.range();
            let hits = &editor.hits;
            let next = match forward {
                true => {
                    // Past the match it is on, but one that begins at the cursor is next.
                    let past = chosen.start + hits.contains(&chosen) as usize;
                    let next = hits.partition_point(|h| h.start < past);
                    hits.get(next).or(hits.first())
                }
                false => {
                    let before = hits.partition_point(|h| h.start < chosen.start);
                    before
                        .checked_sub(1)
                        .map_or(hits.last(), |before| hits.get(before))
                }
            };
            if let Some(hit) = next.cloned() {
                editor.show_range(hit, window, cx);
            }
        });
        self.from = self
            .editor
            .upgrade()
            .map_or(0, |e| e.read(cx).selection.range().start);
        cx.notify();
    }

    fn replace(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(editor), Ok(Some(regex))) = (
            self.editor.upgrade(),
            made(self.field.read(cx).text(), self.regex),
        ) else {
            return;
        };
        let with = self.with.read(cx).text().to_owned();
        let (chosen, change) = {
            let editor = editor.read(cx);
            let buffer = &editor.document.read(cx).buffer;
            let chosen = editor.selection.range();
            let change = match all {
                true => replaced(buffer.text(), &regex, &with, self.regex, buffer.eol, None),
                false => {
                    let text = buffer.text();
                    let only = Some(chosen.clone());
                    replaced(text, &regex, &with, self.regex, buffer.eol, only)
                }
            };
            (chosen, change)
        };
        // The first press goes to a match, so that it is seen before it is another.
        let Some((range, new)) = change else {
            return self.step(true, window, cx);
        };
        let end = range.start + new.len();
        editor.update(cx, |editor, cx| {
            let after = match all {
                true => editor.selection,
                false => crate::buffer::Selection::at(end),
            };
            let after = crate::buffer::Selection {
                anchor: after.anchor.min(end),
                head: after.head.min(end),
            };
            editor.edit(vec![(range, new)], after, false, window, cx);
        });
        if !all {
            // Lit again only after the search, but the next one is known to be further on.
            self.from = end.max(chosen.start);
            self.search(true, window, cx);
        }
    }

    fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let in_with = self.with.focus_handle(cx).is_focused(window);
        match command {
            Command::Newline if in_with => self.replace(false, window, cx),
            Command::Newline | Command::Down => self.step(true, window, cx),
            Command::LineBreak | Command::Up => self.step(false, window, cx),
            _ => cx.propagate(),
        }
    }

    fn said(&self, cx: &App) -> (String, bool) {
        if let Some(wrong) = &self.wrong {
            return (wrong.clone(), true);
        }
        if self.field.read(cx).text().is_empty() {
            return (String::new(), false);
        }
        let Some(editor) = self.editor.upgrade() else {
            return (String::new(), false);
        };
        let editor = editor.read(cx);
        let count = editor.hits.len();
        let chosen = editor.selection.range();
        let at = editor.hits.iter().position(|h| *h == chosen);
        let count_said = match count {
            MOST => format!("{count}+"),
            _ => count.to_string(),
        };
        let said = match (count, at) {
            (0, _) if self.searching.is_some() => String::new(),
            (0, _) => say!("None").into(),
            (_, Some(at)) => say!("{at} of {count_said}", at = at + 1, count_said),
            _ => say!("{count_said} found", count_said),
        };
        (said, false)
    }
}

/// Where every match is that is something.
pub fn places(regex: &Regex, text: &str) -> Vec<Range<usize>> {
    let found = regex.all(text, MOST).into_iter();
    let whole = found.filter_map(|f| f.into_iter().next()?);
    whole.filter(|r| !r.is_empty()).collect()
}

/// The change that replaces every match, or only the one at a place, as one stretch of
/// the text and what it becomes. None if there is nothing to replace.
pub fn replaced(
    text: &str,
    regex: &Regex,
    with: &str,
    groups: bool,
    eol: &str,
    only: Option<Range<usize>>,
) -> Option<(Range<usize>, String)> {
    let found = match &only {
        Some(range) => vec![regex.find(text, range.start)?],
        None => regex.all(text, usize::MAX),
    };
    let mut new = String::new();
    let mut whole: Option<Range<usize>> = None;
    for one in &found {
        let range = one[0].clone()?;
        if range.is_empty() || only.as_ref().is_some_and(|only| *only != range) {
            continue;
        }
        let start = whole.as_ref().map_or(range.start, |w| w.start);
        let from = whole.as_ref().map_or(range.start, |w| w.end);
        new += &text[from..range.start];
        match groups {
            true => new += &filled(with, text, one, eol),
            false => new += with,
        }
        whole = Some(start..range.end);
    }
    Some((whole?, new))
}

/// A small button with an icon or a word.
pub fn button(
    id: &'static str,
    icon: Option<&'static str>,
    word: &'static str,
    lit: bool,
    cx: &App,
) -> gpui::Stateful<gpui::Div> {
    let theme = cx.global::<Theme>();
    let (hover, muted, accent, text) = (theme.hover, theme.muted, theme.accent, theme.text);
    let name = match id {
        "regex" => say!("Regular expression"),
        "replacing" => say!("Replace too"),
        "previous" => say!("Previous match"),
        "next" => say!("Next match"),
        "close" => say!("Close"),
        "all" => say!("Replace all"),
        _ => word,
    };
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(name)
        .when(matches!(id, "regex" | "folder" | "open"), |d| {
            d.aria_toggled(Toggled::from(lit))
        })
        .h(ui(24.))
        .min_w(ui(24.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(ui(6.))
        .text_size(ui(12.))
        .text_color(if lit { accent } else { muted })
        .when(lit, |d| d.bg(accent.opacity(0.13)))
        .hover(move |d| d.bg(hover).text_color(if lit { accent } else { text }))
        .map(|d| match icon {
            Some(icon) => d.child(svg().path(icon).size(ui(13.)).text_color(muted)),
            None => d.px(ui(7.)).child(word),
        })
}

/// A field in a box of its own.
pub fn boxed(field: &Entity<Field>, cx: &App) -> AnyElement {
    let theme = cx.global::<Theme>();
    div()
        .flex_1()
        .min_w_0()
        .h(ui(26.))
        .px(ui(8.))
        .flex()
        .items_center()
        .rounded(ui(6.))
        .bg(theme.background)
        .border_1()
        .border_color(theme.line)
        .child(field.clone())
        .into_any_element()
}

impl Focusable for Bar {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl Render for Bar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (said, wrong) = self.said(cx);
        let theme = cx.global::<Theme>();
        let (panel, line, muted, red) = (theme.panel, theme.line, theme.muted, theme.red);
        let heard = match &said[..] {
            said if said == say!("None") => say!("Nothing found").into(),
            _ => said.clone(),
        };
        let count = aloud(div().id("count"), heard)
            .flex_none()
            .max_w(ui(if wrong { 190. } else { 90. }))
            .truncate()
            .text_size(ui(12.))
            .text_color(if wrong { red } else { muted })
            .child(SharedString::from(said));
        let first = div()
            .flex()
            .items_center()
            .gap(ui(4.))
            .child(boxed(&self.field, cx))
            .child(count.px(ui(5.)))
            .child(
                button("regex", None, ".*", self.regex, cx).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.regex = !this.regex;
                        this.search(true, window, cx);
                    },
                )),
            )
            .child(
                button("previous", Some("icons/up.svg"), "", false, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.step(false, window, cx))),
            )
            .child(
                button("next", Some("icons/down.svg"), "", false, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.step(true, window, cx))),
            )
            .child(
                button("close", Some("icons/close.svg"), "", false, cx)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Closed))),
            );
        let second =
            self.replacing.then(|| {
                div()
                    .flex()
                    .items_center()
                    .gap(ui(4.))
                    .child(boxed(&self.with, cx))
                    .child(button("one", None, say!("Replace"), false, cx).on_click(
                        cx.listener(|this, _, window, cx| this.replace(false, window, cx)),
                    ))
                    .child(button("all", None, say!("All"), false, cx).on_click(
                        cx.listener(|this, _, window, cx| this.replace(true, window, cx)),
                    ))
            });
        div()
            .id("find")
            .role(Role::Search)
            .aria_label(say!("Find"))
            .occlude()
            .w(ui(400.))
            .min_w_0()
            .p(ui(7.))
            .flex()
            .flex_col()
            .gap(ui(5.))
            .rounded(ui(10.))
            .bg(panel)
            .border_1()
            .border_color(line)
            .shadow_md()
            .on_action(cx.listener(|this, Run(c): &Run, window, cx| this.run(*c, window, cx)))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        cx.stop_propagation();
                        cx.emit(Closed);
                    }
                    "tab" if this.replacing => {
                        cx.stop_propagation();
                        let in_with = this.with.focus_handle(cx).is_focused(window);
                        let to = if in_with { &this.field } else { &this.with };
                        window.focus(&to.focus_handle(cx), cx);
                    }
                    _ => {}
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(first)
            .children(second)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_replaced_in_one_stretch() {
        let text = "one two one\r\nOne";
        let regex = made("one", false).unwrap().unwrap();
        let (range, new) = replaced(text, &regex, "$1", false, "\n", None).unwrap();
        assert_eq!((range, new.as_str()), (0..16, "$1 two $1\r\n$1"));
        let regex = made(r"(\w+)$", true).unwrap().unwrap();
        let (range, new) = replaced(text, &regex, r"<$1>\n", true, "\r\n", None).unwrap();
        assert_eq!((range, new.as_str()), (8..16, "<one>\r\n\r\n<One>\r\n"));
        let one = replaced(text, &regex, "x", true, "\n", Some(13..16));
        assert_eq!(one, Some((13..16, "x".into())));
        assert_eq!(replaced(text, &regex, "x", true, "\n", Some(0..3)), None);
        // A large letter means itself.
        let large = places(&made("One", false).unwrap().unwrap(), text);
        assert_eq!(large, vec![13..16]);
    }
}
