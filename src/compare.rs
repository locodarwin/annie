//! What differs when both annie and another program changed a file, and which of it stays.

use std::ops::Range;

use gpui::{
    Animation, AnimationExt, AnyElement, App, Context, Entity, EventEmitter, FocusHandle,
    Focusable, HighlightStyle, ListAlignment, ListState, Role, SharedString, StyledText, Window,
    black, div, ease_out_quint, list, prelude::*,
};

use crate::commands::Run;
use crate::controls::{button, pressable, tabbed};
use crate::diff::{self, Hunk, diff, lines};
use crate::document::Document;
use crate::lang::say;
use crate::theme::{Theme, ui};

pub struct Closed;

struct Part {
    hunk: Hunk,
    /// Whether what the other program wrote stays here.
    theirs: bool,
    /// Both changed it, or it can't be told who did.
    both: bool,
    /// Only the other program did.
    alone: bool,
    /// The lines of each side, the words in them that differ, and the lines just before.
    texts: [SharedString; 2],
    lit: [Vec<Range<usize>>; 2],
    before: SharedString,
    line: usize,
}

pub struct Compare {
    focus: FocusHandle,
    document: Entity<Document>,
    /// When the other text is from, if it is an earlier version and nobody else's.
    earlier: Option<String>,
    /// The texts that are compared.
    mine: String,
    other: String,
    parts: Vec<Part>,
    list: ListState,
}

impl EventEmitter<Closed> for Compare {}

