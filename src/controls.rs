//! Small things to choose with, for windows that ask.

use gpui::{App, Div, ElementId, SharedString, Window, div, prelude::*, px};

use crate::theme::Theme;

/// A few choices beside each other, one of them taken.
pub fn choices(
    id: &'static str,
    labels: &[SharedString],
    chosen: usize,
    cx: &App,
    pick: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let theme = cx.global::<Theme>();
    let (text, line) = (theme.text, theme.line);
    // What is chosen is nearer to the light.
    let page = match theme.background.l < 0.5 {
        true => text.opacity(0.14),
        false => theme.background,
    };
    let one = |(i, label): (usize, &SharedString)| {
        let pick = pick.clone();
        div()
            .id(ElementId::from((id, i)))
            .px(px(11.))
            .py(px(4.))
            .rounded(px(6.))
            .border_1()
            .cursor_pointer()
            .map(|d| match i == chosen {
                true => d.bg(page).border_color(line).shadow_xs(),
                false => d
                    .border_color(gpui::transparent_black())
                    .text_color(text.opacity(0.62))
                    .hover(move |d| d.text_color(text)),
            })
            .child(label.clone())
            .on_click(move |_, window, cx| pick(i, window, cx))
    };
    div()
        .flex()
        .flex_wrap()
        .p(px(2.))
        .gap(px(1.))
        .rounded(px(8.))
        .bg(text.opacity(0.055))
        .children(labels.iter().enumerate().map(one))
}

/// On or off.
pub fn switch(
    id: &'static str,
    on: bool,
    cx: &App,
    turn: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let theme = cx.global::<Theme>();
    let (accent, text, page) = (theme.accent, theme.text, theme.background);
    div()
        .id(id)
        .w(px(32.))
        .h(px(18.))
        .p(px(2.))
        .flex()
        .rounded_full()
        .cursor_pointer()
        .bg(if on { accent } else { text.opacity(0.2) })
        .when(on, |d| d.justify_end())
        .child(div().size(px(14.)).rounded_full().bg(page).shadow_xs())
        .on_click(move |_, window, cx| turn(!on, window, cx))
}

/// The two ways out of a window that asks, or one of them.
pub fn button(
    label: impl Into<SharedString>,
    first: bool,
    cx: &App,
    click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let theme = cx.global::<Theme>();
    let (accent, page, hover) = (theme.accent, theme.background, theme.hover);
    let label = label.into();
    div()
        .id(ElementId::from(label.clone()))
        .px(px(14.))
        .py(px(6.))
        .rounded(px(7.))
        .cursor_pointer()
        .font_weight(gpui::FontWeight::MEDIUM)
        .map(|d| match first {
            true => d
                .bg(accent)
                .text_color(page)
                .hover(move |d| d.bg(accent.opacity(0.88))),
            false => d.hover(move |d| d.bg(hover)),
        })
        .child(label)
        .on_click(move |_, window, cx| click(window, cx))
}
