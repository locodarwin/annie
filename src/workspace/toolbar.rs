//! The toolbar under the title: what is done most to text, and how the document is shown.
//! What there is no room for goes into a menu at its end.

use gpui::{
    AnyElement, Bounds, Context, Div, Focusable, FontWeight, MouseButton, Pixels, Role,
    SharedString, Stateful, Toggled, Window, canvas, div, point, prelude::*, px, svg,
};

use super::Workspace;
use crate::commands::{self, Command, Run};
use crate::editor::write::{HEADINGS, Here};
use crate::menu::Items;
use crate::settings::{self, Settings};
use crate::spoken::called;
use crate::theme::{self, Theme, ui};

const BUTTON: f32 = 30.;
/// The line between two groups, with the room around it.
const LINE: f32 = 15.;
const KIND: f32 = 118.;
const MODES: f32 = 252.;
const MODE: f32 = 98.;

const UNDO: &[(Command, &str)] = &[
    (Command::Undo, "icons/undo.svg"),
    (Command::Redo, "icons/redo.svg"),
];
const MARKS: &[(Command, &str)] = &[
    (Command::Bold, "B"),
    (Command::Italic, "I"),
    (Command::Strike, "S"),
    (Command::Code, "icons/code.svg"),
    (Command::Link, "icons/link.svg"),
];
const LISTS: &[(Command, &str)] = &[
    (Command::BulletList, "icons/list.svg"),
    (Command::NumberedList, "icons/numbers.svg"),
    (Command::TaskList, "icons/task.svg"),
];
const BLOCKS: &[(Command, &str)] = &[
    (Command::Quote, "icons/quote.svg"),
    (Command::CodeBlock, "icons/code-block.svg"),
    (Command::Table, "icons/table.svg"),
    (Command::Picture, "icons/picture.svg"),
    (Command::Rule, "icons/rule.svg"),
];
const SHOWN: [(Command, &str); 4] = [
    (Command::Live, "Live"),
    (Command::Preview, "Preview"),
    (Command::Source, "Source"),
    (Command::Reading, "Reading"),
];

/// What a button is called and its keys, while the pointer rests on it.
struct Tip(SharedString, SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        div().pt(ui(16.)).child(
            div()
                .px(ui(9.))
                .py(ui(4.))
                .flex()
                .gap(ui(10.))
                .rounded(ui(7.))
                .bg(theme.panel)
                .text_color(theme.text)
                .border_1()
                .border_color(theme.line)
                .shadow_md()
                .font_family("Inter")
                .text_size(ui(12.))
                .child(self.0.clone())
                .when(!self.1.is_empty(), |d| {
                    d.child(div().text_color(theme.muted).child(self.1.clone()))
                }),
        )
    }
}

/// Says what a button does, with its keys, once the pointer rests on it.
pub(super) fn tipped(button: Stateful<Div>, command: Command) -> Stateful<Div> {
    button.tooltip(move |_, cx| {
        let title = commands::info(command).title;
        let title = title.trim_end_matches('…');
        let keys = settings::key(command, cx);
        cx.new(|_| Tip(title.into(), keys.into())).into()
    })
}

/// The groups that there is room for, in their order, and whether the ways of showing the
/// document fit beside each other. `room` is in the measures above.
fn fitting(room: f32) -> ([bool; 3], bool) {
    let wide = |group: &[(Command, &str)]| group.len() as f32 * BUTTON + LINE;
    // Always there: the kind of text, its marks, and the menu for the rest.
    let least = 24. + KIND + LINE + wide(MARKS) + BUTTON;
    let groups = [wide(UNDO), wide(LISTS), wide(BLOCKS)];
    let all: f32 = groups.iter().sum();
    if least + all + MODES <= room {
        return ([true; 3], true);
    }
    let mut left = room - least - MODE;
    let mut shown = [false; 3];
    for at in [0, 1, 2] {
        if groups[at] > left {
            break;
        }
        left -= groups[at];
        shown[at] = true;
    }
    (shown, false)
}