impl Focusable for Compare {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn hunks(a: &str, b: &str) -> Vec<Hunk> {
    let plain = |text| lines(text).into_iter().map(ending).collect::<Vec<_>>();
    diff(&plain(a), &plain(b))
}

/// A line, and whether it ends. How it ends makes no difference.
fn ending(line: &str) -> (&str, bool) {
    let bare = line.trim_end_matches('\n');
    (
        diff::plain(line).trim_end_matches('\n'),
        bare.len() < line.len(),
    )
}

/// What differs between the two, and for each which one changed it since `base`.
fn parts(base: Option<&str>, mine: &str, theirs: &str) -> Vec<Part> {
    let touched = |text: &str| {
        let ranges = base.map(|base| hunks(base, text)).into_iter().flatten();
        ranges.map(|(_, new)| new).collect::<Vec<_>>()
    };
    let (by_me, by_them) = (touched(mine), touched(theirs));
    let touches = |all: &[Range<usize>], here: &Range<usize>| {
        all.iter()
            .any(|r| r.start <= here.end && here.start <= r.end)
    };
    let (a, b) = (lines(mine), lines(theirs));
    let part = |hunk: Hunk| {
        let changed = (touches(&by_me, &hunk.0), touches(&by_them, &hunk.1));
        let known = base.is_some();
        let from = hunk.0.start.saturating_sub(2);
        let texts = [a[hunk.0.clone()].concat(), b[hunk.1.clone()].concat()];
        let texts = texts.map(|t| t.replace('\r', "").trim_end_matches('\n').to_owned());
        let lit = diff::within(&texts[0], &texts[1]);
        let before = a[from..hunk.0.start].concat().replace('\r', "");
        Part {
            theirs: known && changed == (false, true),
            alone: changed == (false, true),
            both: !known || changed.0 == changed.1,
            before: before.trim_end_matches('\n').to_owned().into(),
            line: hunk.0.start + 1,
            texts: texts.map(Into::into),
            lit: [lit.0, lit.1],
            hunk,
        }
    };
    hunks(mine, theirs).into_iter().map(part).collect()
}

/// The text with what was chosen of each, all with line ends like mine.
fn joined(mine: &str, theirs: &str, eol: &str, parts: &[Part]) -> String {
    let (a, b) = (lines(mine), lines(theirs));
    let (mut out, mut at) = (String::with_capacity(mine.len()), 0);
    for part in parts {
        let (here, there) = &part.hunk;
        out.extend(a[at..here.start].iter().copied());
        match part.theirs {
            true => {
                for line in &b[there.clone()] {
                    let (words, ends) = ending(line);
                    out += words;
                    out += if ends { eol } else { "" };
                }
            }
            false => out.extend(a[here.clone()].iter().copied()),
        }
        at = here.end;
    }
    out.extend(a[at..].iter().copied());
    out
}

impl Compare {
    /// With what another program put in the file, or with an earlier version of it: when
    /// that is from, and its text.
    pub fn new(
        document: Entity<Document>,
        earlier: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&document, |this, _, cx| {
            // It was settled elsewhere, or the file has changed once more.
            match &this.document.read(cx).theirs {
                _ if this.earlier.is_some() => this.read(cx),
                None => cx.emit(Closed),
                Some(theirs) if theirs.text != this.other => this.read(cx),
                _ => {}
            }
        })
        .detach();
        let (earlier, other) = earlier.unzip();
        let mut this = Compare {
            focus: cx.focus_handle(),
            document,
            earlier,
            mine: String::new(),
            other: other.unwrap_or_default(),
            parts: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, ui(400.)),
        };
        this.read(cx);
        this
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let document = self.document.read(cx);
        self.mine = document.buffer.text().to_owned();
        let mut base = None;
        if self.earlier.is_none() {
            let theirs = document.theirs.as_ref();
            self.other = theirs.map_or(String::new(), |t| t.text.clone());
            base = document.buffer.saved_text();
        }
        self.parts = parts(base.as_deref(), &self.mine, &self.other);
        self.list.reset(self.parts.len());
        cx.notify();
    }

    fn all(&mut self, theirs: bool, cx: &mut Context<Self>) {
        self.parts.iter_mut().for_each(|part| part.theirs = theirs);
        cx.notify();
    }

    fn keep(&mut self, cx: &mut Context<Self>) {
        let eol = self.document.read(cx).buffer.eol;
        let text = joined(&self.mine, &self.other, eol, &self.parts);
        self.document
            .update(cx, |document, cx| match self.earlier.is_some() {
                true => document.become_text(&text, cx),
                false => document.settle(&text, cx),
            });
        cx.emit(Closed);
    }

    /// One side of a difference.
    fn side(&self, at: usize, theirs: bool, cx: &Context<Self>) -> AnyElement {
        let part = &self.parts[at];
        let theme = cx.global::<Theme>();
        let code = theme
            .kind
            .code_font
            .clone()
            .unwrap_or("JetBrains Mono".into());
        let (accent, line, muted, text) = (theme.accent, theme.line, theme.muted, theme.text);
        let chosen = part.theirs == theirs;
        let side = theirs as usize;
        let words = part.texts[side].clone();
        let tint = match theirs {
            true => theme.green,
            false => theme.orange,
        };
        let lit = part.lit[side].iter().map(|range| {
            let style = HighlightStyle {
                background_color: Some(tint.opacity(0.24)),
                ..HighlightStyle::default()
            };
            (range.clone(), style)
        });
        let shown = match part.hunk {
            (ref a, _) if !theirs && a.is_empty() => None,
            (_, ref b) if theirs && b.is_empty() => None,
            _ => Some(StyledText::new(words.clone()).with_highlights(lit)),
        };
        let whose = match (theirs, self.earlier.is_some()) {
            (false, false) => say!("Mine"),
            (true, false) => say!("Theirs"),
            (false, true) => say!("Now"),
            (true, true) => say!("Before"),
        };
        let label = match shown.is_some() {
            true => format!("{whose}: {words}"),
            false => say!("{whose}: nothing", whose),
        };
        let it = div()
            .id(if theirs { "theirs" } else { "mine" })
            .flex_1()
            .min_w_0()
            .flex()
            .gap(ui(9.))
            .px(ui(10.))
            .py(ui(8.))
            .rounded(ui(8.))
            .border_1()
            .border_color(if chosen { accent } else { line })
            .bg(match chosen {
                true => theme.background,
                false => gpui::transparent_black(),
            })
            .when(!chosen, |d| d.text_color(text.opacity(0.6)))
            .hover(move |d| d.border_color(accent.opacity(0.6)))
            .child(
                div()
                    .size(ui(13.))
                    .mt(ui(3.))
                    .flex_none()
                    .rounded_full()
                    .border_1()
                    .border_color(if chosen { accent } else { muted })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(chosen, |d| {
                        d.child(div().size(ui(7.)).rounded_full().bg(accent))
                    }),
            )
            .child(match shown {
                Some(shown) => div()
                    .flex_1()
                    .min_w_0()
                    .font_family(code)
                    .text_size(ui(12.5))
                    .line_height(ui(19.))
                    .child(shown),
                None => div()
                    .line_height(ui(19.))
                    .text_color(muted)
                    .child(say!("Nothing here")),
            });
        let this = cx.entity();
        pressable(it, Role::RadioButton, label, cx, move |_, cx| {
            this.update(cx, |this, cx| {
                this.parts[at].theirs = theirs;
                cx.notify();
            })
        })
        .aria_toggled(gpui::Toggled::from(chosen))
        .into_any_element()
    }

    fn part(&self, at: usize, cx: &Context<Self>) -> AnyElement {
        let Some(part) = self.parts.get(at) else {
            return div().into_any_element();
        };
        let theme = cx.global::<Theme>();
        let code = theme
            .kind
            .code_font
            .clone()
            .unwrap_or("JetBrains Mono".into());
        let who = match (part.both, part.alone) {
            (true, _) => say!("Both changed this"),
            (_, true) => say!("They changed this"),
            (_, false) => say!("You changed this"),
        };
        div()
            .id(("part", at))
            .px(ui(22.))
            .pb(ui(18.))
            .child(
                div()
                    .flex()
                    .gap(ui(8.))
                    .text_size(ui(11.5))
                    .text_color(theme.muted)
                    .child(say!("Line {line}", line = part.line))
                    .when(self.earlier.is_none(), |d| {
                        d.child("·").child(
                            div()
                                .when(part.both, |d| d.text_color(theme.accent))
                                .child(who),
                        )
                    }),
            )
            .when(!part.before.is_empty(), |d| {
                d.child(
                    div()
                        .pt(ui(4.))
                        .font_family(code)
                        .text_size(ui(11.5))
                        .line_height(ui(18.))
                        .text_color(theme.muted.opacity(0.75))
                        .child(part.before.clone()),
                )
            })
            .child(
                div()
                    .pt(ui(6.))
                    .flex()
                    .gap(ui(10.))
                    .child(self.side(at, false, cx))
                    .child(self.side(at, true, cx)),
            )
            .into_any_element()
    }
}

