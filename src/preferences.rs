//! The window with everything that can be chosen. Whatever is changed here is written into
//! `settings.toml` right away.

use gpui::{
    Animation, AnimationExt, AnyElement, App, Context, Entity, EventEmitter, FocusHandle,
    Focusable, KeystrokeEvent, Role, SharedString, Subscription, UniformListScrollHandle, Window,
    black, div, ease_out_quint, prelude::*, px, uniform_list,
};

use crate::commands::{ALL, Command, Info, Run};
use crate::controls::{button, choices, opener, pressable, stepper, switch, tabbed};
use crate::export::{MARGINS, SIZES};
use crate::field::{Changed, Field};
use crate::lang::{self, say, text, word};
use crate::settings::{self, Settings};
use crate::theme::{Theme, Type, ui};

pub enum Event {
    Set(&'static str, String),
    /// A command's keys, or its usual ones again.
    Keys(Command, Option<Vec<String>>),
    /// One of many is to be chosen for this setting.
    Pick(&'static str),
    Run(Command),
    Closed,
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Look,
    Editing,
    Window,
    Export,
    Keys,
}

const PARTS: [(Part, &str); 5] = [
    (Part::Look, text!("Look")),
    (Part::Editing, text!("Editing")),
    (Part::Window, text!("Window")),
    (Part::Export, text!("Export")),
    (Part::Keys, text!("Keys")),
];

pub struct Preferences {
    focus: FocusHandle,
    part: Part,
    pictures: Entity<Field>,
    /// Finds a command, among the keys.
    filter: Entity<Field>,
    list: UniformListScrollHandle,
    /// The command whose new keys are to be pressed, and who listens for them.
    listening: Option<(Command, Subscription)>,
}

impl EventEmitter<Event> for Preferences {}

impl Focusable for Preferences {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Preferences {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let pictures = cx.global::<Settings>().pictures.clone();
        let pictures = cx.new(|cx| Field::new(&pictures, say!("Beside the document"), 12.5, cx));
        cx.subscribe(&pictures, |_, field, _: &Changed, cx| {
            let folder = field.read(cx).text().trim().to_owned();
            cx.emit(Event::Set("pictures", folder));
        })
        .detach();
        let filter = cx.new(|cx| Field::new("", say!("Find a command or a key"), 12.5, cx));
        cx.subscribe(&filter, |this, _, _: &Changed, cx| {
            this.list.scroll_to_item(0, gpui::ScrollStrategy::Top);
            cx.notify();
        })
        .detach();
        Preferences {
            focus: cx.focus_handle(),
            part: Part::Look,
            pictures,
            filter,
            list: UniformListScrollHandle::new(),
            listening: None,
        }
    }

    // ---- what a setting is chosen with

    fn turn(
        &self,
        key: &'static str,
        name: &'static str,
        on: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let this = cx.entity();
        let turn = move |on: bool, _: &mut Window, cx: &mut App| {
            this.update(cx, |_, cx| cx.emit(Event::Set(key, on.to_string())));
        };
        switch(key, name, on, cx, turn).into_any_element()
    }

    fn one_of(
        &self,
        key: &'static str,
        all: &[(&'static str, &'static str)],
        now: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let this = cx.entity();
        let labels: Vec<SharedString> = all.iter().map(|a| a.1.into()).collect();
        let values: Vec<&'static str> = all.iter().map(|a| a.0).collect();
        let chosen = values.iter().position(|v| *v == now).unwrap_or(usize::MAX);
        choices(key, &labels, chosen, cx, move |i, _, cx| {
            this.update(cx, |_, cx| cx.emit(Event::Set(key, values[i].to_owned())));
        })
        .into_any_element()
    }

    fn many(
        &self,
        key: &'static str,
        name: &'static str,
        now: String,
        cx: &Context<Self>,
    ) -> AnyElement {
        let this = cx.entity();
        opener(key, name, now, cx, move |_, cx| {
            this.update(cx, |_, cx| cx.emit(Event::Pick(key)));
        })
        .into_any_element()
    }

    fn number(
        &self,
        key: &'static str,
        name: &'static str,
        of: Number,
        cx: &Context<Self>,
    ) -> AnyElement {
        let this = cx.entity();
        let Number {
            now,
            step,
            from,
            to,
        } = of;
        let digits = if step < 0.1 {
            2
        } else if step < 1. {
            1
        } else {
            0
        };
        stepper(
            key,
            name,
            format!("{now:.digits$}"),
            cx,
            move |by, _, cx| {
                let new = ((now / step + by).round() * step).clamp(from, to);
                let new = format!("{new:.digits$}");
                this.update(cx, |_, cx| cx.emit(Event::Set(key, new)));
            },
        )
        .into_any_element()
    }

    /// Does something that goes on in the window behind.
    fn does(&self, name: &'static str, command: Command, cx: &Context<Self>) -> AnyElement {
        let this = cx.entity();
        button(name, false, cx, move |_, cx| {
            this.update(cx, |_, cx| cx.emit(Event::Run(command)))
        })
        .into_any_element()
    }

    // ---- the parts

    fn rows(&self, cx: &Context<Self>) -> Vec<Row> {
        let settings = cx.global::<Settings>();
        let theme = cx.global::<Theme>();
        let row = |name, said, control| Row {
            name,
            said,
            control,
        };
        let turned = |key, name, said, on| row(name, said, self.turn(key, name, on, cx));
        match self.part {
            Part::Look => {
                let system = settings.theme.is_none();
                let own = settings.language.as_deref().and_then(lang::find);
                let language = row(
                    say!("Language"),
                    "",
                    self.many(
                        "language",
                        say!("Language"),
                        match own {
                            Some(at) => lang::ALL[at].name.to_owned(),
                            None => say!("As the system is").to_owned(),
                        },
                        cx,
                    ),
                );
                let mut rows = vec![row(
                    say!("Theme"),
                    "",
                    self.many(
                        "theme",
                        say!("Theme"),
                        match system {
                            true => say!("As the system is").into(),
                            false => theme.name.to_string(),
                        },
                        cx,
                    ),
                )];
                if system {
                    let light = settings.light_theme.clone();
                    let dark = settings.dark_theme.clone();
                    rows.push(row(
                        say!("When the system is light"),
                        "",
                        self.many(
                            "light-theme",
                            say!("Theme when the system is light"),
                            light,
                            cx,
                        ),
                    ));
                    rows.push(row(
                        say!("When the system is dark"),
                        "",
                        self.many(
                            "dark-theme",
                            say!("Theme when the system is dark"),
                            dark,
                            cx,
                        ),
                    ));
                }
                rows.insert(0, language);
                let (least, most) = settings::INTERFACE;
                let size = Number::new(settings.interface_size, 10., least, most);
                rows.push(row(
                    say!("Size of menus and panels"),
                    say!("In percent, with the tabs, the toolbar and this window."),
                    self.number("interface-size", say!("Size of menus and panels"), size, cx),
                ));
                rows.push(row(
                    say!("Colors"),
                    say!("Make the theme your own, with the page beside it."),
                    self.does(say!("Edit the colors…"), Command::EditTheme, cx),
                ));
                let kind: Type = settings.kind.over(&theme.kind);
                let font = |f: &Option<SharedString>, or: &str| {
                    f.as_ref().map_or(or.to_owned(), |f| f.to_string())
                };
                let text = font(&kind.font, "Inter");
                let heading = font(&kind.heading_font, &text);
                let code = font(&kind.code_font, "JetBrains Mono");
                rows.push(row(
                    say!("Font"),
                    "",
                    self.many("font", say!("Font"), text, cx),
                ));
                rows.push(row(
                    say!("Font of headings"),
                    "",
                    self.many("heading-font", say!("Font of headings"), heading, cx),
                ));
                let weights = [
                    ("normal", say!("Normal")),
                    ("medium", say!("Medium")),
                    ("semibold", say!("Semibold")),
                    ("bold", say!("Bold")),
                ];
                let weight = match kind.heading_weight {
                    Some(gpui::FontWeight::NORMAL) => "normal",
                    Some(gpui::FontWeight::MEDIUM) => "medium",
                    Some(gpui::FontWeight::BOLD) => "bold",
                    _ => "semibold",
                };
                rows.push(row(
                    say!("Weight of headings"),
                    "",
                    self.one_of("heading-weight", &weights, weight, cx),
                ));
                rows.push(row(
                    say!("Font of code"),
                    "",
                    self.many("code-font", say!("Font of code"), code, cx),
                ));
                let size = Number::new(kind.text_size.unwrap_or(16.5), 0.5, 8., 48.);
                rows.push(row(
                    say!("Text size"),
                    "",
                    self.number("text-size", say!("Text size"), size, cx),
                ));
                let spacing = Number::new(kind.line_spacing.unwrap_or(1.64), 0.05, 1., 3.);
                rows.push(row(
                    say!("Line spacing"),
                    "",
                    self.number("line-spacing", say!("Line spacing"), spacing, cx),
                ));
                let length = Number::new(kind.line_length.unwrap_or(88.), 2., 30., 400.);
                rows.push(row(
                    say!("Line length"),
                    say!("In letters."),
                    self.number("line-length", say!("Line length"), length, cx),
                ));
                rows
            }
            Part::Editing => {
                let tab = Number::new(settings.kind.tab_width.unwrap_or(4.), 1., 1., 16.);
                let line = theme.line;
                let pictures = div()
                    .w(ui(210.))
                    .px(ui(10.))
                    .py(ui(5.))
                    .rounded(ui(7.))
                    .border_1()
                    .border_color(line)
                    .child(self.pictures.clone());
                vec![
                    turned(
                        "autosave",
                        say!("Save by itself"),
                        say!("When you pause, and when you leave the window."),
                        settings.autosave,
                    ),
                    turned(
                        "vim",
                        say!("Vim keys"),
                        say!("Modes, motions, operators, registers and “:” lines."),
                        settings.vim,
                    ),
                    turned(
                        "selection-bar",
                        say!("Buttons over what is selected"),
                        say!("For bold, links and the like."),
                        settings.selection_bar,
                    ),
                    turned(
                        "close-pairs",
                        say!("Close brackets and quotes"),
                        say!("And put them around what is selected."),
                        settings.close_pairs,
                    ),
                    turned(
                        "smart-punctuation",
                        say!("Smart punctuation"),
                        say!("“Curly” quotes, dashes and … as you type."),
                        settings.smart_punctuation,
                    ),
                    turned(
                        "checks",
                        say!("Underline problems"),
                        say!("Broken links, missing pictures and footnotes."),
                        settings.checks,
                    ),
                    turned(
                        "keep-versions",
                        say!("Keep earlier versions"),
                        say!("One for each save, on this computer only."),
                        settings.keep_versions,
                    ),
                    turned(
                        "follow-links",
                        say!("Links follow what is moved"),
                        say!("When a file gets another name or place in Files."),
                        settings.follow_links,
                    ),
                    turned(
                        "focus-mode",
                        say!("Focus on the paragraph"),
                        say!("The rest of the page stands back."),
                        settings.focus,
                    ),
                    turned(
                        "typewriter",
                        say!("Keep the line at one height"),
                        say!("The page moves under it as you type."),
                        settings.typewriter,
                    ),
                    turned(
                        "wrap",
                        say!("Wrap long lines"),
                        say!("In source."),
                        settings.wrap,
                    ),
                    turned(
                        "line-numbers",
                        say!("Line numbers"),
                        say!("In source."),
                        settings.line_numbers,
                    ),
                    row(
                        say!("Templates"),
                        say!("What a new file can begin with."),
                        self.does(say!("Open the folder"), Command::Templates, cx),
                    ),
                    row(
                        say!("Tab width"),
                        say!("In spaces, which the Tab key puts in."),
                        self.number("tab-width", say!("Tab width"), tab, cx),
                    ),
                    row(
                        say!("Folder for pictures"),
                        say!("Where those go that you paste or drop, such as “pictures”."),
                        pictures.into_any_element(),
                    ),
                ]
            }
            Part::Window => vec![
                row(
                    say!("Markdown files"),
                    say!("Open them with annie, from the desktop and other programs."),
                    self.does(say!("Set up"), Command::Register, cx),
                ),
                turned(
                    "updates",
                    say!("Look for new versions"),
                    say!("Once a day, at github.com. annie asks nothing else of the network."),
                    settings.updates,
                ),
                turned(
                    "restore",
                    say!("Open what was open"),
                    say!("When annie starts without a file."),
                    settings.restore,
                ),
                turned(
                    "toolbar",
                    say!("Toolbar"),
                    say!("Over the page, with what is done most to text."),
                    settings.toolbar,
                ),
                turned(
                    "word-count",
                    say!("Word count"),
                    say!("In the corner."),
                    settings.word_count,
                ),
                turned(
                    "status-bar",
                    say!("Status bar"),
                    say!("The cursor's place, line ends, encoding and words."),
                    settings.status_bar,
                ),
                turned(
                    "map",
                    say!("Map of the document"),
                    say!("Small, along the scroll bar."),
                    settings.map,
                ),
                turned(
                    "swap-panels",
                    say!("Swap the sides of the panels"),
                    say!("Files at the right, and Headings at the left."),
                    settings.swap_panels,
                ),
            ],
            Part::Export => {
                let sheet = &settings.sheet;
                let sizes: Vec<_> = SIZES.iter().map(|s| (s.0, word(s.1))).collect();
                let margins: Vec<_> = MARGINS.iter().map(|m| (m.0, word(m.1))).collect();
                let theme = |name: &str| match name {
                    "current" => say!("As on the screen").to_owned(),
                    name => name.to_owned(),
                };
                let (pdf, html) = (theme(&sheet.pdf_theme), theme(&sheet.html_theme));
                vec![
                    row(
                        say!("Paper"),
                        "",
                        self.one_of("paper", &sizes, sheet.paper, cx),
                    ),
                    row(
                        say!("Margins"),
                        "",
                        self.one_of("margins", &margins, sheet.margins, cx),
                    ),
                    turned("landscape", say!("Landscape"), "", sheet.landscape),
                    row(
                        say!("Theme of PDF files"),
                        say!("And of what is printed."),
                        self.many("pdf-theme", say!("Theme of PDF files"), pdf, cx),
                    ),
                    turned(
                        "page-numbers",
                        say!("Page numbers"),
                        say!("In PDF files."),
                        sheet.numbers,
                    ),
                    turned(
                        "page-header",
                        say!("Title on top"),
                        say!("Of each page of a PDF file."),
                        sheet.header,
                    ),
                    turned(
                        "pdf-contents",
                        say!("Contents"),
                        say!("On a page before a PDF file's others."),
                        sheet.contents,
                    ),
                    turned(
                        "pdf-bookmarks",
                        say!("Bookmarks"),
                        say!("The headings, for the reader of a PDF file."),
                        sheet.bookmarks,
                    ),
                    row(
                        say!("Theme of HTML files"),
                        "",
                        self.many("html-theme", say!("Theme of HTML files"), html, cx),
                    ),
                ]
            }
            Part::Keys => Vec::new(),
        }
    }

    // ---- keys

    /// The commands that fit what is looked for.
    fn commands(&self, cx: &App) -> Vec<&'static Info> {
        let typed = self.filter.read(cx).text().to_lowercase();
        let settings = cx.global::<Settings>();
        let fits = |info: &&Info| {
            let keys = settings.keys_of(info.command).into_iter();
            let keys: Vec<_> = keys.map(|(_, k)| settings::spelled(&k)).collect();
            let all = format!("{} {} {}", info.title(), info.group, keys.join(" ")).to_lowercase();
            typed.split_whitespace().all(|word| all.contains(word))
        };
        ALL.iter().filter(fits).collect()
    }

    fn listen(&mut self, command: Command, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        // Before the keys do what they do now.
        let heard = cx.intercept_keystrokes(move |event: &KeystrokeEvent, _, cx| {
            cx.stop_propagation();
            let _ = this.update(cx, |this, cx| {
                let Some((command, _)) = this.listening.take() else {
                    return;
                };
                cx.notify();
                let press = &event.keystroke;
                let held = press.modifiers;
                let bare = !(held.control || held.alt || held.platform || held.shift);
                let types = press.key.chars().count() == 1 && (bare || !held.control && !held.alt);
                match press.key.as_str() {
                    "escape" if bare => {}
                    "backspace" if bare => cx.emit(Event::Keys(command, Some(Vec::new()))),
                    // A letter by itself has to type.
                    _ if types && !held.platform => this.listen(command, cx),
                    _ => cx.emit(Event::Keys(command, Some(vec![pressed(press)]))),
                }
            });
        });
        self.listening = Some((command, heard));
        cx.notify();
    }

    fn key_row(&self, info: &'static Info, cx: &Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (muted, hover, line, accent) = (theme.muted, theme.hover, theme.line, theme.accent);
        let settings = cx.global::<Settings>();
        let keys = settings.keys_of(info.command).into_iter();
        let keys: Vec<String> = keys.map(|(_, key)| settings::spelled(&key)).collect();
        let listening = self.listening.as_ref().is_some_and(|l| l.0 == info.command);
        let said = match (listening, keys.is_empty()) {
            (true, _) => say!("press the new keys").to_owned(),
            (_, true) => say!("no keys").to_owned(),
            _ => keys.join(", "),
        };
        let this = cx.entity();
        let it = div()
            .id(info.name)
            .w_full()
            .h(ui(34.))
            .px(ui(12.))
            .flex()
            .items_center()
            .gap(ui(8.))
            .rounded(ui(7.))
            .hover(move |d| d.bg(hover))
            .child(div().flex_1().min_w_0().truncate().child(info.title()))
            .when(settings.has_own_keys(info.command) && !listening, |d| {
                let this = cx.entity();
                let command = info.command;
                let it = div()
                    .id("usual")
                    .px(ui(6.))
                    .rounded(ui(5.))
                    .text_color(muted)
                    .hover(move |d| d.bg(hover))
                    .child(say!("As usual"));
                let label = say!("The usual keys for {command}", command = info.title());
                d.child(pressable(it, Role::Button, label, cx, move |_, cx| {
                    cx.stop_propagation();
                    this.update(cx, |_, cx| cx.emit(Event::Keys(command, None)));
                }))
            })
            .map(|d| match listening {
                true => d.child(
                    div()
                        .text_color(accent)
                        .child(say!("Press the new keys. Esc: leave it, Backspace: none")),
                ),
                false => d.children(keys.into_iter().map(|key| {
                    div()
                        .px(ui(7.))
                        .py(px(1.))
                        .rounded(ui(5.))
                        .border_1()
                        .border_color(line)
                        .text_color(muted)
                        .text_size(ui(11.5))
                        .child(key)
                })),
            });
        let command = info.command;
        pressable(
            it,
            Role::Button,
            format!("{}: {said}", info.title()),
            cx,
            move |_, cx| this.update(cx, |this, cx| this.listen(command, cx)),
        )
        .into_any_element()
    }

    fn keys(&self, cx: &mut Context<Self>) -> AnyElement {
        let all = self.commands(cx);
        let theme = cx.global::<Theme>();
        let (line, muted) = (theme.line, theme.muted);
        let none = all.is_empty();
        let rows = uniform_list(
            "keys",
            all.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range.map(|i| this.key_row(all[i], cx)).collect::<Vec<_>>()
            }),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(ui(8.))
            .child(
                div()
                    .mx(ui(12.))
                    .px(ui(10.))
                    .py(ui(6.))
                    .rounded(ui(7.))
                    .border_1()
                    .border_color(line)
                    .child(self.filter.clone()),
            )
            .map(|d| match none {
                true => d.child(
                    div()
                        .px(ui(12.))
                        .text_color(muted)
                        .child(say!("There is none like that")),
                ),
                false => d.child(rows.track_scroll(&self.list).flex_1().min_h_0()),
            })
            .into_any_element()
    }
}

