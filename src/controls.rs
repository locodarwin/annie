//! Small things to choose with, for windows that ask. All of them can be pressed with the
//! pointer, with Enter or Space, and by a screen reader.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, BoxShadow, Div, ElementId, MouseButton, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, Role, SharedString, Stateful, Toggled, Window, canvas, div, point, prelude::*,
    px,
};

use crate::commands::{Command, Run};
use crate::lang::say;
use crate::theme::{Theme, ui};

/// Makes something that can be pressed, and reached with Tab.
pub fn pressable(
    it: Stateful<Div>,
    role: Role,
    label: impl Into<SharedString>,
    cx: &App,
    press: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let accent = cx.global::<Theme>().accent;
    let press = Rc::new(press);
    let entered = press.clone();
    it.role(role)
        .aria_label(label)
        .focusable()
        .tab_stop(true)
        .focus_visible(move |s| s.shadow(ring(accent)))
        .cursor_pointer()
        .on_click(move |_, window, cx| press(window, cx))
        // Enter is a command everywhere else.
        .on_action(move |Run(command): &Run, window, cx| match command {
            Command::Newline => entered(window, cx),
            _ => cx.propagate(),
        })
}

fn ring(accent: gpui::Hsla) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: accent.opacity(0.6),
        offset: point(ui(0.), ui(0.)),
        blur_radius: ui(0.),
        spread_radius: ui(2.),
        inset: true,
    }]
}

/// Moves with Tab from one thing to the next, for the window that asks. True if it did.
pub fn tabbed(command: Command, window: &mut Window, cx: &mut App) -> bool {
    match command {
        Command::Indent => window.focus_next(cx),
        Command::Outdent => window.focus_prev(cx),
        _ => return false,
    }
    true
}

/// A few choices beside each other, one of them taken.
pub fn choices(
    id: &'static str,
    labels: &[SharedString],
    chosen: usize,
    cx: &App,
    pick: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
) -> Stateful<Div> {
    let theme = cx.global::<Theme>();
    let (text, line) = (theme.text, theme.line);
    // What is chosen is nearer to the light.
    let page = match theme.background.l < 0.5 {
        true => text.opacity(0.14),
        false => theme.background,
    };
    let one = |(i, label): (usize, &SharedString)| {
        let pick = pick.clone();
        let it = div()
            .id(ElementId::from((id, i)))
            .px(ui(11.))
            .py(ui(4.))
            .rounded(ui(6.))
            .border_1()
            .map(|d| match i == chosen {
                true => d.bg(page).border_color(line).shadow_xs(),
                false => d
                    .border_color(gpui::transparent_black())
                    .text_color(text.opacity(0.62))
                    .hover(move |d| d.text_color(text)),
            })
            .child(label.clone());
        pressable(it, Role::RadioButton, label.clone(), cx, move |w, cx| {
            pick(i, w, cx)
        })
        .aria_toggled(Toggled::from(i == chosen))
        .aria_position_in_set(i)
        .aria_size_of_set(labels.len())
    };
    div()
        .id(id)
        .role(Role::RadioGroup)
        .aria_label(id.replace('-', " "))
        .flex()
        .flex_wrap()
        .p(ui(2.))
        .gap(px(1.))
        .rounded(ui(8.))
        .bg(text.opacity(0.055))
        .children(labels.iter().enumerate().map(one))
}

/// On or off.
pub fn switch(
    id: &'static str,
    label: impl Into<SharedString>,
    on: bool,
    cx: &App,
    turn: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let theme = cx.global::<Theme>();
    let (accent, text, page) = (theme.accent, theme.text, theme.background);
    let it = div()
        .id(id)
        .w(ui(32.))
        .h(ui(18.))
        .p(ui(2.))
        .flex()
        .flex_none()
        .rounded_full()
        .bg(if on { accent } else { text.opacity(0.2) })
        .when(on, |d| d.justify_end())
        .child(div().size(ui(14.)).rounded_full().bg(page).shadow_xs());
    pressable(it, Role::Switch, label, cx, move |w, cx| turn(!on, w, cx))
        .aria_toggled(Toggled::from(on))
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
    let it = div()
        .id(ElementId::from(label.clone()))
        .px(ui(14.))
        .py(ui(6.))
        .rounded(ui(7.))
        .font_weight(gpui::FontWeight::MEDIUM)
        .map(|d| match first {
            true => d
                .bg(accent)
                .text_color(page)
                .hover(move |d| d.bg(accent.opacity(0.88))),
            false => d.hover(move |d| d.bg(hover)),
        })
        .child(label.clone());
    pressable(it, Role::Button, label, cx, click)
}

