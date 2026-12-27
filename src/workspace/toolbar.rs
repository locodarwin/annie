//! The bar over the page: what is done most to text, the file's name, and how it is shown.
//! With several files open their tabs come first, and the rest goes under them.

use gpui::{
    AnyElement, Bounds, Context, Div, Focusable, FontWeight, MouseButton, Pixels, Role,
    SharedString, Stateful, TextRun, Toggled, Window, canvas, div, font, point, prelude::*, px,
    svg,
};

use super::Workspace;
use crate::commands::{self, Command, Run};
use crate::editor::write::Here;
use crate::lang::{say, text, word};
use crate::menu::Items;
use crate::settings::{self, Settings};
use crate::shell;
use crate::spoken::called;
use crate::theme::{self, Theme, ui};

const BUTTON: f32 = 30.;
/// The line between two groups, with the room around it.
const LINE: f32 = 15.;
/// The menu's button and the panel's, and those of the window.
const CORNER: f32 = 66.;
const WINDOW: f32 = 110.;

const MARKS: &[(Command, &str)] = &[
    (Command::Bold, "B"),
    (Command::Italic, "I"),
    (Command::Strike, "S"),
    (Command::Code, "icons/code.svg"),
    (Command::Link, "icons/link.svg"),
];
/// What a paragraph can be instead. None is a line between them.
const KINDS: &[Option<Command>] = {
    use Command::*;
    &[
        Some(Paragraph),
        Some(Heading1),
        Some(Heading2),
        Some(Heading3),
        None,
        Some(BulletList),
        Some(NumberedList),
        Some(TaskList),
        None,
        Some(Quote),
        Some(CodeBlock),
    ]
};
const INSERTS: &[Option<(Command, &str)>] = &[
    Some((Command::Table, text!("Table"))),
    Some((Command::Picture, text!("Picture…"))),
    Some((Command::Rule, text!("Rule"))),
    None,
    Some((Command::Callout, text!("Callout"))),
    Some((Command::Footnote, text!("Footnote"))),
    Some((Command::Diagram, text!("Diagram"))),
    Some((Command::Contents, text!("Table of contents"))),
];
const SHOWN: [(Command, &str); 4] = [
    (Command::Live, text!("Live")),
    (Command::Preview, text!("Preview")),
    (Command::Source, text!("Source")),
    (Command::Reading, text!("Reading")),
];

/// What a button is called and its keys, while the pointer rests on it.
struct Tip(SharedString, SharedString);

impl Render for Tip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // It would be over the menu that the button opens.
        let root = window.root::<Workspace>().flatten();
        if root.is_some_and(|w| w.read(cx).menu.is_some()) {
            return div();
        }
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
pub fn tipped(button: Stateful<Div>, command: Command) -> Stateful<Div> {
    button.tooltip(move |_, cx| {
        let title = commands::info(command).title();
        let title = title.trim_end_matches('…');
        let keys = settings::key(command, cx);
        cx.new(|_| Tip(title.into(), keys.into())).into()
    })
}

/// Says anything, and the keys for it, once the pointer rests on something.
pub fn says(button: Stateful<Div>, what: SharedString, keys: SharedString) -> Stateful<Div> {
    button.tooltip(move |_, cx| cx.new(|_| Tip(what.clone(), keys.clone())).into())
}

/// What there is room for. All of it is still there without: in menus, or in a second row.
#[derive(Debug, PartialEq, Clone, Copy)]
struct Fit {
    /// The tools have a row of their own.
    apart: bool,
    /// Each mark has a button.
    marks: bool,
    /// "Insert" is written out.
    words: bool,
    /// Enough of the file's name can be read.
    name: bool,
    find: bool,
}

/// How wide the buttons with a word on them are, which differs from language to language.
#[derive(Clone, Copy)]
struct Worded {
    kind: f32,
    insert: f32,
    mode: f32,
}

impl Worded {
    fn now(window: &Window) -> Self {
        let wide = |text: &'static str| {
            let run = TextRun {
                len: text.len(),
                font: font("Inter"),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let system = window.text_system();
            f32::from(system.shape_line(text.into(), px(12.5), &[run], None).width)
        };
        let kinds = KINDS.iter().flatten().map(|c| match c {
            Command::Paragraph => say!("Paragraph"),
            c => commands::info(*c).title(),
        });
        let mode = SHOWN.iter().map(|(_, name)| wide(word(name)));
        Self {
            kind: kinds.map(wide).fold(0., f32::max) + 38.,
            insert: wide(say!("Insert")) + 50.,
            mode: mode.fold(0., f32::max) + 38.,
        }
    }
}

