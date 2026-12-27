//! A menu at the pointer or under a button, whose items can hold menus of their own.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, MouseButton, Pixels, Point,
    Role, ScrollHandle, SharedString, Window, anchored, deferred, div, point, prelude::*, px, svg,
};

use crate::commands::{Command, Run};
use crate::lang::say;
use crate::theme::{Theme, ui};

#[derive(Clone)]
pub struct Item {
    pub label: SharedString,
    pub keys: SharedString,
    pub act: Act,
    /// The menu it opens, if that is what it does.
    inside: Items,
    /// What it is now, and what makes it less and more, for something that has a size. The
    /// menu stays open for that.
    size: Option<Size>,
    /// Whether it is on, for something that can be.
    on: bool,
}

#[derive(Clone)]
pub struct Size {
    pub now: fn(&App) -> String,
    pub less: Act,
    pub more: Act,
}

pub type Act = Rc<dyn Fn(&mut Window, &mut App)>;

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
        inside: Vec::new(),
        size: None,
        on: false,
    })
}

/// Something that is on or off.
pub fn ticked(
    on: bool,
    label: &'static str,
    act: impl Fn(&mut Window, &mut App) + 'static,
) -> Option<Item> {
    let mut item = item(label, act)?;
    item.on = on;
    Some(item)
}

/// Something with a size, which `act` makes the usual one again.
pub fn sized(
    label: &'static str,
    act: impl Fn(&mut Window, &mut App) + 'static,
    size: Size,
) -> Option<Item> {
    let mut item = item(label, act)?;
    item.size = Some(size);
    Some(item)
}

pub fn sub(label: &'static str, inside: Items) -> Option<Item> {
    let mut item = item(label, |_, _| {})?;
    item.inside = inside;
    Some(item)
}

pub struct Closed;

impl EventEmitter<Closed> for Menu {}

pub struct Menu {
    at: Point<Pixels>,
    items: Items,
    chosen: Option<usize>,
    /// The one chosen in the menu that is open inside this one.
    within: Option<usize>,
    /// How far down the menu and the one beside it are, if they are taller than the window.
    scroll: ScrollHandle,
    beside: ScrollHandle,
    focus: FocusHandle,
}

/// The room a menu keeps to the sides of the window, whose shadow is a part of it.
const AROUND: Pixels = px(18.);

fn kept(panel: AnyElement) -> impl IntoElement {
    div().p(AROUND).child(panel)
}

/// The next item that isn't a line.
fn next(items: &Items, from: Option<usize>, by: isize) -> Option<usize> {
    let count = items.len() as isize;
    let mut at = from.map_or(if by > 0 { -1 } else { count }, |c| c as isize);
    for _ in 0..count {
        at = (at + by).rem_euclid(count);
        if items[at as usize].is_some() {
            return Some(at as usize);
        }
    }
    None
}

impl Menu {
    pub fn new(at: Point<Pixels>, items: Items, cx: &mut Context<Self>) -> Self {
        // A menu of menus shows what the first of them holds.
        let nested = matches!(items.first(), Some(Some(first)) if !first.inside.is_empty());
        Menu {
            at,
            items,
            chosen: nested.then_some(0),
            within: None,
            scroll: ScrollHandle::new(),
            beside: ScrollHandle::new(),
            focus: cx.focus_handle(),
        }
    }

    fn inside(&self) -> Option<&Items> {
        let item = self.items.get(self.chosen?)?.as_ref()?;
        (!item.inside.is_empty()).then_some(&item.inside)
    }

    fn choose(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        if !item.inside.is_empty() {
            return;
        }
        if item.size.is_some() {
            (item.act)(window, cx);
            return cx.notify();
        }
        cx.emit(Closed);
        // Once the menu is gone and the focus is back.
        window.defer(cx, move |window, cx| (item.act)(window, cx));
    }

    fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let by = if command == Command::Down { 1 } else { -1 };
        let size = self
            .chosen
            .and_then(|at| self.items.get(at)?.as_ref()?.size.clone());
        if let (Command::Left | Command::Right, Some(size)) = (command, size) {
            let act = if command == Command::Right {
                size.more
            } else {
                size.less
            };
            act(window, cx);
            return cx.notify();
        }
        match (command, self.inside(), self.within) {
            (Command::Up | Command::Down, Some(inside), Some(at)) => {
                self.within = next(inside, Some(at), by)
            }
            (Command::Up | Command::Down, ..) => self.chosen = next(&self.items, self.chosen, by),
            (Command::Right | Command::Newline, Some(inside), None) => {
                self.within = next(inside, None, 1)
            }
            (Command::Left, ..) => self.within = None,
            (Command::Newline, Some(inside), Some(at)) => {
                if let Some(Some(item)) = inside.get(at).cloned() {
                    self.choose(item, window, cx);
                }
            }
            (Command::Newline, None, _) => {
                let item = self.chosen.and_then(|at| self.items.get(at));
                if let Some(Some(item)) = item.cloned() {
                    self.choose(item, window, cx);
                }
            }
            // Its own key closes it.
            (Command::Menu, ..) => cx.emit(Closed),
            _ => {}
        }
        if let Some(at) = self.chosen {
            self.scroll.scroll_to_item(at);
        }
        if let Some(at) = self.within {
            self.beside.scroll_to_item(at);
        }
        cx.notify();
    }

    /// Less, how much it is, and more.
    fn sizer(&self, size: &Size, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (hover, muted) = (theme.text.opacity(0.1), theme.muted);
        let button = |name: &'static str, sign: &'static str, act: Act| {
            div()
                .id(name)
                .role(Role::Button)
                .aria_label(name)
                .w(ui(24.))
                .h(ui(22.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(ui(5.))
                .hover(move |d| d.bg(hover))
                .child(sign)
                .on_click(cx.listener(move |_, _, window, cx| {
                    cx.stop_propagation();
                    act(window, cx);
                    cx.notify();
                }))
        };
        let now = div().w(ui(42.)).flex().justify_center();
        div()
            .flex()
            .items_center()
            .mr(ui(-6.))
            .rounded(ui(6.))
            .bg(theme.text.opacity(0.055))
            .child(button(say!("Smaller"), "−", size.less.clone()))
            .child(now.text_color(muted).child((size.now)(cx)))
            .child(button(say!("Larger"), "+", size.more.clone()))
            .into_any_element()
    }

    fn panel(
        &self,
        items: &Items,
        within: bool,
        most: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (hover, line, muted) = (theme.hover, theme.line, theme.muted);
        let (panel, text) = (theme.panel, theme.text);
        let chosen = if within { self.within } else { self.chosen };
        let mut rows = Vec::new();
        for (at, item) in items.iter().enumerate() {
            let Some(item) = item else {
                let rule = div().h(px(1.)).mx(ui(8.)).my(ui(5.)).bg(line);
                rows.push(rule.into_any_element());
                continue;
            };
            let act = item.clone();
            let open = !within && chosen == Some(at) && !item.inside.is_empty();
            let now = chosen == Some(at);
            let row = div()
                .id(at)
                .role(Role::MenuItem)
                .aria_label(item.label.clone())
                .when(!item.keys.is_empty(), |d| {
                    d.aria_keyshortcuts(item.keys.clone())
                })
                .when(!item.inside.is_empty(), |d| d.aria_expanded(open))
                .when(now && !(open && self.within.is_some()), |d| {
                    d.aria_active_descendant()
                })
                .relative()
                .px(ui(11.))
                .h(ui(if within { 26. } else { 28. }))
                .flex()
                .items_center()
                .justify_between()
                .gap(ui(28.))
                .rounded(ui(6.))
                .when(chosen == Some(at), |d| d.bg(hover))
                .child(div().whitespace_nowrap().child(item.label.clone()))
                .map(|d| match item.inside.is_empty() {
                    true if let Some(size) = &item.size => d.child(self.sizer(size, cx)),
                    true if item.on => {
                        let tick = svg().path("icons/check.svg").size(ui(13.));
                        d.aria_toggled(gpui::Toggled::True)
                            .child(tick.text_color(text))
                    }
                    true => d.child(
                        div()
                            .whitespace_nowrap()
                            .text_size(ui(12.))
                            .text_color(muted)
                            .child(item.keys.clone()),
                    ),
                    false => d.child(
                        svg()
                            .path("icons/right.svg")
                            .size(ui(12.))
                            .text_color(muted),
                    ),
                })
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    let before = (this.chosen, this.within);
                    match within {
                        true => this.within = Some(at),
                        false if this.chosen != Some(at) => {
                            (this.chosen, this.within) = (Some(at), None);
                            this.beside.set_offset(point(px(0.), px(0.)));
                        }
                        false => {}
                    }
                    if before != (this.chosen, this.within) {
                        cx.notify();
                    }
                }))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.choose(act.clone(), window, cx)),
                );
            rows.push(row.into_any_element());
        }
        let scroll = if within { &self.beside } else { &self.scroll };
        div()
            .id(if within { "inside" } else { "items" })
            .occlude()
            .max_h(most)
            .overflow_y_scroll()
            .track_scroll(scroll)
            .min_w(ui(if within { 230. } else { 170. }))
            .p(ui(5.))
            .rounded(ui(10.))
            .bg(panel)
            .text_color(text)
            .border_1()
            .border_color(line)
            .shadow_lg()
            .text_size(ui(12.5))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(rows)
            .into_any_element()
    }
}

impl Focusable for Menu {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Menu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = window.viewport_size();
        let most = size.height - AROUND * 2.;
        // Beside its item, which is where it was drawn the last time.
        let place = self.chosen.and_then(|at| self.scroll.bounds_for_item(at));
        let inside = self.inside().zip(place).map(|(inside, place)| {
            let top = place.top() + self.scroll.offset().y;
            let at = point(place.right() + ui(2.), top - ui(6.));
            let panel = self.panel(inside, true, most, cx);
            anchored()
                .position(at - point(AROUND, AROUND))
                .snap_to_window()
                .child(kept(panel))
        });
        // A click anywhere else only closes it.
        let around = div()
            .id("menu")
            .role(Role::Menu)
            .aria_label(say!("Menu"))
            .track_focus(&self.focus)
            .w(size.width)
            .h(size.height)
            .occlude()
            .on_action(cx.listener(|this, Run(c): &Run, window, cx| this.run(*c, window, cx)))
            .on_key_down(cx.listener(|_, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    cx.emit(Closed);
                }
            }))
            .on_any_mouse_down(cx.listener(|_, _, _, cx| cx.emit(Closed)))
            .child(
                anchored()
                    .position(self.at - point(AROUND, AROUND))
                    .snap_to_window()
                    .child(kept(self.panel(&self.items, false, most, cx))),
            )
            .children(inside);
        let corner = anchored().position(point(ui(0.), ui(0.))).child(around);
        deferred(corner).with_priority(1)
    }
}