/// What is chosen from a longer list, which pressing it opens.
pub fn opener(
    id: &'static str,
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    cx: &App,
    open: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let theme = cx.global::<Theme>();
    let (text, line, hover) = (theme.text, theme.line, theme.hover);
    let (label, value) = (label.into(), value.into());
    let it = div()
        .id(id)
        .max_w(ui(250.))
        .px(ui(11.))
        .py(ui(5.))
        .flex()
        .items_center()
        .gap(ui(9.))
        .rounded(ui(7.))
        .border_1()
        .border_color(line)
        .hover(move |d| d.bg(hover))
        .child(div().min_w_0().truncate().child(value.clone()))
        .child(
            div()
                .flex_none()
                .text_color(text.opacity(0.5))
                .text_size(ui(9.))
                .child("▾"),
        );
    pressable(it, Role::Button, format!("{label}: {value}"), cx, open)
}

/// A number, with a button for less of it and one for more.
pub fn stepper(
    id: &'static str,
    label: &'static str,
    shown: String,
    cx: &App,
    step: impl Fn(f32, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let theme = cx.global::<Theme>();
    let (text, hover) = (theme.text, theme.hover);
    let side = |sign: &'static str, by: f32, said: &str| {
        let step = step.clone();
        let it = div()
            .id(ElementId::from((id, (by + 2.) as usize)))
            .w(ui(26.))
            .h(ui(24.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(ui(6.))
            .text_color(text.opacity(0.7))
            .hover(move |d| d.bg(hover).text_color(text))
            .child(sign);
        let said = say!("{label}: {said}, now {shown}", label, said, shown);
        pressable(it, Role::Button, said, cx, move |w, cx| step(by, w, cx))
    };
    let (less, more) = (side("−", -1., "less"), side("+", 1., "more"));
    div()
        .flex()
        .items_center()
        .p(ui(2.))
        .rounded(ui(8.))
        .bg(text.opacity(0.055))
        .child(less)
        .child(div().min_w(ui(52.)).flex().justify_center().child(shown))
        .child(more)
}

/// Follows the pointer over something from when it is pressed there until it is let go, and
/// says where it is: from 0 to 1 both ways. Goes on top of what it is for.
pub fn pad(
    id: &'static str,
    moved: impl Fn(Point<f32>, bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let moved = Rc::new(moved);
    let bounds: Rc<Cell<Bounds<Pixels>>> = Rc::default();
    let at = |bounds: Bounds<Pixels>, at: Point<Pixels>| {
        let part =
            |at: Pixels, from: Pixels, size: Pixels| ((at - from) / size.max(px(1.))).clamp(0., 1.);
        point(
            part(at.x, bounds.origin.x, bounds.size.width),
            part(at.y, bounds.origin.y, bounds.size.height),
        )
    };
    let (measured, down) = (bounds.clone(), moved.clone());
    div()
        .id(id)
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .cursor(gpui::CursorStyle::Crosshair)
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            HELD.set(Some(id));
            down(at(bounds.get(), event.position), false, window, cx);
            cx.stop_propagation();
        })
        .child(
            canvas(
                move |bounds, _, _| measured.set(bounds),
                move |bounds, _, window, _| {
                    if HELD.get() != Some(id) {
                        return;
                    }
                    let (go, end) = (moved.clone(), moved.clone());
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase.capture() && HELD.get() == Some(id) {
                            go(at(bounds, event.position), false, window, cx);
                        }
                    });
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                        if phase.capture() && HELD.take() == Some(id) {
                            end(at(bounds, event.position), true, window, cx);
                        }
                    });
                },
            )
            .size_full(),
        )
        .into_any_element()
}

thread_local! {
    /// The pad that the pointer was pressed on. There is only one pointer.
    static HELD: Cell<Option<&'static str>> = const { Cell::new(None) };
}