/// A key as the settings have it.
fn pressed(press: &gpui::Keystroke) -> String {
    let held = press.modifiers;
    let names = [
        (held.control, "ctrl-"),
        (held.alt, "alt-"),
        (held.platform, "super-"),
        (held.shift, "shift-"),
    ];
    let held: String = names.iter().filter(|n| n.0).map(|n| n.1).collect();
    held + &press.key
}

/// A number that can be chosen, and between which others.
struct Number {
    now: f32,
    step: f32,
    from: f32,
    to: f32,
}

impl Number {
    fn new(now: f32, step: f32, from: f32, to: f32) -> Self {
        Number {
            now,
            step,
            from,
            to,
        }
    }
}

struct Row {
    name: &'static str,
    said: &'static str,
    control: AnyElement,
}

impl Render for Preferences {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let (muted, line, hover) = (theme.muted, theme.line, theme.hover);
        let (panel, text) = (theme.panel, theme.text);
        let this = cx.entity();
        let part = |(i, (part, name)): (usize, (Part, &'static str))| {
            let name = word(name);
            let this = this.clone();
            let now = part == self.part;
            let it = div()
                .id(("part", i))
                .px(ui(11.))
                .py(ui(6.))
                .rounded(ui(7.))
                .map(|d| match now {
                    true => d.bg(text.opacity(0.09)),
                    false => d.text_color(text.opacity(0.7)).hover(move |d| d.bg(hover)),
                })
                .child(name);
            pressable(it, Role::Tab, name, cx, move |_, cx| {
                this.update(cx, |this, cx| {
                    (this.part, this.listening) = (part, None);
                    cx.notify();
                })
            })
            .aria_selected(now)
        };
        let parts: Vec<_> = PARTS.into_iter().enumerate().map(part).collect();
        let rows = self.rows(cx);
        let last = rows.len().saturating_sub(1);
        let row =
            |(i, row): (usize, Row)| {
                div()
                    .flex()
                    .items_center()
                    .gap(ui(18.))
                    .min_h(ui(46.))
                    .py(ui(7.))
                    .when(i < last, |d| d.border_b_1().border_color(line))
                    .child(div().flex_1().min_w_0().child(row.name).when(
                        !row.said.is_empty(),
                        |d| {
                            d.child(
                                div()
                                    .text_size(ui(11.5))
                                    .line_height(ui(16.))
                                    .text_color(muted)
                                    .child(row.said),
                            )
                        },
                    ))
                    .child(div().flex_none().child(row.control))
            };
        let (close, file) = (this.clone(), this.clone());
        let tall = (window.viewport_size().height - ui(120.)).clamp(ui(260.), ui(560.));
        let page = match self.part {
            Part::Keys => self.keys(cx),
            part => div()
                .id(("rows", part as usize))
                .size_full()
                .overflow_y_scroll()
                .px(ui(12.))
                .children(rows.into_iter().enumerate().map(row))
                .into_any_element(),
        };
        div()
            .id("preferences")
            .role(Role::Dialog)
            .aria_label(say!("Settings"))
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .bg(black().opacity(0.22))
            .flex()
            .justify_center()
            .px(ui(24.))
            .pt(ui(56.))
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, Run(command): &Run, window, cx| {
                // What annie does as a whole can be done from here, and nothing on the page.
                use Command::*;
                let whole = [
                    Quit,
                    CloseWindow,
                    ZoomIn,
                    ZoomOut,
                    ZoomReset,
                    NextTheme,
                    PreviousTheme,
                ];
                match command {
                    command if tabbed(*command, window, cx) => {}
                    Settings | Close => cx.emit(Event::Closed),
                    command if whole.contains(command) => cx.propagate(),
                    _ => {}
                }
            }))
            .on_key_down(cx.listener(|_, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    cx.emit(Event::Closed);
                }
            }))
            .child(
                div()
                    .w(ui(740.))
                    .max_w_full()
                    .h(tall)
                    .self_start()
                    .flex()
                    .rounded(ui(12.))
                    .overflow_hidden()
                    .bg(panel)
                    .border_1()
                    .border_color(line)
                    .shadow_lg()
                    .text_size(ui(12.5))
                    .child(
                        div()
                            .w(ui(168.))
                            .flex_none()
                            .h_full()
                            .p(ui(12.))
                            .flex()
                            .flex_col()
                            .border_r_1()
                            .border_color(line)
                            .child(
                                div()
                                    .px(ui(11.))
                                    .pt(ui(6.))
                                    .pb(ui(12.))
                                    .text_size(ui(15.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(say!("Settings")),
                            )
                            .child(
                                div()
                                    .id("parts")
                                    .role(Role::TabList)
                                    .aria_label(say!("Parts"))
                                    .flex()
                                    .flex_col()
                                    .gap(ui(2.))
                                    .children(parts),
                            )
                            .child(div().flex_1())
                            .child(button(say!("Open the file"), false, cx, move |_, cx| {
                                file.update(cx, |_, cx| cx.emit(Event::Run(Command::SettingsFile)))
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(div().flex_1().min_h_0().px(ui(12.)).pt(ui(14.)).child(page))
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .p(ui(12.))
                                    .border_t_1()
                                    .border_color(line)
                                    .child(button(say!("Done"), true, cx, move |_, cx| {
                                        close.update(cx, |_, cx| cx.emit(Event::Closed))
                                    })),
                            ),
                    ),
            )
            .with_animation(
                "preferences",
                Animation::new(std::time::Duration::from_millis(120)).with_easing(ease_out_quint()),
                |d, t| d.opacity(t),
            )
    }
}
