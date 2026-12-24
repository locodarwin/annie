//! What a window holds: the open files, one of them in view, and what asks or tells the
//! user something over them.

use std::path::{Path, PathBuf};

use gpui::{
    Animation, AnimationExt, AnyElement, App, Context, Entity, FocusHandle, Focusable, MouseButton,
    PathPromptOptions, SharedString, Task, Window, black, div, ease_out_quint, prelude::*, px, svg,
};
use std::time::Duration;

use crate::commands::{Command, Run};
use crate::document::Document;
use crate::editor::{Editor, Event};
use crate::shell;
use crate::theme::{self, Theme};

pub struct Workspace {
    focus: FocusHandle,
    tabs: Vec<Entity<Editor>>,
    active: usize,
    /// How many untitled files there were.
    untitled: usize,
    dialog: Option<Dialog>,
    notice: Option<(SharedString, Task<()>)>,
    /// Answered already: the window may close.
    leaving: bool,
}

/// What is closed once the question about unsaved files is answered.
#[derive(Clone, Copy, PartialEq)]
enum Leave {
    Tab,
    Window,
}

struct Dialog {
    title: SharedString,
    detail: SharedString,
    leave: Leave,
}

impl Workspace {
    pub fn new(files: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut workspace = Workspace {
            focus: cx.focus_handle(),
            tabs: Vec::new(),
            active: 0,
            untitled: 0,
            dialog: None,
            notice: None,
            leaving: false,
        };
        for file in files {
            workspace.open(file, window, cx);
        }
        if workspace.tabs.is_empty() {
            workspace.new_file(window, cx);
        }
        workspace.show(0, window, cx);
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| this.may_close(window, cx))
                .unwrap_or(true)
        });
        workspace
    }

    fn editor(&self) -> &Entity<Editor> {
        &self.tabs[self.active]
    }

    fn document(&self, cx: &App) -> Entity<Document> {
        self.editor().read(cx).document.clone()
    }

    fn show(&mut self, tab: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.active = tab.min(self.tabs.len() - 1);
        window.focus(&self.editor().focus_handle(cx), cx);
        let name = self.document(cx).read(cx).name();
        window.set_window_title(&format!("{name} - annie"));
        cx.notify();
    }

    fn add(&mut self, document: Document, window: &mut Window, cx: &mut Context<Self>) {
        let document = cx.new(|_| document);
        let editor = self.view(document, window, cx);
        // A window that was opened with nothing in it doesn't keep the nothing.
        let blank = self.tabs.len() == 1 && self.document(cx).read(cx).is_blank();
        match blank {
            true => self.tabs[0] = editor,
            false => self.tabs.push(editor),
        }
        self.show(self.tabs.len() - 1, window, cx);
    }

    /// A view of a document, which can ask for others.
    fn view(
        &self,
        document: Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Editor> {
        cx.observe(&document, |_, _, cx| cx.notify()).detach();
        let editor = cx.new(|cx| Editor::new(document, cx));
        cx.subscribe_in(
            &editor,
            window,
            |this, editor, event, window, cx| match event {
                Event::Follow(link) => this.follow(editor, link, window, cx),
                Event::Scrolled(_) => {}
            },
        )
        .detach();
        editor
    }

    /// Opens the file that a link in a document leads to.
    fn follow(
        &mut self,
        from: &Entity<Editor>,
        link: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (file, heading) = link.split_once('#').unwrap_or((link, ""));
        let path = from.read(cx).document.read(cx).path.clone();
        let folder = path
            .as_deref()
            .and_then(Path::parent)
            .unwrap_or(Path::new(""));
        let path = folder.join(crate::file::from_link(file));
        let note = path.with_added_extension("md");
        match [path, note].into_iter().find(|p| p.is_file()) {
            Some(path) => {
                self.open(path, window, cx);
                self.editor().clone().update(cx, |editor, cx| {
                    editor.go_to_heading(heading, window, cx);
                });
            }
            None => self.tell(format!("There is no file {file} beside this one"), cx),
        }
    }

    fn new_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.untitled += 1;
        let document = cx.new(|_| Document::untitled(self.untitled));
        let editor = self.view(document, window, cx);
        self.tabs.push(editor);
        self.show(self.tabs.len() - 1, window, cx);
    }

    fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let path = std::path::absolute(&path).unwrap_or(path);
        let is_open =
            |tab: &Entity<Editor>| tab.read(cx).document.read(cx).path.as_deref() == Some(&path);
        if let Some(tab) = self.tabs.iter().position(is_open) {
            return self.show(tab, window, cx);
        }
        match Document::open(path) {
            Ok(document) => self.add(document, window, cx),
            Err(error) => self.tell(error, cx),
        }
    }

    /// Says something at the foot of the window for a while.
    fn tell(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        let hide = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(6)).await;
            let _ = this.update(cx, |this, cx| {
                this.notice = None;
                cx.notify();
            });
        });
        self.notice = Some((message.into(), hide));
        cx.notify();
    }

    fn ask_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = paths.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(paths))) => paths.into_iter().for_each(|p| this.open(p, window, cx)),
                Ok(Err(error)) => this.tell(format!("Files can't be chosen: {error}"), cx),
                _ => {}
            });
        })
        .detach();
    }

    /// Saves a tab, asking for a name if it has none or `anew`. True once it is saved.
    fn save(
        &mut self,
        tab: Entity<Editor>,
        anew: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        let document = tab.read(cx).document.clone();
        let path = document.read(cx).path.clone();
        let ask = match (&path, anew) {
            (Some(_), false) => None,
            _ => {
                let folder = path.as_deref().and_then(Path::parent).map(Path::to_owned);
                let folder = folder.or_else(std::env::home_dir).unwrap_or_default();
                let mut name = document.read(cx).name();
                if path.is_none() {
                    name.push_str(".md");
                }
                Some(cx.prompt_for_new_path(&folder, Some(&name)))
            }
        };
        cx.spawn_in(window, async move |this, cx| {
            let path = match ask {
                None => path,
                Some(ask) => match ask.await {
                    Ok(Ok(path)) => path,
                    Ok(Err(error)) => {
                        let message = format!("A place to save can't be chosen: {error}");
                        let _ = this.update(cx, |this, cx| this.tell(message, cx));
                        None
                    }
                    Err(_) => None,
                },
            };
            let Some(path) = path else { return false };
            let saved = document
                .update(cx, |document, cx| document.save(path, cx))
                .await;
            let _ = this.update_in(cx, |this, window, cx| match &saved {
                Ok(()) => this.show(this.active, window, cx),
                Err(error) => this.tell(error.clone(), cx),
            });
            saved.is_ok()
        })
    }

    /// The tabs whose file nothing else shows and has changes that aren't saved.
    fn unsaved(&self, leave: Leave, cx: &App) -> Vec<Entity<Editor>> {
        let tabs = match leave {
            Leave::Tab => &self.tabs[self.active..=self.active],
            Leave::Window => &self.tabs[..],
        };
        let dirty = |tab: &&Entity<Editor>| tab.read(cx).document.read(cx).buffer.is_dirty();
        tabs.iter().filter(dirty).cloned().collect()
    }

    /// Leaves, or asks first if that would lose something.
    fn leave(&mut self, leave: Leave, window: &mut Window, cx: &mut Context<Self>) {
        let unsaved = self.unsaved(leave, cx);
        if unsaved.is_empty() {
            return self.left(leave, window, cx);
        }
        let names: Vec<String> = unsaved
            .iter()
            .map(|tab| tab.read(cx).document.read(cx).name())
            .collect();
        let title = match &names[..] {
            [name] => format!("Save {name}?"),
            _ => format!("Save {} files?", names.len()),
        };
        let detail = match &names[..] {
            [_] => "It has changes that will be lost otherwise.".into(),
            _ => format!(
                "{} have changes that will be lost otherwise.",
                names.join(", ")
            ),
        };
        self.dialog = Some(Dialog {
            title: title.into(),
            detail: detail.into(),
            leave,
        });
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn left(&mut self, leave: Leave, window: &mut Window, cx: &mut Context<Self>) {
        if leave == Leave::Tab && self.tabs.len() > 1 {
            self.tabs.remove(self.active);
            return self.show(self.active, window, cx);
        }
        self.leaving = true;
        window.remove_window();
    }

    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.leaving || self.unsaved(Leave::Window, cx).is_empty() {
            return true;
        }
        self.leave(Leave::Window, window, cx);
        false
    }

    /// Yes saves, no doesn't, and None stays.
    fn answer(&mut self, save: Option<bool>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        self.show(self.active, window, cx);
        match save {
            None => {}
            Some(false) => self.left(dialog.leave, window, cx),
            Some(true) => {
                let unsaved = self.unsaved(dialog.leave, cx);
                cx.spawn_in(window, async move |this, cx| {
                    for tab in unsaved {
                        let save = this
                            .update_in(cx, |this, window, cx| this.save(tab, false, window, cx));
                        let Ok(save) = save else { return };
                        if !save.await {
                            return;
                        }
                    }
                    let _ =
                        this.update_in(cx, |this, window, cx| this.left(dialog.leave, window, cx));
                })
                .detach();
            }
        }
    }

    fn change_theme(&mut self, by: isize, cx: &mut Context<Self>) {
        let names: Vec<&str> = theme::names().collect();
        let now = cx.global::<Theme>().name.clone();
        let now = names.iter().position(|name| now == *name);
        let next = match now {
            Some(now) => (now as isize + by).rem_euclid(names.len() as isize) as usize,
            None => 0,
        };
        cx.set_global(Theme::named(names[next]).expect("it is one of the names"));
        self.tell(format!("Theme: {}", names[next]), cx);
        self.themed(cx);
    }

    pub fn themed(&mut self, cx: &mut Context<Self>) {
        for tab in &self.tabs {
            tab.update(cx, |tab, cx| {
                tab.forget_layout();
                cx.notify();
            });
        }
        cx.notify();
    }

    fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        use Command::*;
        if self.dialog.is_some() {
            match command {
                Newline => self.answer(Some(true), window, cx),
                _ => cx.propagate(),
            }
            return;
        }
        match command {
            New => self.new_file(window, cx),
            Open => self.ask_open(window, cx),
            Save | SaveAs => self
                .save(self.editor().clone(), command == SaveAs, window, cx)
                .detach(),
            SaveAll => {
                for tab in self.unsaved(Leave::Window, cx) {
                    self.save(tab, false, window, cx).detach();
                }
            }
            Close => self.leave(Leave::Tab, window, cx),
            Quit => self.leave(Leave::Window, window, cx),
            NextTab => self.show((self.active + 1) % self.tabs.len(), window, cx),
            PreviousTab => {
                let count = self.tabs.len();
                self.show((self.active + count - 1) % count, window, cx)
            }
            NextTheme => self.change_theme(1, cx),
            PreviousTheme => self.change_theme(-1, cx),
            _ => cx.propagate(),
        }
    }

    // ---- what is drawn

    fn tab(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (text, muted, hover) = (theme.text, theme.muted, theme.hover);
        let document = self.tabs[index].read(cx).document.read(cx);
        let (name, dirty) = (document.name(), document.buffer.is_dirty());
        let active = index == self.active;
        div()
            .id(("tab", index))
            .group("tab")
            .occlude()
            .flex()
            .items_center()
            .gap(px(4.))
            .h(px(26.))
            .pl(px(11.))
            .pr(px(4.))
            .max_w(px(190.))
            .min_w(px(0.))
            .rounded(px(7.))
            .text_size(px(12.5))
            .text_color(if active { text } else { muted })
            .when(active, |d| d.bg(hover))
            .when(!active, |d| d.hover(move |d| d.text_color(text)))
            .child(div().truncate().child(name))
            .child(
                div()
                    .id(("close", index))
                    .flex_none()
                    .size(px(18.))
                    .rounded(px(5.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(move |d| d.bg(hover))
                    .child(
                        svg()
                            .path(if dirty {
                                "icons/dot.svg"
                            } else {
                                "icons/close.svg"
                            })
                            .size(px(13.))
                            .text_color(if active || dirty {
                                muted
                            } else {
                                muted.opacity(0.)
                            })
                            .group_hover("tab", move |s| s.text_color(muted)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.show(index, window, cx);
                        this.leave(Leave::Tab, window, cx);
                    })),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| this.show(index, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, window, cx| {
                    this.show(index, window, cx);
                    this.leave(Leave::Tab, window, cx);
                }),
            )
            .into_any_element()
    }

    /// What is in the middle of the title bar: the file's name, or a tab for each.
    fn title(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.tabs.len() > 1 {
            return div()
                .flex()
                .min_w(px(0.))
                .gap(px(2.))
                .children((0..self.tabs.len()).map(|i| self.tab(i, cx)))
                .into_any_element();
        }
        let document = self.document(cx);
        let document = document.read(cx);
        let theme = cx.global::<Theme>();
        div()
            .flex()
            .items_center()
            .min_w(px(0.))
            .gap(px(2.))
            .text_size(px(12.5))
            .text_color(theme.muted)
            .child(div().truncate().child(document.name()))
            .when(document.buffer.is_dirty(), |d| {
                d.child(
                    svg()
                        .path("icons/dot.svg")
                        .size(px(13.))
                        .text_color(theme.accent),
                )
            })
            .into_any_element()
    }

    fn dialog(&self, dialog: &Dialog, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (accent, page, hover, line) = (theme.accent, theme.background, theme.hover, theme.line);
        let button =
            |label: &'static str, first: bool, save: Option<bool>, cx: &mut Context<Self>| {
                div()
                    .id(label)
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
                    .on_click(cx.listener(move |this, _, window, cx| this.answer(save, window, cx)))
            };
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .bg(black().opacity(0.22))
            .flex()
            .justify_center()
            .pt(px(110.))
            .child(
                div()
                    .h_auto()
                    .w(px(400.))
                    .self_start()
                    .p(px(22.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .rounded(px(12.))
                    .bg(theme.panel)
                    .border_1()
                    .border_color(line)
                    .shadow_lg()
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(dialog.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .text_color(theme.muted)
                            .child(dialog.detail.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(6.))
                            .mt(px(12.))
                            .text_size(px(13.))
                            .child(button("Cancel", false, None, cx))
                            .child(button("Don't save", false, Some(false), cx))
                            .child(button("Save", true, Some(true), cx)),
                    ),
            )
            .with_animation(
                "dialog",
                Animation::new(Duration::from_millis(120)).with_easing(ease_out_quint()),
                |d, t| d.opacity(t),
            )
            .into_any_element()
    }

    fn notice(&self, text: SharedString, cx: &App) -> AnyElement {
        let theme = cx.global::<Theme>();
        div()
            .absolute()
            .left_0()
            .bottom(px(22.))
            .w_full()
            .px(px(40.))
            .flex()
            .justify_center()
            .child(
                div()
                    .px(px(14.))
                    .py(px(8.))
                    .rounded(px(9.))
                    .bg(theme.panel)
                    .border_1()
                    .border_color(theme.line)
                    .shadow_md()
                    .text_size(px(13.))
                    .child(text),
            )
            .with_animation(
                "notice",
                Animation::new(Duration::from_millis(140)).with_easing(ease_out_quint()),
                |d, t| d.opacity(t),
            )
            .into_any_element()
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor().focus_handle(cx)
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div()
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .child(self.editor().clone())
            .when_some(self.notice.as_ref().map(|n| n.0.clone()), |d, text| {
                d.child(self.notice(text, cx))
            })
            .when_some(self.dialog.as_ref(), |d, dialog| {
                d.child(self.dialog(dialog, cx))
            })
            .into_any_element();
        let title = self.title(cx);
        div()
            .size_full()
            .key_context("Annie")
            .font_family("Inter")
            .on_action(
                cx.listener(|this, Run(command): &Run, window, cx| this.run(*command, window, cx)),
            )
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if this.dialog.is_some() && event.keystroke.key == "escape" {
                    this.answer(None, window, cx);
                }
            }))
            .child(shell::shell(title, self.tabs.len() > 1, page, window, cx))
    }
}