/// `room` is in the measures above, and `ends` what of it the first row needs for other things.
fn fitting(room: f32, ends: f32, tabs: bool, worded: Worded) -> Fit {
    let least = 16. + worded.kind + 2. * BUTTON + worded.mode + 2. * BUTTON;
    let marks = MARKS.len() as f32 * BUTTON + 2. * LINE - BUTTON;
    let words = worded.insert - BUTTON;
    let apart = tabs || least + ends > room;
    let left = room - least - if apart { 0. } else { ends };
    let all = left >= marks + words;
    let taken = match (all, left >= marks) {
        (true, _) => marks + words,
        (_, true) => marks,
        _ => 0.,
    };
    Fit {
        apart,
        marks: left >= marks,
        words: all,
        name: apart || left - taken >= 110.,
        find: left >= 0.,
    }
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
            Command::Find => true,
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
            .aria_label(commands::info(command).title())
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

    /// The rows over the page. `alone` is whether no panel is at the left, whose width is
    /// `taken` if there is one.
    pub(super) fn bars(
        &self,
        alone: bool,
        taken: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let tools = cx.global::<Settings>().toolbar;
        let tabs = self.tabs_above();
        // With a title bar of the desktop's own there may be nothing left to show here.
        if self.bare.is_some() || !(tools || tabs || shell::ours(window)) {
            return Vec::new();
        }
        let line = cx.global::<Theme>().line;
        let room = f32::from(window.viewport_size().width) / theme::ui_scale() - f32::from(taken);
        let ends = match shell::ours(window) {
            true => WINDOW,
            false => 0.,
        } + if alone { CORNER } else { 0. };
        let worded = Worded::now(window);
        let fit = fitting(room, ends, tabs, worded);
        let split = tools && fit.apart;

        // With several panes each has its own tabs, and a name here would say it twice.
        let name = match (
            tabs,
            self.panes.len() > 1 || !shell::ours(window) || (tools && !fit.name),
        ) {
            (true, _) => self.tabs(self.focused, cx).into_any_element(),
            (_, true) => div().into_any_element(),
            _ => self.title(cx),
        };
        let middle = div()
            .flex_1()
            .min_w_0()
            .px(ui(8.))
            .flex()
            .overflow_hidden()
            .when(!tabs, |d| d.justify_center())
            .child(name);
        let (mut left, mut right) = (None, None);
        if tools {
            let here = self.editor().read(cx).here(cx);
            left = Some(self.tools(&here, fit, worded.kind, cx));
            right = Some(self.ways(&here, fit, cx));
        }
        let panel = self.panel_button(false, cx);
        let first = shell::bar("top")
            .pl(ui(8.))
            .when(!shell::ours(window), |d| d.pr(ui(8.)))
            .when(!split, |d| d.border_b_1().border_color(line))
            .when(alone, |d| d.child(self.corner(cx)))
            .when(alone && !split && tools, |d| d.child(between(line)));
        if !split {
            let first = first
                .children(left)
                .child(middle)
                .children(right)
                .child(panel)
                .children(shell::buttons(window, cx));
            return vec![first.into_any_element()];
        }
        let first = first.child(middle).children(shell::buttons(window, cx));
        let second = div()
            .flex_none()
            .w_full()
            .h(ui(38.))
            .px(ui(8.))
            .flex()
            .items_center()
            .overflow_hidden()
            .border_b_1()
            .border_color(line)
            .children(left)
            .child(div().flex_1())
            .children(right)
            .child(panel);
        vec![first.into_any_element(), second.into_any_element()]
    }

    /// What is done to the text.
    fn tools(&self, here: &Here, fit: Fit, wide: f32, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (line, text) = (theme.line, theme.text);
        let ink = |works: bool| text.opacity(if works { 0.82 } else { 0.28 });
        let on = |command: &Command| here.on.contains(command);
        let table = on(&Command::Table);
        let kind = match here.kind {
            Command::Paragraph if table => say!("Table"),
            Command::Paragraph => match KINDS.iter().flatten().find(|c| on(c)) {
                Some(command) => commands::info(*command).title(),
                None => say!("Paragraph"),
            },
            heading => commands::info(heading).title(),
        };
        let now = match KINDS.iter().flatten().find(|c| on(c)) {
            Some(command) if here.kind == Command::Paragraph => *command,
            _ => here.kind,
        };
        let kinds = move |this: &Workspace, cx: &gpui::App| -> Items {
            let item = |command: &Option<Command>| {
                let mut item = this.command_item((*command)?, cx)?;
                if *command == Some(Command::Paragraph) {
                    item.label = say!("Paragraph").into();
                }
                // It is that already. Doing it again would take it away.
                if *command == Some(now) {
                    item.act = std::rc::Rc::new(|_, _| {});
                }
                Some(item)
            };
            KINDS.iter().map(item).collect()
        };
        let works = here.marks && !table;
        let kind = self
            .opens("kind", say!("Kind of text: {kind}", kind), works, kinds, cx)
            .w(ui(wide))
            .px(ui(9.))
            .justify_between()
            .text_color(ink(works))
            .child(kind)
            .child(down(ink(works)));

        let mut all = vec![kind.into_any_element()];
        if fit.marks {
            all.push(between(line));
            all.extend(MARKS.iter().map(|tool| self.tool(*tool, here, cx)));
            all.push(between(line));
        } else {
            let marks = |this: &Workspace, cx: &gpui::App| -> Items {
                let items = MARKS.iter().map(|(c, _)| this.command_item(*c, cx));
                items.collect()
            };
            all.push(
                self.opens(
                    "marks",
                    say!("Bold and the like").into(),
                    here.marks,
                    marks,
                    cx,
                )
                .w(ui(BUTTON))
                .justify_center()
                .text_color(ink(here.marks))
                .child("Aa")
                .into_any_element(),
            );
        }
        let inserts = |this: &Workspace, cx: &gpui::App| -> Items {
            let item = |insert: &Option<(Command, &'static str)>| {
                let (command, name) = (*insert)?;
                let mut item = this.command_item(command, cx)?;
                item.label = word(name).into();
                Some(item)
            };
            INSERTS.iter().map(item).collect()
        };
        let plus = svg().path("icons/plus.svg").size(ui(15.));
        all.push(
            self.opens("insert", say!("Insert").into(), here.marks, inserts, cx)
                .px(ui(7.))
                .gap(ui(6.))
                .text_color(ink(here.marks))
                .child(plus.text_color(ink(here.marks)))
                .when(fit.words, |d| {
                    d.child(say!("Insert")).child(down(ink(here.marks)))
                })
                .into_any_element(),
        );
        group("toolbar", say!("Toolbar"))
            .children(all)
            .into_any_element()
    }

    /// How the document is shown, and finding things in it.
    fn ways(&self, here: &Here, fit: Fit, cx: &mut Context<Self>) -> AnyElement {
        let ink = cx.global::<Theme>().text.opacity(0.82);
        let name = SHOWN.iter().find(|(c, _)| *c == here.mode);
        let name = word(name.map_or(text!("Live"), |(_, name)| name));
        let modes = |this: &Workspace, cx: &gpui::App| -> Items {
            SHOWN.map(|(c, _)| this.command_item(c, cx)).into()
        };
        let mode = self
            .opens(
                "mode",
                say!("How it is shown: {name}", name),
                true,
                modes,
                cx,
            )
            .px(ui(9.))
            .gap(ui(6.))
            .mr(ui(2.))
            .text_color(ink)
            .child(name)
            .child(down(ink));
        group("ways", say!("The document"))
            .child(mode)
            .when(fit.find, |d| {
                d.child(self.tool((Command::Find, "icons/search.svg"), here, cx))
            })
            .into_any_element()
    }
}

