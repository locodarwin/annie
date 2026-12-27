//! The count of words in the corner, and the card with the rest of the numbers.

use std::ops::Range;
use std::time::Duration;

use gpui::{AnyElement, Context, FontWeight, MouseButton, Role, Task, div, prelude::*, px};

use super::Editor;
use crate::count::{Count, number, words};
use crate::lang::say;
use crate::settings::Settings;
use crate::theme::{Theme, ui};

#[derive(Default)]
pub(super) struct Tally {
    all: Count,
    /// Of the selection, if there is one.
    part: Option<Count>,
    /// What was counted: which version of the text, and what was selected in it.
    of: Option<(usize, Range<usize>)>,
    counting: Option<Task<()>>,
    /// Whether the card is open.
    pub open: bool,
}

impl Editor {
    /// Counts again if there is something new, away from the window's thread and not at
    /// every key.
    pub(super) fn count(&mut self, cx: &mut Context<Self>) {
        let version = self.document.read(cx).buffer.version();
        let now = (version, self.selection.range());
        if self.tally.counting.is_some() || self.tally.of.as_ref() == Some(&now) {
            return;
        }
        let pause = match self.tally.of {
            Some(_) => Duration::from_millis(180),
            None => Duration::ZERO,
        };
        self.tally.counting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(pause).await;
            let Ok((of, all, text)) = this.update(cx, |this, cx| {
                let buffer = &this.document.read(cx).buffer;
                let of = (buffer.version(), this.selection.range());
                let same = this.tally.of.as_ref().is_some_and(|(v, _)| *v == of.0);
                // Only the selection is new, most of the time.
                let text = match same {
                    true => buffer.text().get(of.1.clone()).unwrap_or("").to_owned(),
                    false => buffer.text().to_owned(),
                };
                (of, same.then_some(this.tally.all), text)
            }) else {
                return;
            };
            let range = of.1.clone();
            let counted = cx.background_executor().spawn(async move {
                let part = match all {
                    Some(_) => &text[..],
                    None => text.get(range.clone()).unwrap_or(""),
                };
                let part = (!range.is_empty()).then(|| Count::of(part));
                (all.unwrap_or_else(|| Count::of(&text)), part)
            });
            let (all, part) = counted.await;
            let _ = this.update(cx, |this, cx| {
                let tally = &mut this.tally;
                (tally.all, tally.part, tally.of) = (all, part, Some(of));
                tally.counting = None;
                cx.notify();
            });
        }));
    }

    pub fn words(&self) -> String {
        match &self.tally.part {
            Some(part) => say!(
                "{part} of {all}",
                part = number(part.words),
                all = words(self.tally.all.words)
            ),
            None => words(self.tally.all.words),
        }
    }

    pub(super) fn corner(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let settings = cx.global::<Settings>();
        let (shown, bar) = (settings.word_count, settings.status_bar);
        if !self.mapped || !(shown || bar || self.tally.open) {
            return None;
        }
        self.count(cx);
        let theme = cx.global::<Theme>();
        let (text, muted, back) = (theme.text, theme.muted, theme.background);
        let said = (shown && !bar).then(|| {
            div()
                .id("words")
                .role(Role::Button)
                .aria_label(self.words())
                .aria_expanded(self.tally.open)
                .px(ui(8.))
                .py(ui(3.))
                .rounded(ui(7.))
                .bg(back.opacity(0.86))
                .text_size(ui(12.))
                .text_color(muted)
                .hover(move |d| d.text_color(text))
                .child(self.words())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tally.open = !this.tally.open;
                    cx.notify();
                }))
        });
        let card = self.tally.open.then(|| self.card(cx));
        let map = if cx.global::<Settings>().map {
            110.
        } else {
            0.
        };
        Some(
            div()
                .absolute()
                .right(ui(16.) + px(map))
                .bottom(ui(8.))
                .flex()
                .flex_col()
                .items_end()
                .gap(ui(6.))
                .children(card)
                .children(said)
                .into_any_element(),
        )
    }

    fn card(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (all, part) = (self.tally.all, self.tally.part);
        let muted = theme.muted;
        let row = |name: &'static str, each: &dyn Fn(&Count) -> String| {
            let value = |of: &Count| div().w(ui(108.)).text_right().child(each(of));
            let said = match &part {
                Some(part) => say!(
                    "{name}: {part} of {all}",
                    name,
                    part = each(part),
                    all = each(&all)
                ),
                None => format!("{name}: {}", each(&all)),
            };
            div()
                .id(name)
                .role(Role::ListItem)
                .aria_label(said)
                .flex()
                .h(ui(24.))
                .items_center()
                .child(div().w(ui(150.)).text_color(muted).child(name))
                .children(part.as_ref().map(value))
                .child(value(&all))
        };
        let head = part.map(|_| {
            let name = |name: &'static str| div().w(ui(108.)).text_right().child(name);
            div()
                .flex()
                .h(ui(24.))
                .items_center()
                .font_weight(FontWeight::MEDIUM)
                .child(div().w(ui(150.)))
                .child(name(say!("Selected")))
                .child(name(say!("All")))
        });
        div()
            .id("statistics")
            .role(Role::List)
            .aria_label(say!("Statistics"))
            .occlude()
            .px(ui(16.))
            .py(ui(10.))
            .rounded(ui(10.))
            .bg(theme.panel)
            .border_1()
            .border_color(theme.line)
            .shadow_lg()
            .text_size(ui(12.5))
            .children(head)
            .child(row(say!("Words"), &|c| number(c.words)))
            .child(row(say!("Characters"), &|c| number(c.letters)))
            .child(row(say!("Without spaces"), &|c| number(c.solid)))
            .child(row(say!("Lines"), &|c| number(c.lines)))
            .child(row(say!("Paragraphs"), &|c| number(c.paragraphs)))
            .child(row(say!("Reading time"), &|c| c.reading_time()))
            .into_any_element()
    }
}
