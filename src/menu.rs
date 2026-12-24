//! A menu at the pointer.

use std::rc::Rc;

use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, Pixels, Point, SharedString, Window,
    anchored, deferred, div, prelude::*, px,
};

use crate::commands::{Command, Run};
use crate::theme::Theme;

pub struct Item {
    pub label: SharedString,
    pub keys: SharedString,
    pub act: Rc<dyn Fn(&mut Window, &mut App)>,
}

/// None is a line between groups.
pub type Items = Vec<Option<Item>>;

pub fn item(
    label: impl Into<SharedString>,
    act: impl Fn(&mut Window, &mut App) + 'static,
) -> Option<Item> {
    Some(Item {
        label: label.into(),
        keys: "".into(),
        act: Rc::new(act),
    })
}

pub struct Closed;

impl EventEmitter<Closed> for Menu {}

pub struct Menu {
    at: Point<Pixels>,
    items: Items,
    chosen: Option<usize>,
    focus: FocusHandle,
}

impl Menu {
    pub fn new(at: Point<Pixels>, items: Items, cx: &mut Context<Self>) -> Self {
        Menu {
            at,
            items,
            chosen: None,
            focus: cx.focus_handle(),
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.items.len() as isize;
        let mut at = self
            .chosen
            .map_or(if by > 0 { -1 } else { count }, |c| c as isize);
        loop {
            at = (at + by).rem_euclid(count);
            if self.items[at as usize].is_some() {
                break;
            }
        }
        self.chosen = Some(at as usize);
        cx.notify();
    }

    fn choose(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(Closed);
        if let Some(Some(item)) = self.items.get(at) {
            let act = item.act.clone();
            // Once the menu is gone and the focus is back.
            window.defer(cx, move |window, cx| act(window, cx));
        }
    }

    fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            Command::Down => self.step(1, cx),
            Command::Up => self.step(-1, cx),
            Command::Newline => {
                if let Some(at) = self.chosen {
                    self.choose(at, window, cx);
                }
            }
            _ => {}
        }
    }
}

impl Focusable for Menu {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Menu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let (hover, line, muted) = (theme.hover, theme.line, theme.muted);
        let menu = div()
            .track_focus(&self.focus)
            .occlude()
            .min_w(px(190.))
            .p(px(5.))
            .rounded(px(10.))
            .bg(theme.panel)
            .text_color(theme.text)
            .border_1()
            .border_color(line)
            .shadow_lg()
            .text_size(px(12.5))
            .on_action(cx.listener(|this, Run(c): &Run, window, cx| this.run(*c, window, cx)))
            .on_key_down(cx.listener(|_, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    cx.emit(Closed);
                }
            }))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(Closed)));
        let items = self.items.iter().enumerate().map(|(at, item)| {
            let Some(item) = item else {
                let rule = div().h(px(1.)).mx(px(8.)).my(px(5.)).bg(line);
                return rule.into_any_element();
            };
            div()
                .id(at)
                .px(px(11.))
                .h(px(28.))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(28.))
                .rounded(px(6.))
                .when(self.chosen == Some(at), |d| d.bg(hover))
                .child(item.label.clone())
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(muted)
                        .child(item.keys.clone()),
                )
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if this.chosen != Some(at) {
                        this.chosen = Some(at);
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, window, cx| this.choose(at, window, cx)))
                .into_any_element()
        });
        let menu = menu.children(items.collect::<Vec<_>>());
        deferred(
            anchored()
                .position(self.at)
                .snap_to_window_with_margin(px(18.))
                .child(menu),
        )
        .with_priority(1)
    }
}