impl Render for Compare {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let (muted, line, panel) = (theme.muted, theme.line, theme.panel);
        let name = self.document.read(cx).name();
        let both = self.parts.iter().filter(|p| p.both).count();
        let earlier = self.earlier.is_some();
        let said = match (self.parts.len(), both) {
            (0, _) if earlier => say!("It is the same now as it was then.").to_owned(),
            (n, _) if earlier => say!(
                "One place differs. Choose what comes back.|{n} places differ. Choose what comes back.",
                n
            ),
            (0, _) => say!("The words are the same. Only how lines end differs.").to_owned(),
            (_, 0) => say!("Nothing was changed by both, so what each changed is chosen.").into(),
            (_, n) => say!(
                "One place was changed by both. Choose which stays there.|{n} places were changed by both. Choose which stays there.",
                n
            ),
        };
        let tall = (window.viewport_size().height - ui(140.)).clamp(ui(260.), ui(720.));
        let does = |act: fn(&mut Self, &mut Context<Self>)| {
            let this = cx.entity();
            move |_: &mut Window, cx: &mut App| this.update(cx, act)
        };
        let title = match earlier {
            true => say!("{name}, now and before", name),
            false => say!("What changed in {name}", name),
        };
        let (mine, theirs) = match &self.earlier {
            Some(when) => (say!("Now").to_owned(), when.clone()),
            None => (say!("Mine").into(), say!("Theirs, on the disk").into()),
        };
        let (all_mine, all_theirs) = match earlier {
            true => (say!("All as it is now"), say!("All as it was")),
            false => (say!("All of mine"), say!("All of theirs")),
        };
        let head = |name: String| {
            div()
                .flex_1()
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(name)
        };
        div()
            .id("compare")
            .role(Role::Dialog)
            .aria_label(say!("What changed"))
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .bg(black().opacity(0.22))
            .flex()
            .justify_center()
            .px(ui(24.))
            .pt(ui(52.))
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, Run(command): &Run, window, cx| {
                if !tabbed(*command, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(|_, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    cx.emit(Closed);
                }
            }))
            .child(
                div()
                    .w(ui(960.))
                    .max_w_full()
                    .max_h(tall)
                    .h(tall)
                    .self_start()
                    .flex()
                    .flex_col()
                    .rounded(ui(12.))
                    .overflow_hidden()
                    .bg(panel)
                    .border_1()
                    .border_color(line)
                    .shadow_lg()
                    .text_size(ui(12.5))
                    .child(
                        div()
                            .px(ui(22.))
                            .pt(ui(18.))
                            .pb(ui(14.))
                            .child(
                                div()
                                    .text_size(ui(15.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .child(div().pt(ui(5.)).text_color(muted).child(said)),
                    )
                    .child(
                        div()
                            .px(ui(22.))
                            .pb(ui(10.))
                            .flex()
                            .gap(ui(10.))
                            .child(head(mine))
                            .child(head(theirs)),
                    )
                    .child(
                        div().flex_1().min_h_0().child(
                            list(
                                self.list.clone(),
                                cx.processor(|this, at, _, cx| this.part(at, cx)),
                            )
                            .size_full(),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(ui(6.))
                            .p(ui(12.))
                            .border_t_1()
                            .border_color(line)
                            .child(button(all_mine, false, cx, does(|c, cx| c.all(false, cx))))
                            .child(button(all_theirs, false, cx, does(|c, cx| c.all(true, cx))))
                            .child(div().flex_1())
                            .child(button(
                                say!("Cancel"),
                                false,
                                cx,
                                does(|_, cx| cx.emit(Closed)),
                            ))
                            .child(button(
                                say!("Keep what is chosen"),
                                true,
                                cx,
                                does(Self::keep),
                            )),
                    ),
            )
            .with_animation(
                "compare",
                Animation::new(std::time::Duration::from_millis(120)).with_easing(ease_out_quint()),
                |d, t| d.opacity(t),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_each_changed_stays() {
        let base = "# A\n\none\ntwo\nthree\nfour\nfive";
        let mine = "# A\n\none!\ntwo\nthree\nfour\nfive mine";
        let theirs = "# A\r\n\r\none\r\ntwo\r\nthree and a half\r\nfour\r\nfive theirs\r\n";
        let mut found = parts(Some(base), mine, theirs);
        let known: Vec<_> = found.iter().map(|p| (p.theirs, p.both)).collect();
        assert_eq!(known, [(false, false), (true, false), (false, true)]);
        let text = joined(mine, theirs, "\n", &found);
        assert_eq!(text, "# A\n\none!\ntwo\nthree and a half\nfour\nfive mine");
        found.iter_mut().for_each(|p| p.theirs = true);
        let text = joined(mine, theirs, "\n", &found);
        assert_eq!(text, theirs.replace('\r', ""));
        assert!(
            parts(None, mine, theirs)
                .iter()
                .all(|p| p.both && !p.theirs)
        );
        assert!(parts(None, "a\nb", "a\r\nb").is_empty());
    }
}