impl Workspace {
    /// Does it to the text, wherever the focus was.
    fn press(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.editor().focus_handle(cx), cx);
        window.dispatch_action(Box::new(Run(command)), cx);
    }

    fn tool(
        &self,
        (command, sign): (Command, &'static str),
        here: &Here,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (hover, accent, text) = (theme.hover, theme.accent, theme.text);
        let on = here.on.contains(&command);
        let works = match command {
            Command::Undo => here.undo,
            Command::Redo => here.redo,
            _ => here.marks,
        };
        let ink = match (works, on) {
            (false, _) => text.opacity(0.28),
            (_, true) => accent,
            _ => text.opacity(0.82),
        };
        let marks = MARKS.iter().any(|(c, _)| *c == command);
        let button = div()
            .id(commands::name(command))
            .role(Role::Button)
            .aria_label(commands::info(command).title)
            .aria_keyshortcuts(settings::key(command, cx))
            .when(marks, |d| d.aria_toggled(Toggled::from(on)))
            .size(ui(BUTTON - 2.))
            .mr(ui(2.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(ui(6.))
            .text_color(ink)
            .when(on, |d| d.bg(accent.opacity(0.13)))
            .when(works, |d| {
                d.when(!on, |d| d.hover(move |d| d.bg(hover)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.press(command, window, cx);
                    }))
            })
            .map(|d| match command {
                Command::Bold => d.font_weight(FontWeight::BOLD),
                Command::Italic => d.italic(),
                Command::Strike => d.line_through(),
                _ => d,
            })
            .child(match sign.ends_with(".svg") {
                true => svg()
                    .path(sign)
                    .size(ui(16.))
                    .text_color(ink)
                    .into_any_element(),
                false => sign.into_any_element(),
            });
        tipped(button, command).into_any_element()
    }

    /// Something that opens a menu under itself.
    fn opens(
        &self,
        id: &'static str,
        said: String,
        works: bool,
        items: impl Fn(&Workspace, &gpui::App) -> Items + 'static,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let hover = cx.global::<Theme>().hover;
        let places = self.openers.clone();
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(said)
            .relative()
            .h(ui(BUTTON - 2.))
            .flex_none()
            .flex()
            .items_center()
            .rounded(ui(6.))
            .child(
                canvas(
                    move |bounds: Bounds<Pixels>, _, _| {
                        places.borrow_mut().insert(id, bounds);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .when(works, |d| {
                d.hover(move |d| d.bg(hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let place = this.openers.borrow().get(id).copied().unwrap_or_default();
                        let at = point(place.left(), place.bottom() + ui(5.));
                        let items = items(this, cx);
                        // Closing it goes back to the text, which is what it is for.
                        window.focus(&this.editor().focus_handle(cx), cx);
                        this.show_menu(at, &items, window, cx);
                    }))
            })
    }

    pub(super) fn toolbar(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !cx.global::<Settings>().toolbar || self.bare.is_some() {
            return None;
        }
        let here = self.editor().read(cx).here(cx);
        let theme = cx.global::<Theme>();
        let (line, text, page) = (theme.line, theme.text, theme.background);
        let dark = page.l < 0.5;
        let room = f32::from(window.viewport_size().width) / theme::ui_scale();
        let ([undo, lists, blocks], spread) = fitting(room);
        let between = || {
            let line = div().w(px(1.)).h(ui(16.)).bg(line);
            let around = div().w(ui(LINE)).pr(ui(2.)).flex().flex_none();
            around.justify_center().child(line).into_any_element()
        };
        let down = |ink| svg().path("icons/down.svg").size(ui(12.)).text_color(ink);

        let mut all = Vec::new();
        let group = |tools: &[(Command, &'static str)], cx: &mut Context<Self>| {
            let tools = tools.iter().map(|tool| self.tool(*tool, &here, cx));
            tools.collect::<Vec<_>>()
        };
        if undo {
            all.extend(group(UNDO, cx));
            all.push(between());
        }
        let kind = commands::info(here.kind).title;
        let kind = if here.kind == Command::Paragraph {
            "Paragraph"
        } else {
            kind
        };
        let ink = text.opacity(if here.marks { 0.82 } else { 0.28 });
        let kinds = |this: &Workspace, cx: &gpui::App| -> Items {
            HEADINGS.map(|c| this.command_item(c, cx)).into()
        };
        all.push(
            self.opens(
                "kind",
                format!("Kind of text: {kind}"),
                here.marks,
                kinds,
                cx,
            )
            .w(ui(KIND))
            .px(ui(9.))
            .justify_between()
            .text_color(ink)
            .child(kind)
            .child(down(ink.opacity(0.6)))
            .into_any_element(),
        );
        all.push(between());
        all.extend(group(MARKS, cx));
        for (shown, tools) in [(lists, LISTS), (blocks, BLOCKS)] {
            if shown {
                all.push(between());
                all.extend(group(tools, cx));
            }
        }
        if !(undo && lists && blocks) {
            let rest = move |this: &Workspace, cx: &gpui::App| -> Items {
                let mut items = Items::new();
                for (shown, tools) in [(undo, UNDO), (lists, LISTS), (blocks, BLOCKS)] {
                    if !shown {
                        if !items.is_empty() {
                            items.push(None);
                        }
                        items.extend(tools.iter().map(|(c, _)| this.command_item(*c, cx)));
                    }
                }
                items
            };
            let more = svg().path("icons/more.svg").size(ui(16.));
            all.push(
                self.opens("more", "More".into(), here.writes, rest, cx)
                    .w(ui(BUTTON - 2.))
                    .justify_center()
                    .child(more.text_color(ink))
                    .into_any_element(),
            );
        }

        let modes = match spread {
            true => {
                // What is chosen is nearer to the light.
                let chosen = if dark { text.opacity(0.14) } else { page };
                let one = |(command, name): (Command, &'static str)| {
                    let on = here.mode == command;
                    let one = div()
                        .id(name)
                        .role(Role::RadioButton)
                        .aria_label(commands::info(command).title)
                        .aria_toggled(Toggled::from(on))
                        .px(ui(9.))
                        .h(ui(22.))
                        .flex()
                        .items_center()
                        .rounded(ui(5.))
                        .border_1()
                        .map(|d| match on {
                            true => d.bg(chosen).border_color(line).shadow_xs(),
                            false => d
                                .border_color(gpui::transparent_black())
                                .text_color(text.opacity(0.62))
                                .hover(move |d| d.text_color(text)),
                        })
                        .child(name)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.press(command, window, cx);
                        }));
                    tipped(one, command)
                };
                called(div().id("modes"), Role::RadioGroup, "How it is shown")
                    .flex()
                    .flex_none()
                    .p(ui(2.))
                    .rounded(ui(7.))
                    .bg(text.opacity(0.055))
                    .children(SHOWN.map(one))
                    .into_any_element()
            }
            false => {
                let name = SHOWN.iter().find(|(c, _)| *c == here.mode);
                let name = name.map_or("Live", |(_, name)| name);
                let modes = |this: &Workspace, cx: &gpui::App| -> Items {
                    SHOWN.map(|(c, _)| this.command_item(c, cx)).into()
                };
                self.opens("mode", format!("How it is shown: {name}"), true, modes, cx)
                    .px(ui(9.))
                    .gap(ui(6.))
                    .text_color(text.opacity(0.82))
                    .child(name)
                    .child(down(text.opacity(0.5)))
                    .into_any_element()
            }
        };
        let bar = called(div().id("toolbar"), Role::Toolbar, "Toolbar")
            .flex_none()
            .w_full()
            .h(ui(38.))
            .px(ui(8.))
            .flex()
            .items_center()
            .overflow_hidden()
            .border_b_1()
            .border_color(line)
            .text_size(ui(12.5))
            // The text keeps the focus, and with it what is selected.
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
            })
            .children(all)
            .child(div().flex_1())
            .child(modes);
        Some(bar.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_window_shows_less() {
        assert_eq!(fitting(1100.), ([true; 3], true));
        assert_eq!(fitting(800.), ([true; 3], false));
        assert_eq!(fitting(650.), ([true, true, false], false));
        assert_eq!(fitting(300.), ([false; 3], false));
    }
}
