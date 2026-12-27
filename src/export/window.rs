//! The window that asks what to make of a document.

use gpui::{
    Animation, AnimationExt, AnyElement, App, Context, EventEmitter, FocusHandle, Focusable,
    KeyDownEvent, SharedString, Window, black, div, ease_out_quint, prelude::*,
};

use super::{Format, MARGINS, SIZES, Sheet};
use crate::commands::Run;
use crate::controls::{button, choices, switch};
use crate::lang::{say, word};
use crate::settings::Settings;
use crate::theme::{Theme, ui};

pub enum Event {
    Make(Format, Which),
    /// Another value for a setting.
    Set(&'static str, String),
    Closed,
}

/// What it is made of.
#[derive(Clone, Copy, PartialEq)]
pub enum Which {
    Document,
    Selection,
    /// Every document in the folder.
    Folder,
}

pub struct Exporter {
    focus: FocusHandle,
    pub format: Format,
    /// Of the document, or untitled.
    name: SharedString,
    /// The folder that can be exported as a whole.
    folder: Option<SharedString>,
    which: Which,
    /// There is a selection to choose.
    chosen: bool,
}

impl EventEmitter<Event> for Exporter {}

impl Focusable for Exporter {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Exporter {
    pub fn new(
        format: Format,
        name: SharedString,
        folder: Option<SharedString>,
        chosen: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        Exporter {
            focus: cx.focus_handle(),
            format,
            name,
            folder,
            which: Which::Document,
            chosen,
        }
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let at = Format::ALL.iter().position(|f| *f == self.format);
        let (at, count) = (at.unwrap_or(0), Format::ALL.len());
        match event.keystroke.key.as_str() {
            "escape" => cx.emit(Event::Closed),
            "enter" => cx.emit(Event::Make(self.format, self.which)),
            "right" | "down" => self.format = Format::ALL[(at + 1) % count],
            "left" | "up" => self.format = Format::ALL[(at + count - 1) % count],
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Choices for a setting that has one of a few values.
    fn setting(
        &self,
        key: &'static str,
        all: Vec<(String, SharedString)>,
        now: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.entity();
        let labels: Vec<SharedString> = all.iter().map(|(_, label)| label.clone()).collect();
        let chosen = all.iter().position(|(value, _)| value == now);
        let pick = move |i: usize, _: &mut Window, cx: &mut App| {
            let value = all[i].0.clone();
            this.update(cx, |_, cx| cx.emit(Event::Set(key, value)));
        };
        choices(key, &labels, chosen.unwrap_or(usize::MAX), cx, pick).into_any_element()
    }

    fn turned(
        &self,
        key: &'static str,
        name: &'static str,
        on: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.entity();
        let turn = move |on: bool, _: &mut Window, cx: &mut App| {
            this.update(cx, |_, cx| cx.emit(Event::Set(key, on.to_string())));
        };
        switch(key, name, on, cx, turn).into_any_element()
    }

    /// What there is to choose for the format.
    fn rows(&self, sheet: &Sheet, cx: &mut Context<Self>) -> Vec<(&'static str, AnyElement)> {
        let mut rows = Vec::new();
        let theme = match self.format {
            Format::Html | Format::Png => Some(("html-theme", &sheet.html_theme)),
            Format::Pdf => Some(("pdf-theme", &sheet.pdf_theme)),
            _ => None,
        };
        if let Some((key, now)) = theme {
            let mut all = vec![
                ("paper".to_owned(), say!("Paper").into()),
                ("current".to_owned(), say!("As on the screen").into()),
            ];
            if !all.iter().any(|(name, _)| name == now) {
                all.push((now.clone(), now.clone().into()));
            }
            rows.push((say!("Theme"), self.setting(key, all, now, cx)));
        }
        if self.format.has_paper() {
            let all = SIZES
                .iter()
                .map(|s| (s.0.to_owned(), word(s.1).into()))
                .collect();
            rows.push((say!("Paper"), self.setting("paper", all, sheet.paper, cx)));
            let all = MARGINS
                .iter()
                .map(|m| (m.0.to_owned(), word(m.1).into()))
                .collect();
            rows.push((
                say!("Margins"),
                self.setting("margins", all, sheet.margins, cx),
            ));
        }
        let pdf = self.format == Format::Pdf;
        let switches = [
            (
                say!("Landscape"),
                "landscape",
                sheet.landscape,
                self.format.has_paper(),
            ),
            (say!("Page numbers"), "page-numbers", sheet.numbers, pdf),
            (say!("Title on top"), "page-header", sheet.header, pdf),
            (say!("Contents"), "pdf-contents", sheet.contents, pdf),
            (say!("Bookmarks"), "pdf-bookmarks", sheet.bookmarks, pdf),
        ];
        let switches: Vec<_> = switches.into_iter().filter(|s| s.3).collect();
        if !switches.is_empty() {
            let both = |(name, key, on, _): (&'static str, &'static str, bool, bool)| {
                div()
                    .flex()
                    .items_center()
                    .gap(ui(8.))
                    .w(ui(186.))
                    .h(ui(28.))
                    .child(self.turned(key, name, on, cx))
                    .child(name)
            };
            let switches: Vec<_> = switches.into_iter().map(both).collect();
            let all = div().flex().flex_wrap().w(ui(570.)).children(switches);
            rows.push((say!("Pages"), all.into_any_element()));
        }
        rows
    }
}

impl Render for Exporter {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sheet = cx.global::<Settings>().sheet.clone();
        let rows = self.rows(&sheet, cx);
        let this = cx.entity();
        let formats: Vec<SharedString> = Format::ALL.iter().map(|f| f.title().into()).collect();
        let at = Format::ALL.iter().position(|f| *f == self.format);
        let formats = choices("format", &formats, at.unwrap_or(0), cx, {
            let this = this.clone();
            move |i, _, cx| {
                this.update(cx, |this, cx| {
                    this.format = Format::ALL[i];
                    cx.notify();
                })
            }
        });
        let mut which = vec![(Which::Document, self.name.clone())];
        which.extend(
            self.chosen
                .then(|| (Which::Selection, say!("The selection").into())),
        );
        if let Some(folder) = &self.folder {
            let every = say!("Every document in {folder}", folder);
            which.push((Which::Folder, every.into()));
        }
        let which = (which.len() > 1).then(|| {
            let labels: Vec<SharedString> = which.iter().map(|w| w.1.clone()).collect();
            let at = which.iter().position(|w| w.0 == self.which).unwrap_or(0);
            let this = this.clone();
            choices("which", &labels, at, cx, move |i, _, cx| {
                this.update(cx, |this, cx| {
                    this.which = which[i].0;
                    cx.notify();
                })
            })
            .into_any_element()
        });
        let theme = cx.global::<Theme>();
        let muted = theme.text.opacity(0.62);
        let row = |(name, control): (&'static str, AnyElement)| {
            div()
                .flex()
                .items_start()
                .min_h(ui(30.))
                .child(
                    div()
                        .w(ui(84.))
                        .flex_none()
                        .pt(ui(8.))
                        .line_height(ui(18.))
                        .text_color(muted)
                        .child(name),
                )
                .child(control)
        };
        let close = this.clone();
        let make = this.clone();
        // Under the bar, and with some room around it.
        let most = window.viewport_size().height - ui(42. + 76.) - gpui::px(40.);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .bg(black().opacity(0.22))
            .flex()
            .justify_center()
            .pt(ui(76.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|_, Run(command): &Run, window, cx| {
                if !crate::controls::tabbed(*command, window, cx) {
                    cx.propagate();
                }
            }))
            .child(
                div()
                    .id("export")
                    .w(ui(760.))
                    .max_w_full()
                    .max_h(most)
                    .overflow_y_scroll()
                    .self_start()
                    .p(ui(24.))
                    .flex()
                    .flex_col()
                    .gap(ui(8.))
                    .rounded(ui(12.))
                    .bg(theme.panel)
                    .border_1()
                    .border_color(theme.line)
                    .shadow_lg()
                    .text_size(ui(12.5))
                    .child(
                        div()
                            .text_size(ui(15.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .mb(ui(6.))
                            .child(say!("Export")),
                    )
                    .child(div().flex().child(formats))
                    .child(
                        div()
                            .text_color(muted)
                            .line_height(ui(20.))
                            .mt(ui(4.))
                            .mb(ui(8.))
                            .child(self.format.said()),
                    )
                    .children(which.map(|w| row((say!("Of"), w))))
                    .children(rows.into_iter().map(row))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(ui(6.))
                            .mt(ui(14.))
                            .child(button(say!("Cancel"), false, cx, move |_, cx| {
                                close.update(cx, |_, cx| cx.emit(Event::Closed))
                            }))
                            .child(button(say!("Export…"), true, cx, move |_, cx| {
                                make.update(cx, |this, cx| {
                                    cx.emit(Event::Make(this.format, this.which))
                                })
                            })),
                    ),
            )
            .with_animation(
                "exporter",
                Animation::new(std::time::Duration::from_millis(120)).with_easing(ease_out_quint()),
                |d, t| d.opacity(t),
            )
    }
}