/// Buttons in the bar. The text keeps the focus, and with it what is selected.
fn group(id: &'static str, name: &'static str) -> Stateful<Div> {
    called(div().id(id), Role::Toolbar, name)
        .flex()
        .flex_none()
        .items_center()
        .text_size(ui(12.5))
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            cx.stop_propagation();
            window.prevent_default();
        })
}

fn between(line: gpui::Hsla) -> AnyElement {
    let line = div().w(px(1.)).h(ui(16.)).bg(line);
    let around = div().w(ui(LINE)).pr(ui(2.)).flex().flex_none();
    around.justify_center().child(line).into_any_element()
}

fn down(ink: gpui::Hsla) -> impl IntoElement {
    let icon = svg().path("icons/down.svg").size(ui(12.));
    icon.text_color(ink.opacity(0.6))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_window_shows_less() {
        let fit = |apart, marks, words, name| Fit {
            apart,
            marks,
            words,
            name,
            find: true,
        };
        let worded = Worded {
            kind: 122.,
            insert: 88.,
            mode: 82.,
        };
        let fitting = |room, ends, tabs| fitting(room, ends, tabs, worded);
        assert_eq!(fitting(1100., 110., false), fit(false, true, true, true));
        assert_eq!(fitting(1100., 110., true), fit(true, true, true, true));
        assert_eq!(fitting(700., 110., false), fit(false, true, true, false));
        assert_eq!(fitting(600., 110., false), fit(false, true, false, false));
        assert_eq!(fitting(500., 110., false), fit(false, false, false, false));
        assert_eq!(fitting(440., 110., false), fit(true, false, false, true));
        assert!(!fitting(300., 110., false).find);
    }
}
