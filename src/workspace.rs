//! What a window holds: panes of open files, the Files panel, and what asks or tells the
//! user something over them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyElement, App, Bounds, ClipboardItem, Context, Div, Entity,
    EntityId, ExternalPaths, FocusHandle, Focusable, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PathPromptOptions, Pixels, Role, SharedString, Stateful, Subscription, Task,
    WeakEntity, Window, WindowBounds, black, canvas, div, ease_out_quint, prelude::*, px, relative,
    svg,
};

use crate::buffer::Selection;
use crate::commands::{self, Command, Run};
use crate::compare::{self, Compare};
use crate::document::{self, Document, Told};
use crate::editor::{Editor, Event};
use crate::export::{self, Exporter, Format, Job, Which};
use crate::files::{self, Files, Ghost};
use crate::find;
use crate::lang::{self, say, word};
use crate::menu::{self, Items, Menu};
use crate::outline;
use crate::page::Mode;
use crate::panes::Node;
use crate::peek::{self, Peek, Target};
use crate::picker::{self, Choice, Picker};
use crate::preferences::{self, Preferences};
use crate::register;
use crate::relink::Move;
use crate::search::{self, Search};
use crate::settings;
use crate::shell;
use crate::slides::{Ended, Slides};
use crate::spoken::{aloud, called};
use crate::state::{self, Layout};
use crate::templates;
use crate::theme::editor::{self as colors, Colors};
use crate::theme::{self, Theme, ui};
use crate::update::{self, News};
use crate::versions;
use crate::viewer::{self, Seen, Viewer};
use crate::windows;

mod side;
mod toolbar;

use side::{Side, View};
pub use toolbar::{says, tipped};

struct Tab {
    editor: Entity<Editor>,
    pinned: bool,
    _watch: Vec<Subscription>,
}

#[derive(Default)]
struct Pane {
    tabs: Vec<Tab>,
    active: usize,
}

pub struct Workspace {
    focus: FocusHandle,
    panes: HashMap<usize, Pane>,
    layout: Node,
    /// The pane that has the cursor, or had it last.
    focused: usize,
    next_pane: usize,
    files: Option<Entity<Files>>,
    files_shown: bool,
    files_width: Pixels,
    /// Where the buttons of the toolbar are that open a menu.
    openers: Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>,
    /// Shows in place of the Files panel.
    search: Option<Entity<Search>>,
    search_shown: bool,
    /// What the link under the pointer leads to.
    peek: Option<Entity<Peek>>,
    /// The panel at the right, which begins with the headings.
    side: Option<Entity<Side>>,
    outline_shown: bool,
    outline_width: Pixels,
    find: Option<Entity<find::Bar>>,
    /// The one that was closed last, with what was looked for.
    found: Option<Entity<find::Bar>>,
    /// Where the user has been, and where they went back from, the last of them last.
    been: Vec<Place>,
    ahead: Vec<Place>,
    /// Tabs that were closed, the last of them last.
    closed: Vec<state::Tab>,
    /// The line between two parts of the window that is being dragged.
    sizing: Option<Sizing>,
    /// Where the splits are, by the way to each.
    splits: Rc<RefCell<HashMap<Vec<usize>, Bounds<Pixels>>>>,
    /// How many untitled files there were.
    untitled: usize,
    /// A picture by itself, over everything.
    viewer: Option<Entity<Viewer>>,
    /// The slides that show, and whether the window filled the screen before.
    slides: Option<(Entity<Slides>, bool)>,
    dialog: Option<Dialog>,
    exporter: Option<Entity<Exporter>>,
    compare: Option<Entity<Compare>>,
    preferences: Option<Entity<Preferences>>,
    /// The panel in which the theme is edited.
    colors: Option<Entity<Colors>>,
    /// What was exported to the last time.
    format: Format,
    menu: Option<Entity<Menu>>,
    picker: Option<(Entity<Picker>, Pick)>,
    notice: Option<(SharedString, Task<()>)>,
    /// The notice is about a mistake in the settings.
    complaining: bool,
    /// Answered already: the window may close.
    leaving: bool,
    /// Only the page is shown. Whether the files and the headings were, before.
    bare: Option<(bool, bool)>,
}

/// Somewhere in a document.
#[derive(Clone, PartialEq)]
struct Place {
    document: WeakEntity<Document>,
    /// To open it again.
    path: Option<PathBuf>,
    selection: Selection,
    top: f32,
}

#[derive(Clone, PartialEq)]
enum Sizing {
    Files,
    Outline,
    /// The way to the split, and the part before the line.
    Split(Vec<usize>, usize),
}

/// What is closed once the question about unsaved files is answered.
#[derive(Clone, PartialEq)]
enum Leave {
    Tabs(Vec<EntityId>),
    Window,
    Annie,
    /// Nothing is closed: whether to begin this file is asked.
    Begin(PathBuf),
}

struct Dialog {
    title: SharedString,
    detail: SharedString,
    leave: Leave,
}

/// What a list is there to choose.
enum Pick {
    Recent(Vec<PathBuf>),
    Command(Vec<Command>),
    /// Places in the document in front.
    Place(Vec<usize>),
    /// Links in it.
    Link(Vec<String>),
    /// Lines of files.
    Bookmark(Vec<(PathBuf, usize)>),
    /// For a setting, one of these.
    Theme(&'static str, Vec<String>),
    Font(&'static str, Vec<String>),
    /// One to begin a new file with.
    Template(Vec<PathBuf>),
}

struct DraggedTab(EntityId);

/// What a window starts with.
pub enum Start {
    Files(Vec<PathBuf>),
    Session(state::Window),
}

impl Workspace {
    pub fn new(start: Start, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut workspace = Workspace {
            focus: cx.focus_handle(),
            panes: HashMap::from([(0, Pane::default())]),
            layout: Node::Pane(0),
            focused: 0,
            next_pane: 1,
            files: None,
            files_shown: false,
            files_width: px(230.),
            openers: Rc::default(),
            search: None,
            search_shown: false,
            peek: None,
            side: None,
            outline_shown: false,
            outline_width: px(220.),
            find: None,
            found: None,
            been: Vec::new(),
            ahead: Vec::new(),
            closed: Vec::new(),
            sizing: None,
            splits: Default::default(),
            untitled: 0,
            viewer: None,
            slides: None,
            dialog: None,
            exporter: None,
            compare: None,
            preferences: None,
            colors: None,
            format: Format::Pdf,
            menu: None,
            picker: None,
            notice: None,
            complaining: false,
            leaving: false,
            bare: None,
        };
        match start {
            Start::Files(files) => {
                for file in files {
                    workspace.open(file, window, cx);
                }
            }
            Start::Session(session) => workspace.restore(session, window, cx),
        }
        if workspace.pane().tabs.is_empty() {
            workspace.new_file(window, cx);
        }
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| this.may_close(window, cx))
                .unwrap_or(true)
        });
        // What had it is gone, such as a button that did its work.
        cx.on_focus_lost(window, |this, window, cx| this.show_again(window, cx))
            .detach();
        cx.observe_window_activation(window, |this, window, cx| {
            let autosave = cx.global::<settings::Settings>().autosave;
            for document in this.documents(cx) {
                document.update(cx, |document, cx| match window.is_window_active() {
                    true => {
                        document.check(cx);
                        document.look_over(true, cx);
                    }
                    false if autosave => document.save_alone(cx),
                    false => {}
                });
            }
            // What other programs did to the files around it shows too.
            let side = this.side.as_ref().filter(|_| this.outline_shown);
            if let Some(side) = side.filter(|_| window.is_window_active()) {
                side.update(cx, |side, cx| side.look(true, cx));
            }
        })
        .detach();
        workspace
    }

    // ---- tabs and panes

    fn pane(&self) -> &Pane {
        &self.panes[&self.focused]
    }

    fn pane_mut(&mut self, id: usize) -> &mut Pane {
        self.panes
            .get_mut(&id)
            .expect("the layout has only panes there are")
    }

    fn editor(&self) -> &Entity<Editor> {
        let pane = self.pane();
        &pane.tabs[pane.active].editor
    }

    fn document(&self, cx: &App) -> Entity<Document> {
        self.editor().read(cx).document.clone()
    }

    fn editors(&self) -> impl Iterator<Item = &Entity<Editor>> {
        self.panes
            .values()
            .flat_map(|p| p.tabs.iter().map(|t| &t.editor))
    }

    pub fn documents(&self, cx: &App) -> Vec<Entity<Document>> {
        let mut documents: Vec<Entity<Document>> = Vec::new();
        for editor in self.editors() {
            let document = &editor.read(cx).document;
            if !documents.contains(document) {
                documents.push(document.clone());
            }
        }
        documents
    }

    /// The pane and the place in it of a tab.
    fn find(&self, editor: EntityId) -> Option<(usize, usize)> {
        self.panes.iter().find_map(|(id, pane)| {
            let at = pane
                .tabs
                .iter()
                .position(|t| t.editor.entity_id() == editor);
            Some((*id, at?))
        })
    }

    fn show(&mut self, pane: usize, tab: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.focused = pane;
        let tabs = self.pane_mut(pane);
        tabs.active = tab.min(tabs.tabs.len() - 1);
        let front = match (&self.compare, &self.exporter, &self.preferences) {
            (Some(compare), ..) => compare.focus_handle(cx),
            (_, Some(exporter), _) => exporter.focus_handle(cx),
            (_, _, Some(preferences)) => preferences.focus_handle(cx),
            _ => self.editor().focus_handle(cx),
        };
        window.focus(&front, cx);
        self.shown(window, cx);
    }

    /// Another document is in front, or has another name.
    fn shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.document(cx);
        let document = document.read(cx);
        window.set_window_title(&format!("{} - annie", document.name()));
        if let (Some(files), Some(path)) = (&self.files, document.path.clone()) {
            files.update(cx, |files, cx| files.show(&path, cx));
        }
        self.around(cx);
        let editor = self.editor().clone();
        if let Some(find) = &self.find {
            find.update(cx, |find, cx| find.turn_to(&editor, window, cx));
        }
        cx.notify();
    }

    /// Tells the others which folder is the one that links and tags are looked for in.
    fn around(&mut self, cx: &mut Context<Self>) {
        let editor = self.editor().clone();
        let root = self.files.as_ref().map(|f| f.read(cx).folder.clone());
        editor.update(cx, |editor, _| editor.root = root);
        if let Some(side) = self.side.clone().filter(|_| self.outline_shown) {
            let folder = self.notes_folder(cx);
            side.update(cx, |side, cx| side.turn_to(&editor, folder, cx));
        }
        cx.notify();
    }

    fn show_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show(self.focused, self.pane().active, window, cx);
    }

    /// Puts a view of a document in a pane, after the tab in front.
    fn add(
        &mut self,
        pane: usize,
        document: Entity<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Editor> {
        let editor = cx.new(|cx| Editor::new(document.clone(), cx));
        editor.update(cx, |editor, _| editor.mapped = true);
        let focus = editor.focus_handle(cx);
        let id = editor.entity_id();
        let watch = vec![
            cx.observe(&document, |_, _, cx| cx.notify()),
            cx.subscribe(&document, |this, _, Told(what): &Told, cx| {
                this.tell(what.clone(), cx)
            }),
            cx.subscribe_in(
                &editor,
                window,
                |this, editor, event, window, cx| match event {
                    Event::Follow(link) => this.follow(editor, link, window, cx),
                    Event::Scrolled(_) => {}
                    Event::Picture(path) => this.view(editor, Seen::File(path.clone()), window, cx),
                    Event::Diagram(drawing) => {
                        this.view(editor, Seen::Diagram(drawing.clone()), window, cx)
                    }
                    Event::Rested(link) => this.show_peek(editor, link.clone(), window, cx),
                    Event::Menu(at, link, reading) => {
                        this.page_menu(editor, *at, link.clone(), *reading, window, cx)
                    }
                    Event::Say(what) => this.tell(what.clone(), cx),
                    Event::Quit(save) => {
                        this.dialog = Some(Dialog {
                            title: "".into(),
                            detail: "".into(),
                            leave: Leave::Tabs(vec![editor.entity_id()]),
                        });
                        this.answer(Some(*save), window, cx);
                    }
                    Event::Leapt(selection, top) => {
                        let place = this.place(editor, *selection, *top, cx);
                        this.leave_from(place);
                    }
                },
            ),
            cx.on_focus_in(&focus, window, move |this, window, cx| {
                if let Some((pane, _)) = this.find(id).filter(|(p, _)| *p != this.focused) {
                    this.focused = pane;
                    this.shown(window, cx);
                }
            }),
        ];
        let tab = Tab {
            editor: editor.clone(),
            pinned: false,
            _watch: watch,
        };
        // A window that was opened with nothing in it doesn't keep the nothing.
        let blank = |tab: &Tab| tab.editor.read(cx).document.read(cx).is_blank();
        let only = self.panes.len() == 1 && matches!(&self.pane().tabs[..], [t] if blank(t));
        let pane = self.pane_mut(pane);
        if only && !document.read(cx).is_blank() {
            pane.tabs.clear();
        }
        let pinned = pane.tabs.iter().filter(|t| t.pinned).count();
        let at = (pane.active + 1).max(pinned).min(pane.tabs.len());
        pane.tabs.insert(at, tab);
        pane.active = at;
        editor
    }

    fn new_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.untitled += 1;
        let number = self.untitled;
        let document = cx.new(|cx| Document::untitled(number, cx));
        self.add(self.focused, document, window, cx);
        self.show_again(window, cx);
    }

    // ---- templates

    fn pick_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let all = match templates::all() {
            Ok(all) => all,
            Err(error) => return self.tell(error, cx),
        };
        let choice = |path: &PathBuf| Choice {
            title: templates::name(path),
            ..Choice::default()
        };
        let choices = all.iter().map(choice).collect();
        let none = say!("There is no such template");
        let picker = cx.new(|cx| Picker::new(say!("Begin with a template"), none, choices, 0, cx));
        self.pick(picker, Pick::Template(all), window, cx);
    }

    fn new_from(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let text = match crate::file::read(path) {
            Ok((text, _)) => text,
            Err(error) => return self.tell(error, cx),
        };
        let (text, at) = templates::filled(&text, &crate::sys::now());
        self.new_file(window, cx);
        self.document(cx).update(cx, |document, cx| {
            document.become_text(&text, cx);
            // Nothing is lost if it is closed as it is.
            document.buffer.mark_saved();
        });
        let editor = self.editor().clone();
        editor.update(cx, |editor, cx| editor.show_range(at..at, window, cx));
    }

    fn save_template(&mut self, cx: &mut Context<Self>) {
        let document = self.document(cx);
        let document = document.read(cx);
        let text = document.buffer.text();
        let heading = document.markdown.headings(text).into_iter().next();
        let name = match (&document.path, heading) {
            (Some(path), _) => templates::name(path),
            (None, heading) => heading.map_or(String::new(), |h| h.text),
        };
        let told = match templates::add(&name, text) {
            Ok(path) => say!("{name} is a template now", name = templates::name(&path)),
            Err(error) => error,
        };
        self.tell(told, cx);
    }

    fn look_for_updates(&mut self, cx: &mut Context<Self>) {
        self.tell(say!("Looking for a new version…"), cx);
        let look = cx.background_executor().spawn(async { update::look() });
        cx.spawn(async move |this, cx| {
            let found = look.await;
            let _ = this.update(cx, |this, cx| match found {
                Ok(Some(version)) => {
                    this.notice = None;
                    update::tell(News::Found(version), cx);
                }
                Ok(None) => {
                    let own = env!("CARGO_PKG_VERSION");
                    this.tell(say!("annie {own} is the newest there is", own), cx);
                }
                Err(error) => this.tell(error, cx),
            });
        })
        .detach();
    }

    fn update(&mut self, version: String, cx: &mut Context<Self>) {
        update::tell(News::Getting(version.clone()), cx);
        let new = version.clone();
        let take = cx
            .background_executor()
            .spawn(async move { update::take(&new) });
        cx.spawn(async move |this, cx| {
            let done = take.await;
            let _ = this.update(cx, |this, cx| match done {
                Ok(()) => {
                    update::tell(News::None, cx);
                    this.tell(
                        say!("annie {version} runs from the next start on", version),
                        cx,
                    );
                }
                Err(error) => {
                    update::tell(News::Found(version), cx);
                    this.tell(error, cx);
                }
            });
        })
        .detach();
    }

    /// The bar that tells of a new version.
    fn news(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let news = cx.try_global::<News>().cloned().unwrap_or_default();
        let theme = cx.global::<Theme>();
        let (accent, line) = (theme.accent, theme.line);
        let (version, getting) = match news {
            News::None => return None,
            News::Found(version) => (version, false),
            News::Getting(version) => (version, true),
        };
        use crate::controls::button;
        let said = match getting {
            true => say!("Getting annie {version}…", version),
            false => say!("annie {version} is out.", version),
        };
        let bar = aloud(div().id("news"), said.clone())
            .flex_none()
            .px(ui(16.))
            .py(ui(6.))
            .flex()
            .items_center()
            .gap(ui(6.))
            .bg(accent.opacity(0.1))
            .border_b_1()
            .border_color(line)
            .text_size(ui(12.5));
        if getting {
            return Some(bar.py(ui(12.)).child(said).into_any_element());
        }
        let (this, page, new) = (cx.entity(), update::page(&version), version.clone());
        let bar = bar
            .child(div().flex_1().min_w_0().child(said))
            .when(update::is_able(), |d| {
                d.child(button(say!("Update"), true, cx, move |_, cx| {
                    this.update(cx, |this, cx| this.update(new.clone(), cx))
                }))
            })
            .child(button(say!("What is new"), false, cx, move |_, cx| {
                cx.open_url(&page)
            }))
            .child(button(say!("Not now"), false, cx, |_, cx| {
                update::tell(News::None, cx)
            }));
        Some(bar.into_any_element())
    }

    fn register(&mut self, cx: &mut Context<Self>) {
        let work = cx
            .background_executor()
            .spawn(async { register::register() });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |this, cx| match done {
                Ok(done) => {
                    if let Some(page) = done.page {
                        cx.open_url(page);
                    }
                    this.tell(done.said, cx);
                }
                Err(error) => this.tell(error, cx),
            });
        })
        .detach();
    }

    pub fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let path = std::path::absolute(&path).unwrap_or(path);
        if path.is_dir() {
            self.open_folder(path, window, cx);
            return true;
        }
        if crate::import::Kind::of(&path).is_some_and(|k| k.is_closed()) && path.is_file() {
            self.import(vec![path], window, cx);
            return true;
        }
        if let Some(here) = self.here(cx).filter(|h| h.path.as_ref() != Some(&path)) {
            self.leave_from(here);
        }
        self.open_file(path, window, cx)
    }

    fn open_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let document = match Document::open(path, cx) {
            Ok(document) => document,
            Err(error) => {
                self.tell(error, cx);
                return false;
            }
        };
        if let Some(path) = document.read(cx).path.clone().filter(|p| p.exists()) {
            state::opened(&path);
        }
        // In the pane that has the cursor, if it is there, or else in another.
        let mut panes = self.layout.panes();
        panes.sort_by_key(|p| *p != self.focused);
        for pane in panes {
            let tabs = &self.panes[&pane].tabs;
            let same = |t: &Tab| t.editor.read(cx).document == document;
            if let Some(tab) = tabs.iter().position(same) {
                self.show(pane, tab, window, cx);
                return true;
            }
        }
        self.add(self.focused, document, window, cx);
        self.show_again(window, cx);
        true
    }

    fn ask_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(say!("Import").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = paths.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(paths))) => this.import(paths, window, cx),
                Ok(Err(error)) => this.tell(say!("Files can't be chosen: {error}", error), cx),
                _ => {}
            });
        })
        .detach();
    }

    /// Makes markdown documents of files in other formats, beside them, and opens those.
    fn import(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let folder = cx.global::<settings::Settings>().pictures.clone();
        let work = cx.background_executor().spawn(async move {
            let one = |path: PathBuf| {
                let made = crate::import::file(&path, &folder);
                (path, made)
            };
            paths.into_iter().map(one).collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let all = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let mut said = String::new();
                for (from, made) in all {
                    match made {
                        Ok(path) => {
                            let name = |p: &Path| {
                                p.file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned()
                            };
                            if said.is_empty() {
                                said = say!(
                                    "{from} is now {to} beside it",
                                    from = name(&from),
                                    to = name(&path)
                                );
                            }
                            this.open(path, window, cx);
                        }
                        Err(error) => said = error,
                    }
                }
                this.tell(said, cx);
            });
        })
        .detach();
    }

    fn use_utf8(&mut self, cx: &mut Context<Self>) {
        let document = self.document(cx);
        let was = document.update(cx, |document, cx| {
            let was = document.encoding;
            if was != crate::file::Encoding::Utf8 {
                document.encoding = crate::file::Encoding::Utf8;
                document.buffer.mark_unsaved();
                cx.notify();
            }
            was
        });
        let said = match was {
            crate::file::Encoding::Utf8 => say!("This file is UTF-8 already").to_owned(),
            was => say!(
                "This file was {encoding}. Saving it writes UTF-8",
                encoding = was.name()
            ),
        };
        self.tell(said, cx);
    }

    /// Opens the file that a link in a document leads to.
    fn follow(
        &mut self,
        from: &Entity<Editor>,
        link: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (path, heading) = match self.led_to(from, link, cx) {
            Ok(found) => found,
            Err(error) => {
                let Some(path) = self.could_be(from, link, cx) else {
                    return self.tell(error, cx);
                };
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.dialog = Some(Dialog {
                    title: say!("There is no {name} yet", name).into(),
                    detail: say!("Begin it? It would be {path}.", path = short_path(&path)).into(),
                    leave: Leave::Begin(path),
                });
                window.focus(&self.focus, cx);
                return cx.notify();
            }
        };
        if self.open(path, window, cx) {
            self.editor().clone().update(cx, |editor, cx| {
                editor.go_to_heading(&heading, window, cx);
            });
        }
    }

    /// The file a link in a document leads to, and the heading in it.
    fn led_to(
        &self,
        from: &Entity<Editor>,
        link: &str,
        cx: &App,
    ) -> Result<(PathBuf, String), String> {
        let (file, heading) = link.split_once('#').unwrap_or((link, ""));
        let path = from.read(cx).document.read(cx).path.clone();
        let folder = path.as_deref().and_then(Path::parent);
        let folder = folder.unwrap_or(Path::new(""));
        match files::lead(file, folder, &self.folder(cx)) {
            Some(path) => Ok((path, heading.to_owned())),
            None => Err(say!("There is no file {file} beside this one", file)),
        }
    }

    /// The file that could be begun for a link that leads to none.
    fn could_be(&self, from: &Entity<Editor>, link: &str, cx: &App) -> Option<PathBuf> {
        let file = link.split('#').next().filter(|f| !f.is_empty())?;
        let path = from.read(cx).document.read(cx).path.clone()?;
        let mut path = path.parent()?.join(crate::file::from_link(file));
        if path.extension().is_none() {
            path.set_extension("md");
        }
        let path = std::path::absolute(path).ok()?;
        (files::is_text(&path) && path.parent()?.is_dir()).then_some(path)
    }

    /// Shows a picture of a document by itself, with the others in it to go to.
    fn view(
        &mut self,
        from: &Entity<Editor>,
        what: Seen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (mut pictures, mut at) = (Vec::new(), 0);
        if let Seen::File(path) = &what {
            pictures = from.read(cx).all_pictures(cx);
            let place = pictures.iter().position(|(p, _)| p == path);
            at = place.unwrap_or_else(|| {
                pictures.push((path.to_owned(), String::new()));
                pictures.len() - 1
            });
        }
        let pictures = pictures.into_iter().map(|(p, w)| (Seen::File(p), w));
        let mut pictures: Vec<_> = pictures.collect();
        if pictures.is_empty() {
            pictures.push((what, String::new()));
        }
        let viewer = cx.new(|cx| Viewer::new(pictures, at, cx));
        let focus = viewer.read(cx).focus.clone();
        window.focus(&focus, cx);
        let from = from.clone();
        cx.subscribe_in(
            &viewer,
            window,
            move |this, _, _: &viewer::Closed, window, cx| {
                this.viewer = None;
                window.focus(&from.read(cx).focus_handle(cx), cx);
                cx.notify();
            },
        )
        .detach();
        self.peek = None;
        self.viewer = Some(viewer);
        cx.notify();
    }

    /// Shows the document as slides, from the one the cursor is in.
    fn present(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor().clone();
        if editor.read(cx).slides(cx).is_empty() {
            return self.tell(say!("There is nothing to show yet"), cx);
        }
        let from = editor.read(cx).selection.head;
        let slides = cx.new(|cx| Slides::new(editor.clone(), from, cx));
        let focus = slides.read(cx).focus.clone();
        window.focus(&focus, cx);
        cx.subscribe_in(&slides, window, move |this, _, Ended(at), window, cx| {
            let Some((_, before)) = this.slides.take() else {
                return;
            };
            if window.is_fullscreen() && !before {
                window.toggle_fullscreen();
            }
            window.focus(&editor.read(cx).focus_handle(cx), cx);
            editor.update(cx, |editor, cx| editor.jump(*at, window, cx));
            cx.notify();
        })
        .detach();
        let before = window.is_fullscreen();
        if !before {
            window.toggle_fullscreen();
        }
        (self.peek, self.menu) = (None, None);
        self.slides = Some((slides, before));
        cx.notify();
    }

    /// Shows what a link leads to, beside it.
    fn show_peek(
        &mut self,
        from: &Entity<Editor>,
        link: Option<(String, Bounds<Pixels>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        self.peek = None;
        if let Some((said, at)) = &link
            && let Some(said) = said.strip_prefix('!')
        {
            let target = Target::Missing(said.to_owned());
            let at = *at;
            return self.peek = Some(cx.new(|cx| Peek::new(at, target, window, cx)));
        }
        let Some((url, at)) = link.filter(|_| self.picker.is_none() && self.dialog.is_none())
        else {
            return;
        };
        let document = from.read(cx).document.clone();
        let target = if let Some(heading) = url.strip_prefix('#') {
            let document_now = document.read(cx);
            let text = document_now.buffer.text();
            match document_now.markdown.heading(text, heading) {
                Some(at) => Target::Here(document, at),
                None => Target::Missing(say!("There is no heading {heading} here", heading)),
            }
        } else if let Some(label) = url.strip_prefix("[^") {
            match peek::note(&document, label.trim_end_matches(']'), cx) {
                Some(text) => Target::Text(text),
                None => return,
            }
        } else if url.contains("://") || url.starts_with("mailto:") {
            Target::Web(url)
        } else {
            match self.led_to(from, &url, cx) {
                Ok((path, heading)) => Target::File(path, heading),
                Err(error) => Target::Missing(error),
            }
        };
        self.peek = Some(cx.new(|cx| Peek::new(at, target, window, cx)));
    }

    // ---- back and forward

    fn place(&self, editor: &Entity<Editor>, selection: Selection, top: f32, cx: &App) -> Place {
        let document = &editor.read(cx).document;
        Place {
            path: document.read(cx).path.clone(),
            document: document.downgrade(),
            selection,
            top,
        }
    }

    /// Where the user is now.
    fn here(&self, cx: &App) -> Option<Place> {
        let pane = self.pane();
        let editor = &pane.tabs.get(pane.active)?.editor;
        let (_, selection, top) = editor.read(cx).place();
        Some(self.place(editor, selection, top, cx))
    }

    fn leave_from(&mut self, place: Place) {
        self.ahead.clear();
        if self.been.last() != Some(&place) {
            self.been.push(place);
        }
        if self.been.len() > 200 {
            self.been.remove(0);
        }
    }

    fn back(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.here(cx);
        loop {
            let from = if forward {
                &mut self.ahead
            } else {
                &mut self.been
            };
            let Some(place) = from.pop() else { return };
            // Nowhere new, or in something without a file that was closed.
            if Some(&place) == here.as_ref() || !self.go_back_to(&place, window, cx) {
                continue;
            }
            let to = if forward {
                &mut self.been
            } else {
                &mut self.ahead
            };
            to.extend(here);
            return;
        }
    }

    fn go_back_to(&mut self, place: &Place, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let shows = |t: &Tab| t.editor.read(cx).document.downgrade() == place.document;
        let mut panes = self.layout.panes();
        panes.sort_by_key(|p| *p != self.focused);
        let found = panes.iter().find_map(|p| {
            let tabs = &self.panes[p].tabs;
            Some((*p, tabs.iter().position(shows)?))
        });
        match (found, &place.path) {
            (Some((pane, tab)), _) => self.show(pane, tab, window, cx),
            (None, Some(path)) if path.is_file() => {
                if !self.open_file(path.clone(), window, cx) {
                    return false;
                }
            }
            _ => return false,
        }
        self.editor().clone().update(cx, |editor, cx| {
            editor.start_at(place.selection, place.top, cx)
        });
        true
    }

    /// Another view of the document in front, in a pane of its own.
    fn split(&mut self, across: bool, window: &mut Window, cx: &mut Context<Self>) {
        let from = self.editor().clone();
        let document = from.read(cx).document.clone();
        let pane = self.new_pane(across);
        let editor = self.add(pane, document, window, cx);
        let (mode, selection, top) = from.read(cx).place();
        editor.update(cx, |editor, cx| {
            editor.run(mode, window, cx);
            editor.start_at(selection, top, cx);
        });
        self.show(pane, 0, window, cx);
    }

    fn new_pane(&mut self, across: bool) -> usize {
        let pane = self.next_pane;
        self.next_pane += 1;
        self.panes.insert(pane, Pane::default());
        self.layout.split(self.focused, across, pane);
        pane
    }

    fn next_pane(&mut self, by: usize, window: &mut Window, cx: &mut Context<Self>) {
        let panes = self.layout.panes();
        let at = panes.iter().position(|p| *p == self.focused).unwrap_or(0);
        self.focused = panes[(at + by) % panes.len()];
        self.show_again(window, cx);
    }

    /// Moves every tab into the pane that has the cursor.
    fn only_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for id in self.layout.panes() {
            if id == self.focused {
                continue;
            }
            let pane = self.panes.remove(&id).unwrap_or_default();
            for tab in pane.tabs {
                let document = tab.editor.read(cx).document.clone();
                let tabs = &self.pane().tabs;
                if !tabs.iter().any(|t| t.editor.read(cx).document == document) {
                    self.pane_mut(self.focused).tabs.push(tab);
                }
            }
        }
        self.layout = Node::Pane(self.focused);
        self.show_again(window, cx);
    }

    fn move_tab(
        &mut self,
        editor: EntityId,
        pane: usize,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((from, was)) = self.find(editor) else {
            return;
        };
        let tab = self.pane_mut(from).tabs.remove(was);
        let at = at - (from == pane && was < at) as usize;
        let to = self.pane_mut(pane);
        to.tabs.insert(at.min(to.tabs.len()), tab);
        to.tabs.sort_by_key(|t| !t.pinned);
        self.drop_empty(from);
        if let Some((pane, at)) = self.find(editor) {
            self.show(pane, at, window, cx);
        }
    }

    fn drop_empty(&mut self, id: usize) {
        let pane = self.pane_mut(id);
        pane.active = pane.active.min(pane.tabs.len().saturating_sub(1));
        if pane.tabs.is_empty() && self.panes.len() > 1 {
            self.panes.remove(&id);
            self.layout.remove(id);
            if self.focused == id {
                self.focused = self.layout.panes()[0];
            }
        }
    }

    fn pin(&mut self, editor: EntityId, cx: &mut Context<Self>) {
        let Some((pane, at)) = self.find(editor) else {
            return;
        };
        let pane = self.pane_mut(pane);
        let front = pane.tabs[pane.active].editor.entity_id();
        pane.tabs[at].pinned ^= true;
        pane.tabs.sort_by_key(|t| !t.pinned);
        let front = pane.tabs.iter().position(|t| t.editor.entity_id() == front);
        pane.active = front.unwrap_or(0);
        cx.notify();
    }

    fn reopen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(tab) = self.closed.pop() {
            if tab.path.exists() && self.open(tab.path.clone(), window, cx) {
                self.put_back(&tab, window, cx);
                return;
            }
        }
    }

    // ---- the session

    fn tab_state(&self, tab: &Tab, cx: &App) -> Option<state::Tab> {
        let editor = tab.editor.read(cx);
        let (mode, selection, top) = editor.place();
        Some(state::Tab {
            path: editor.document.read(cx).path.clone()?,
            mode: commands::name(mode).into(),
            pinned: tab.pinned,
            anchor: selection.anchor,
            head: selection.head,
            top,
        })
    }

    pub fn state(&self, window: &Window, cx: &App) -> state::Window {
        fn layout(this: &Workspace, node: &Node, cx: &App) -> Layout {
            match node {
                Node::Pane(id) => {
                    let pane = &this.panes[id];
                    let tab = |t| this.tab_state(t, cx);
                    let before = pane.tabs[..pane.active].iter().filter_map(tab).count();
                    Layout::Pane {
                        active: before,
                        tabs: pane.tabs.iter().filter_map(tab).collect(),
                    }
                }
                Node::Split { across, parts } => Layout::Split {
                    across: *across,
                    parts: parts
                        .iter()
                        .map(|(s, n)| (*s, layout(this, n, cx)))
                        .collect(),
                },
            }
        }
        let bounds = window.window_bounds();
        let area = bounds.get_bounds();
        let (at, size) = (area.origin, area.size);
        let panes = self.layout.panes();
        state::Window {
            bounds: [at.x, at.y, size.width, size.height].map(f32::from),
            maximized: matches!(bounds, WindowBounds::Maximized(_)),
            files: self.files.as_ref().map(|files| {
                let folder = files.read(cx).folder.clone();
                (folder, self.files_width.into(), self.files_shown)
            }),
            headings: (self.outline_width.into(), self.outline_shown),
            focused: panes.iter().position(|p| *p == self.focused).unwrap_or(0),
            layout: layout(self, &self.layout, cx),
        }
    }

    fn restore(&mut self, from: state::Window, window: &mut Window, cx: &mut Context<Self>) {
        self.panes.clear();
        self.layout = self.restore_layout(from.layout, window, cx);
        // A pane whose files are all gone goes too.
        for id in self.layout.panes() {
            self.drop_empty(id);
        }
        let panes = self.layout.panes();
        self.focused = panes[from.focused.min(panes.len() - 1)];
        if let Some((folder, width, shown)) = from.files.filter(|(f, ..)| f.is_dir()) {
            self.files_width = px(width.clamp(140., 600.));
            self.set_folder(folder, window, cx);
            self.files_shown = shown;
        }
        self.outline_width = px(from.headings.0.clamp(140., 600.));
        if !self.pane().tabs.is_empty() {
            if from.headings.1 {
                self.show_side(View::Headings, window, cx);
            }
            self.show_again(window, cx);
        }
    }

    fn restore_layout(
        &mut self,
        layout: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Node {
        match layout {
            Layout::Pane { active, tabs } => {
                let id = self.next_pane;
                self.next_pane += 1;
                self.panes.insert(id, Pane::default());
                self.focused = id;
                let mut front = None;
                for (at, tab) in tabs.into_iter().enumerate() {
                    // A file that is gone isn't begun anew.
                    let document = tab
                        .path
                        .is_file()
                        .then(|| Document::open(tab.path.clone(), cx));
                    let Some(Ok(document)) = document else {
                        continue;
                    };
                    let editor = self.add(id, document, window, cx).entity_id();
                    self.put_back(&tab, window, cx);
                    if at == active {
                        front = Some(editor);
                    }
                }
                let front = front.and_then(|f| self.find(f));
                self.pane_mut(id).active = front.map_or(0, |(_, at)| at);
                Node::Pane(id)
            }
            Layout::Split { across, parts } => Node::Split {
                across,
                parts: parts
                    .into_iter()
                    .map(|(share, part)| (share, self.restore_layout(part, window, cx)))
                    .collect(),
            },
        }
    }

    /// Puts the tab in front back to how it was.
    fn put_back(&mut self, tab: &state::Tab, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.pane_mut(self.focused);
        let active = pane.active;
        pane.tabs[active].pinned = tab.pinned;
        let selection = crate::buffer::Selection {
            anchor: tab.anchor,
            head: tab.head,
        };
        self.editor().clone().update(cx, |editor, cx| {
            if let Some(mode) = commands::named(&tab.mode) {
                editor.run(mode, window, cx);
            }
            editor.start_at(selection, tab.top, cx);
        });
    }

    /// Brings back what wasn't saved when annie last ended all at once.
    pub fn recover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut names = Vec::new();
        for (at, path, text) in state::recovered() {
            match path {
                Some(path) if !self.open(path.clone(), window, cx) => continue,
                Some(_) => {}
                None => self.new_file(window, cx),
            }
            let document = self.document(cx);
            document.update(cx, |document, cx| document.recover(&text, at, cx));
            let document = document.read(cx);
            if document.buffer.is_dirty() {
                names.push(document.name());
            }
        }
        if !names.is_empty() {
            let names = names.join(", ");
            self.tell(say!("Brought back what wasn't saved: {names}", names), cx);
        }
    }

    // ---- the Files panel

    fn set_folder(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.files_shown = true;
        if let Some(files) = &self.files {
            return files.update(cx, |files, cx| files.enter(folder, cx));
        }
        let files = cx.new(|cx| Files::new(folder, cx));
        cx.subscribe_in(&files, window, |this, _, event, window, cx| {
            use files::Event::*;
            match event {
                Open(path) => {
                    this.open(path.clone(), window, cx);
                }
                OpenBeside(path) => {
                    let pane = this.new_pane(true);
                    let document = Document::open(path.clone(), cx);
                    match document {
                        Ok(document) => {
                            this.add(pane, document, window, cx);
                            this.show(pane, 0, window, cx);
                        }
                        Err(error) => {
                            this.drop_empty(pane);
                            this.tell(error, cx);
                        }
                    }
                }
                Moved(from, to) => {
                    let (was, is) = (from.clone(), to.clone());
                    let work = async move {
                        if is.is_file() {
                            return versions::moved(&was, &is);
                        }
                        for path in files::under(&is, 20_000) {
                            if let Ok(rest) = path.strip_prefix(&is) {
                                versions::moved(&was.join(rest), &path);
                            }
                        }
                    };
                    cx.background_executor().spawn(work).detach();
                    for document in document::all(cx) {
                        let path = document.read(cx).path.clone();
                        let Some(rest) = path.as_ref().and_then(|p| p.strip_prefix(from).ok())
                        else {
                            continue;
                        };
                        let to = match rest.as_os_str().is_empty() {
                            true => to.clone(),
                            false => to.join(rest),
                        };
                        document.update(cx, |document, cx| document.moved(to, cx));
                    }
                    this.shown(window, cx);
                    if cx.global::<settings::Settings>().follow_links {
                        this.links_follow(from, to, cx);
                    }
                }
                Tell(what) => this.tell(what.clone(), cx),
                Menu(at, items) => this.show_menu(*at, items, window, cx),
                Leave => this.show_again(window, cx),
                Went => this.around(cx),
                Find => this.show_file(cx),
                Set(key, value) => this.set(key, value, cx),
            }
        })
        .detach();
        self.files = Some(files);
    }

    /// Shows the file in front in the Files panel, also if another folder is there.
    fn show_file(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.document(cx).read(cx).path.clone() else {
            return self.tell(say!("This document isn't a file yet."), cx);
        };
        if let Some(files) = &self.files {
            files.update(cx, |files, cx| files.reveal(&path, cx));
        }
    }

    fn open_folder(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        state::opened_folder(&folder);
        self.set_folder(folder, window, cx);
        if !self.pane().tabs.is_empty() {
            self.shown(window, cx);
        }
    }

    fn toggle_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.files_shown && !self.search_shown {
            self.files_shown = false;
            return self.show_again(window, cx);
        }
        self.search_shown = false;
        self.files_shown = true;
        if self.files.is_none() {
            let path = self.document(cx).read(cx).path.clone();
            let folder = path.as_deref().and_then(Path::parent).map(Path::to_owned);
            let folder = folder.or_else(std::env::home_dir).unwrap_or_default();
            self.open_folder(folder, window, cx);
        }
        if let Some(files) = &self.files {
            window.focus(&files.focus_handle(cx), cx);
        }
        cx.notify();
    }

    // ---- the Headings panel, and finding things

    /// Where notes are looked for, which isn't all of the user's folder for a document that
    /// has no file.
    fn notes_folder(&self, cx: &App) -> Option<PathBuf> {
        let known = self.files.is_some() || self.document(cx).read(cx).path.is_some();
        known.then(|| self.folder(cx))
    }

    fn show_side(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        self.outline_shown = true;
        let (editor, folder) = (self.editor().clone(), self.notes_folder(cx));
        if let Some(side) = &self.side {
            return side.update(cx, |side, cx| {
                side.turn_to(&editor, folder, cx);
                side.show(view, cx);
            });
        }
        let side = cx.new(|cx| Side::new(&editor, view, folder, cx));
        cx.subscribe_in(&side, window, |this, _, event, window, cx| match event {
            side::Event::Go(path, range) => {
                let none = WeakEntity::new_invalid();
                this.go_to_match(Some(path.clone()), &none, range.clone(), window, cx);
            }
            side::Event::Compare(version, when) => {
                let document = this.document(cx);
                match versions::read(version) {
                    Some(text) => this.compare(&document, Some((when.clone(), text)), window, cx),
                    None => this.tell(say!("That version can't be read any more"), cx),
                }
            }
            side::Event::Leave => this.show_again(window, cx),
        })
        .detach();
        let outline = side.read(cx).outline.clone();
        cx.subscribe_in(&outline, window, |this, _, event, window, cx| match event {
            outline::Event::Go(at) => {
                let editor = this.editor().clone();
                editor.update(cx, |editor, cx| editor.leap(*at, window, cx));
                if editor.read(cx).mode != Mode::Reading {
                    this.show_again(window, cx);
                }
            }
            outline::Event::Move(from, before) => {
                let editor = this.editor().clone();
                editor.update(cx, |editor, cx| {
                    editor.move_section(*from, *before, window, cx)
                });
            }
            outline::Event::Leave => this.show_again(window, cx),
        })
        .detach();
        self.side = Some(side);
    }

    /// What the panel at the right shows, or would if it were there.
    fn side_view(&self, cx: &App) -> View {
        self.side
            .as_ref()
            .map_or(View::Headings, |s| s.read(cx).view)
    }

    fn toggle_side(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        if self.outline_shown && self.side_view(cx) == view {
            self.outline_shown = false;
            return self.show_again(window, cx);
        }
        self.show_side(view, window, cx);
        if let Some(side) = &self.side {
            window.focus(&side.focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn ask_search(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.folder(cx);
        let chosen = {
            let editor = self.editor().read(cx);
            let text = editor.document.read(cx).buffer.text();
            text[editor.selection.range()].to_owned()
        };
        let search = match &self.search {
            Some(search) => search.clone(),
            None => {
                let at = folder.clone();
                let search = cx.new(|cx| Search::new(at, window, cx));
                cx.subscribe_in(&search, window, |this, _, event, window, cx| match event {
                    search::Event::Go(path, document, range) => {
                        this.go_to_match(path.clone(), document, range.clone(), window, cx)
                    }
                    search::Event::Tell(what) => this.tell(what.clone(), cx),
                    search::Event::Leave => this.show_again(window, cx),
                })
                .detach();
                self.search = Some(search.clone());
                search
            }
        };
        self.search_shown = true;
        search.update(cx, |search, cx| {
            search.ask(open, folder, chosen, window, cx)
        });
        cx.notify();
    }

    fn go_to_match(
        &mut self,
        path: Option<PathBuf>,
        document: &WeakEntity<Document>,
        range: std::ops::Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The list keeps the cursor, so that the next one is a key away.
        let focused = window.focused(cx);
        let place = Place {
            document: document.clone(),
            path: path.clone(),
            selection: Selection::default(),
            top: 0.,
        };
        let there = match path {
            Some(path) => self.open(path, window, cx),
            None => self.go_back_to(&place, window, cx),
        };
        if !there {
            return;
        }
        self.editor().clone().update(cx, |editor, cx| {
            let end = editor.document.read(cx).buffer.len();
            // It may have become shorter since.
            if range.end <= end {
                editor.jump(range.start, window, cx);
                editor.show_range(range, window, cx);
            }
        });
        if let Some(focused) = focused {
            window.focus(&focused, cx);
        }
    }

    fn ask_find(&mut self, replacing: bool, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor().clone();
        let bar = match self.find.as_ref().or(self.found.as_ref()) {
            Some(bar) => bar.clone(),
            None => {
                let bar = cx.new(|cx| find::Bar::new(&editor, window, cx));
                cx.subscribe_in(&bar, window, |this, bar, _: &find::Closed, window, cx| {
                    bar.update(cx, |bar, cx| bar.rest(cx));
                    this.found = this.find.take();
                    this.show_again(window, cx);
                })
                .detach();
                bar
            }
        };
        bar.update(cx, |bar, cx| {
            bar.turn_to(&editor, window, cx);
            bar.ask(replacing, window, cx);
        });
        self.find = Some(bar);
        cx.notify();
    }

    fn find_next(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.find.clone() {
            Some(bar) => bar.update(cx, |bar, cx| bar.step(forward, window, cx)),
            None => self.ask_find(false, window, cx),
        }
    }

    fn go_to(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.document(cx);
        let document = document.read(cx);
        let headings = document.markdown.headings(document.buffer.text());
        let least = headings.iter().map(|h| h.level).min().unwrap_or(1);
        let buffer = &document.buffer;
        let choices = headings.iter().map(|h| Choice {
            title: format!("{}{}", "    ".repeat((h.level - least) as usize), h.text),
            detail: say!("line {line}", line = buffer.line_of(h.at) + 1),
            keys: String::new(),
        });
        let choices = choices.collect();
        let here = self.editor().read(cx).reading_at().end;
        let at = headings.partition_point(|h| h.at <= here).saturating_sub(1);
        let lines = buffer.line_count();
        let picker = cx.new(|cx| {
            let hint = say!("Go to a heading, or a line by its number");
            Picker::new(hint, say!("There is no such heading"), choices, at, cx).with_lines(lines)
        });
        let places = headings.iter().map(|h| h.at).collect();
        self.pick(picker, Pick::Place(places), window, cx);
    }

    fn pick_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.document(cx);
        let document = document.read(cx);
        let links = document.markdown.links(document.buffer.text());
        let choices = links.iter().map(|link| Choice {
            title: match link.text.trim() {
                "" => link.url.clone(),
                text => text.into(),
            },
            detail: match link.text == link.url {
                true => String::new(),
                false => link.url.clone(),
            },
            keys: String::new(),
        });
        let choices = choices.collect();
        let picker = cx.new(|cx| {
            let foot = say!("Enter follows it    Ctrl+\\ opens it in a split    Ctrl+C copies it");
            Picker::new(
                say!("Follow a link"),
                say!("There are no such links here"),
                choices,
                0,
                cx,
            )
            .also(&[Command::Copy, Command::SplitRight], foot)
        });
        let urls = links.into_iter().map(|l| l.url).collect();
        self.pick(picker, Pick::Link(urls), window, cx);
    }

    /// Lists the marked lines of every file, as they are now.
    fn pick_bookmark(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut all = state::bookmarks();
        let mut texts = HashMap::new();
        for document in document::all(cx) {
            let document = document.read(cx);
            if let Some(path) = &document.path {
                all.retain(|(p, _)| p != path);
                if !document.bookmarks.is_empty() {
                    all.insert(0, (path.clone(), document.bookmarks.clone()));
                    texts.insert(path.clone(), document.buffer.text().to_owned());
                }
            }
        }
        let read = cx.background_executor().spawn(async move {
            let mut choices = Vec::new();
            let mut places = Vec::new();
            for (path, lines) in all {
                let text = match texts.remove(&path) {
                    Some(text) => text,
                    None => match crate::file::read(&path) {
                        Ok((text, _)) => text,
                        Err(_) => continue,
                    },
                };
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let text: Vec<&str> = text.lines().collect();
                for line in lines {
                    let title = text.get(line).map_or("", |l| l.trim());
                    choices.push(Choice {
                        title: match title {
                            "" => say!("An empty line").into(),
                            title => title.chars().take(70).collect(),
                        },
                        detail: say!("{name}, line {line}", name, line = line + 1),
                        keys: String::new(),
                    });
                    places.push((path.clone(), line));
                }
            }
            (choices, places)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (choices, places) = read.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let picker = cx.new(|cx| {
                    let none = say!("No line is marked. “Bookmark this line” marks one.");
                    Picker::new(say!("Go to a bookmark"), none, choices, 0, cx)
                });
                this.pick(picker, Pick::Bookmark(places), window, cx);
            });
        })
        .detach();
    }

    /// The folder in which files are looked for.
    fn folder(&self, cx: &App) -> PathBuf {
        if let Some(files) = &self.files {
            return files.read(cx).folder.clone();
        }
        let path = self.document(cx).read(cx).path.clone();
        let folder = path.as_deref().and_then(Path::parent).map(Path::to_owned);
        folder.or_else(std::env::home_dir).unwrap_or_default()
    }

    /// Changes the links that lead to something which was moved, in all of the folder.
    fn links_follow(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        let moved = Move {
            from: from.to_owned(),
            to: to.to_owned(),
            home: self.folder(cx),
        };
        let mut open = Vec::new();
        let mut count = 0;
        for document in document::all(cx) {
            let (path, markdown) = {
                let document = document.read(cx);
                (document.path.clone(), document.language().is_none())
            };
            let Some(path) = path else { continue };
            open.push(path.clone());
            if !markdown {
                continue;
            }
            count += document.update(cx, |document, cx| {
                let changes = moved.changes(document.buffer.text(), &path);
                let Some(first) = changes.first() else {
                    return 0;
                };
                let at = Selection::at(first.0.start);
                let saved = !document.buffer.is_dirty();
                document.edit(changes, at, at, false);
                cx.notify();
                if saved {
                    document.save_alone(cx);
                }
                1
            });
        }
        let name = to.file_name().unwrap_or_default().to_string_lossy();
        let name = name.into_owned();
        let keeping = cx.global::<settings::Settings>().keep_versions;
        let work = cx
            .background_executor()
            .spawn(async move { moved.rewrite(&open, keeping) });
        cx.spawn(async move |this, cx| {
            let (closed, wrong) = work.await;
            let _ = this.update(cx, |this, cx| match (count + closed, wrong) {
                (_, Some(wrong)) => this.tell(wrong, cx),
                (0, _) => {}
                (n, _) => this.tell(
                    say!(
                        "Links in 1 document follow {name}|Links in {n} documents follow {name}",
                        n,
                        name
                    ),
                    cx,
                ),
            });
        })
        .detach();
    }

    fn open_named(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.folder(cx);
        let recent = state::recent();
        let look = cx.background_executor().spawn(async move {
            let mut paths = files::under(&folder, 20_000);
            // The ones that were open lately come first.
            paths.sort_by_cached_key(|p| recent.iter().position(|r| r == p).unwrap_or(usize::MAX));
            let choice = |path: &PathBuf| Choice {
                title: path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into(),
                detail: path
                    .parent()
                    .and_then(|p| p.strip_prefix(&folder).ok())
                    .map_or(String::new(), |p| p.to_string_lossy().into()),
                keys: String::new(),
            };
            (paths.iter().map(choice).collect(), paths)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (choices, paths) = look.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let picker = cx.new(|cx| {
                    Picker::new(
                        say!("Open a file"),
                        say!("There is no such file here"),
                        choices,
                        0,
                        cx,
                    )
                });
                this.pick(picker, Pick::Recent(paths), window, cx);
            });
        })
        .detach();
    }

    // ---- lists and menus

    fn pick(
        &mut self,
        picker: Entity<Picker>,
        what: Pick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.subscribe_in(&picker, window, |this, _, event, window, cx| match event {
            picker::Event::Over(at) => {
                if let Some((_, Pick::Theme(_, names))) = &this.picker {
                    let own = !["system", "current"].contains(&&*names[*at]);
                    settings::try_theme(own.then(|| names[*at].clone()), cx);
                    cx.defer(windows::themed);
                }
            }
            picker::Event::Number(line) => {
                this.picker = None;
                this.show_again(window, cx);
                this.go_to_line(line - 1, window, cx);
            }
            picker::Event::Also(at, command) => {
                let Some((_, Pick::Link(urls))) = this.picker.take() else {
                    return;
                };
                let url = urls[*at].clone();
                this.show_again(window, cx);
                if *command == Command::Copy {
                    this.tell(say!("Copied {url}", url), cx);
                    return cx.write_to_clipboard(ClipboardItem::new_string(url));
                }
                this.split(true, window, cx);
                let editor = this.editor().clone();
                editor.update(cx, |editor, cx| editor.follow(&url, window, cx));
            }
            picker::Event::Cancelled => {
                if let Some((_, Pick::Theme(..))) = this.picker.take() {
                    settings::try_theme(None, cx);
                    cx.defer(windows::themed);
                }
                this.show_again(window, cx);
            }
            picker::Event::Chosen(at) => {
                let Some((_, what)) = this.picker.take() else {
                    return;
                };
                this.show_again(window, cx);
                match what {
                    Pick::Recent(paths) => {
                        this.open(paths[*at].clone(), window, cx);
                    }
                    Pick::Place(places) => this.leap(places[*at], window, cx),
                    Pick::Link(urls) => {
                        let editor = this.editor().clone();
                        editor.update(cx, |editor, cx| editor.follow(&urls[*at], window, cx));
                    }
                    Pick::Bookmark(places) => {
                        let (path, line) = &places[*at];
                        if this.open(path.clone(), window, cx) {
                            this.go_to_line(*line, window, cx);
                        }
                    }
                    Pick::Command(commands) => {
                        let run = Run(commands[*at]);
                        window.defer(cx, |window, cx| window.dispatch_action(Box::new(run), cx));
                    }
                    Pick::Theme(key, names) => {
                        settings::free_theme(cx);
                        this.set(key, &names[*at], cx);
                    }
                    Pick::Font(key, names) => this.set(key, &names[*at], cx),
                    Pick::Template(paths) => this.new_from(&paths[*at], window, cx),
                }
            }
        })
        .detach();
        window.focus(&picker.focus_handle(cx), cx);
        self.picker = Some((picker, what));
        cx.notify();
    }

    fn leap(&mut self, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor().clone();
        editor.update(cx, |editor, cx| editor.leap(to, window, cx));
    }

    fn go_to_line(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.document(cx);
        let buffer = &document.read(cx).buffer;
        let to = buffer.line(line.min(buffer.line_count() - 1)).start;
        self.leap(to, window, cx);
    }

    fn pick_recent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let front = self.document(cx).read(cx).path.clone();
        let mut paths = state::recent();
        paths.retain(|p| Some(p) != front.as_ref() && p.is_file());
        let choices = paths.iter().map(|path| Choice {
            title: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            detail: short_path(path.parent().unwrap_or(path)),
            keys: String::new(),
        });
        let choices = choices.collect();
        let picker = cx.new(|cx| {
            let none = say!("No other file was open lately");
            Picker::new(say!("Open a recent file"), none, choices, 0, cx)
        });
        self.pick(picker, Pick::Recent(paths), window, cx);
    }

    fn show_menu(
        &mut self,
        at: gpui::Point<Pixels>,
        items: &Items,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = items.clone();
        let menu = cx.new(|cx| Menu::new(at, items, cx));
        let before = window.focused(cx);
        cx.subscribe_in(
            &menu,
            window,
            move |this, _, _: &menu::Closed, window, cx| {
                this.menu = None;
                match &before {
                    Some(before) => window.focus(before, cx),
                    None => this.show_again(window, cx),
                }
                cx.notify();
            },
        )
        .detach();
        window.focus(&menu.focus_handle(cx), cx);
        self.menu = Some(menu);
        cx.notify();
    }

    fn tab_menu(
        &mut self,
        editor: EntityId,
        at: gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((pane, tab)) = self.find(editor) else {
            return;
        };
        self.show(pane, tab, window, cx);
        let command = |c: Command| self.command_item(c, cx);
        let mut pin = command(Command::PinTab);
        if self.panes[&pane].tabs[tab].pinned
            && let Some(pin) = &mut pin
        {
            pin.label = say!("Unpin tab").into();
        }
        let mut items = vec![
            command(Command::Close),
            command(Command::CloseOthers),
            command(Command::Reopen),
            None,
            pin,
            command(Command::SplitRight),
            command(Command::SplitDown),
        ];
        let path = self.document(cx).read(cx).path.clone();
        if let Some(path) = path {
            let path = path.to_string_lossy().into_owned();
            items.push(None);
            items.push(menu::item(say!("Copy path"), move |_, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(path.clone()))
            }));
        }
        self.show_menu(at, &items, window, cx);
    }

    fn page_menu(
        &mut self,
        editor: &Entity<Editor>,
        at: gpui::Point<Pixels>,
        link: Option<String>,
        reading: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use Command::*;
        self.peek = None;
        let all = |of: &[Command]| {
            of.iter()
                .map(|c| self.command_item(*c, cx))
                .collect::<Vec<_>>()
        };
        let page = editor.read(cx);
        let mut items = Vec::new();
        if let Some(link) = link {
            let (to, url) = (editor.clone(), link.clone());
            items.push(menu::item(say!("Follow the link"), move |window, cx| {
                to.update(cx, |editor, cx| editor.follow(&url, window, cx))
            }));
            items.push(menu::item(say!("Copy its address"), move |_, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(link.clone()))
            }));
            items.push(None);
        }
        let mut copies = all(&[CopyFormatted, CopyText, CopyMarkdown]);
        copies.extend([
            None,
            menu::item(say!("Save as a picture…"), |window, cx| {
                window.dispatch_action(Box::new(Run(ExportPng)), cx)
            }),
        ]);
        if reading {
            items.extend(all(&[Copy]));
            items.push(menu::sub(say!("Copy as"), copies));
            items.extend(all(&[SelectAll]));
        } else {
            items.extend(all(&[Cut, Copy]));
            items.push(menu::sub(say!("Copy as"), copies));
            items.extend(all(&[Paste, PastePlain, SelectAll]));
            if page.in_table(cx) {
                let mut row = all(&[RowAbove, RowBelow, MoveRowUp, MoveRowDown, RemoveRow]);
                let mut column = all(&[ColumnLeft, ColumnRight, MoveColumnLeft, MoveColumnRight]);
                column.extend(all(&[AlignLeft, AlignCenter, AlignRight, RemoveColumn]));
                for (items, lines) in [(&mut row, &[4, 2][..]), (&mut column, &[7, 4, 2])] {
                    lines.iter().for_each(|at| items.insert(*at, None));
                }
                items.extend([
                    None,
                    menu::sub(say!("Row"), row),
                    menu::sub(say!("Column"), column),
                ]);
                items.extend(all(&[TidyTable]));
            }
        }
        self.show_menu(at, &items, window, cx);
    }

    /// Only the page, over the whole screen; or everything again as it was.
    fn full_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.bare.take() {
            Some((files, outline)) => {
                (self.files_shown, self.outline_shown) = (files, outline);
                self.notice = None;
                if window.is_fullscreen() {
                    window.toggle_fullscreen();
                }
            }
            None => {
                self.bare = Some((self.files_shown, self.outline_shown));
                (self.files_shown, self.outline_shown) = (false, false);
                if !window.is_fullscreen() {
                    window.toggle_fullscreen();
                }
                let key = settings::key(Command::FullScreen, cx);
                self.tell(say!("{key} brings the rest of annie back", key), cx);
                self.show_again(window, cx);
            }
        }
        cx.notify();
    }

    fn status_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (muted, text) = (theme.muted, theme.text);
        let editor = self.editor().read(cx);
        let document = editor.document.read(cx);
        let buffer = &document.buffer;
        let head = editor.selection.head;
        let line = buffer.line_of(head);
        let column = buffer.text()[buffer.line(line).start..head].chars().count();
        let shown = match document.language() {
            Some(language) => language.to_owned(),
            None => commands::info(editor.place().0).title().to_owned(),
        };
        let place = say!(
            "Line {line}, column {column}",
            line = line + 1,
            column = column + 1
        );
        let ends = if buffer.eol == "\r\n" { "CRLF" } else { "LF" };
        let part = |words: String, command: Option<Command>| {
            div()
                .id(SharedString::from(words.clone()))
                .role(if command.is_some() {
                    Role::Button
                } else {
                    Role::Label
                })
                .aria_label(words.clone())
                .child(words)
                .when_some(command, |d, command| {
                    d.hover(move |d| d.text_color(text)).on_click(cx.listener(
                        move |this, _, window, cx| {
                            window.focus(&this.editor().focus_handle(cx), cx);
                            window.dispatch_action(Box::new(Run(command)), cx);
                        },
                    ))
                })
        };
        called(div().id("status-bar"), Role::Group, say!("Status bar"))
            .flex_none()
            .h(ui(26.))
            .px(ui(14.))
            .flex()
            .items_center()
            .gap(ui(20.))
            .border_t_1()
            .border_color(theme.line)
            .text_size(ui(12.))
            .text_color(muted)
            .child(part(shown, Some(Command::NextMode)))
            .child(div().flex_1())
            .child(part(place, Some(Command::GoTo)))
            .child(part(ends.into(), None))
            .child(part(
                document.encoding.name().into(),
                (document.encoding != crate::file::Encoding::Utf8).then_some(Command::UseUtf8),
            ))
            .child(part(editor.words(), Some(Command::Statistics)))
            .into_any_element()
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
        self.complaining = false;
        cx.notify();
    }

    fn ask_open(&mut self, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: !folder,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = paths.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    for path in paths {
                        this.open(path, window, cx);
                    }
                }
                Ok(Err(error)) => this.tell(say!("Files can't be chosen: {error}", error), cx),
                _ => {}
            });
        })
        .detach();
    }

    /// Saves a document, asking for a name if it has none or `anew`. True once it is saved.
    fn save(
        &mut self,
        document: Entity<Document>,
        anew: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<bool> {
        let path = document.read(cx).path.clone();
        let ask = match (&path, anew) {
            (Some(_), false) => None,
            _ => {
                let folder = path.as_deref().and_then(Path::parent).map(Path::to_owned);
                let panel = self.files.as_ref().map(|f| f.read(cx).folder.clone());
                let folder = folder.or(panel).or_else(std::env::home_dir);
                let mut name = document.read(cx).name();
                if path.is_none() {
                    name.push_str(".md");
                }
                Some(cx.prompt_for_new_path(&folder.unwrap_or_default(), Some(&name)))
            }
        };
        cx.spawn_in(window, async move |this, cx| {
            let path = match ask {
                None => path,
                Some(ask) => match ask.await {
                    Ok(Ok(path)) => path,
                    Ok(Err(error)) => {
                        let message = say!("A place to save can't be chosen: {error}", error);
                        let _ = this.update(cx, |this, cx| this.tell(message, cx));
                        None
                    }
                    Err(_) => None,
                },
            };
            let Some(path) = path else { return false };
            let to = path.clone();
            let saving = cx.update(|_, cx| {
                let other = document::find(&path, cx).filter(|other| *other != document);
                match other {
                    Some(other) => {
                        let name = other.read(cx).name();
                        let why = say!("{name} is open already. Close it to write over it", name);
                        Task::ready(Err(why))
                    }
                    None => document.update(cx, |document, cx| document.save(path, cx)),
                }
            });
            let Ok(saving) = saving else { return false };
            let saved = saving.await;
            let _ = this.update_in(cx, |this, window, cx| match &saved {
                Ok(()) => {
                    state::opened(&to);
                    this.shown(window, cx)
                }
                Err(error) => this.tell(error.clone(), cx),
            });
            saved.is_ok()
        })
    }

    // ---- exporting

    fn ask_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.document(cx).read(cx).name().into();
        let folder = self.folder(cx);
        let folder = folder.file_name().map(|n| n.to_string_lossy().into_owned());
        let format = self.format;
        let chosen = !self.editor().read(cx).selection.is_empty();
        let folder = folder.map(Into::into);
        let exporter = cx.new(|cx| Exporter::new(format, name, folder, chosen, cx));
        cx.subscribe_in(&exporter, window, |this, _, event, window, cx| {
            match event {
                export::Event::Set(key, value) => return this.set(key, value, cx),
                export::Event::Make(format, which) => this.export(*format, *which, window, cx),
                export::Event::Closed => {}
            }
            this.exporter = None;
            this.show_again(window, cx);
        })
        .detach();
        window.focus(&exporter.focus_handle(cx), cx);
        self.exporter = Some(exporter);
        cx.notify();
    }

    fn job(&self, format: Format, cx: &App) -> Job {
        let settings = cx.global::<settings::Settings>();
        Job {
            format,
            sheet: settings.sheet.clone(),
            theme: cx.global::<Theme>().clone(),
            kind: settings.kind.clone(),
            home: self.folder(cx),
            renderer: cx.svg_renderer(),
        }
    }

    /// Copies what is selected, or all of the page if nothing is.
    fn copy_as(&mut self, command: Command, cx: &mut Context<Self>) {
        let job = self.job(Format::Text, cx);
        let editor = self.editor().read(cx);
        let range = editor.selection.range();
        let document = editor.document.read(cx);
        let (path, text) = (document.path.clone(), document.buffer.text());
        let what = if range.is_empty() {
            say!("The page")
        } else {
            say!("The selection")
        };
        let text = match range.is_empty() {
            true => text.to_owned(),
            false => text[range].to_owned(),
        };
        if command == Command::CopyMarkdown {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            return self.tell(say!("{what} is copied as markdown", what), cx);
        }
        let owner = crate::print::front();
        let made = crate::sys::aside(move || {
            let plain = job.make(&text, path.as_deref(), &[]).unwrap_or_default();
            let plain = String::from_utf8(plain).unwrap_or_default();
            if command == Command::CopyText {
                return (plain, String::new(), Ok(()));
            }
            let folder = path.as_deref().and_then(Path::parent);
            let html = crate::html::placed(&crate::html::plain(&text), folder);
            let done = match cfg!(unix) {
                true => crate::clip::formatted(&html, &plain, owner),
                false => Ok(()),
            };
            (plain, html, done)
        });
        cx.spawn(async move |this, cx| {
            let (plain, html, mut done) = made.await;
            let _ = this.update(cx, |this, cx| {
                let how = match command {
                    Command::CopyText => {
                        cx.write_to_clipboard(ClipboardItem::new_string(plain));
                        say!("as plain text")
                    }
                    _ => {
                        if cfg!(windows) {
                            done = crate::clip::formatted(&html, &plain, owner);
                        }
                        say!("with its formatting")
                    }
                };
                match done {
                    Ok(()) => this.tell(say!("{what} is copied {how}", what, how), cx),
                    Err(error) => this.tell(error, cx),
                }
            });
        })
        .detach();
    }

    fn print(&mut self, cx: &mut Context<Self>) {
        let job = self.job(Format::Pdf, cx);
        let document = self.document(cx).read(cx);
        let (path, text) = (document.path.clone(), document.buffer.text().to_owned());
        let (title, owner) = (document.name(), crate::print::front());
        // The system's window can wait for its answer as long as it likes, so not among
        // the threads that other work is done on.
        let answer = crate::sys::aside(move || {
            crate::print::print(&job, &title, &text, path.as_deref(), owner)
        });
        cx.spawn(async move |this, cx| {
            let said = match answer.await {
                Ok(true) => say!("Given to the printer").to_owned(),
                Ok(false) => return,
                Err(error) => error,
            };
            let _ = this.update(cx, |this, cx| this.tell(said, cx));
        })
        .detach();
    }

    /// Asks where to, and makes a file of the document, or of every one in the folder.
    fn export(
        &mut self,
        format: Format,
        which: Which,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.format = format;
        let job = self.job(format, cx);
        if which == Which::Folder {
            return self.export_folder(job, window, cx);
        }
        let chosen = self.editor().read(cx).selection.range();
        let document = self.document(cx).read(cx);
        let text = document.buffer.text();
        let text = match which {
            Which::Selection => text[chosen].to_owned(),
            _ => text.to_owned(),
        };
        let path = document.path.clone();
        let name = Path::new(&document.name()).with_extension(format.ending());
        let folder = path.as_deref().and_then(Path::parent).map(Path::to_owned);
        let folder = folder.unwrap_or_else(|| self.folder(cx));
        let ask = cx.prompt_for_new_path(&folder, Some(&name.to_string_lossy()));
        cx.spawn_in(window, async move |this, cx| {
            let to = match ask.await {
                Ok(Ok(Some(to))) => to,
                Ok(Err(error)) => {
                    let message = say!("A place to save can't be chosen: {error}", error);
                    let _ = this.update(cx, |this, cx| this.tell(message, cx));
                    return;
                }
                _ => return,
            };
            let to = match to.extension() {
                Some(_) => to,
                None => to.with_extension(format.ending()),
            };
            let _ = this.update(cx, |this, cx| this.tell(say!("Exporting…"), cx));
            let place = to.clone();
            let making = cx.background_spawn(async move {
                crate::file::write(&place, &job.make(&text, path.as_deref(), &[])?)
            });
            let done = making.await;
            let said = done.map_or_else(
                |e| e,
                |()| say!("Exported to {path}", path = short_path(&to)),
            );
            let _ = this.update(cx, |this, cx| this.tell(said, cx));
        })
        .detach();
    }

    fn export_folder(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        let ask = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(say!("Export here").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let to = match ask.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(error)) => {
                    let message = say!("A folder can't be chosen: {error}", error);
                    let _ = this.update(cx, |this, cx| this.tell(message, cx));
                    None
                }
                _ => None,
            };
            let Some(to) = to else { return };
            let _ = this.update(cx, |this, cx| this.tell(say!("Exporting…"), cx));
            let place = to.clone();
            let making = cx.background_spawn(async move {
                let from = job.home.clone();
                job.folder(&from, &place)
            });
            let (count, wrong) = making.await;
            let said = match &wrong[..] {
                [] if count == 0 => say!("There are no documents in the folder").into(),
                [] => say!(
                    "Exported 1 document to {path}|Exported {n} documents to {path}",
                    n = count,
                    path = short_path(&to)
                ),
                [first, ..] => say!(
                    "Exported {done} of {n} documents. {first}",
                    done = count - wrong.len(),
                    n = count,
                    first
                ),
            };
            let _ = this.update(cx, |this, cx| this.tell(said, cx));
        })
        .detach();
    }

    /// The documents with changes that aren't saved, and that nothing will show any more.
    fn unsaved(&self, leave: &Leave, cx: &mut Context<Self>) -> Vec<Entity<Document>> {
        let mut going = match leave {
            Leave::Annie => document::all(cx),
            Leave::Begin(_) => return Vec::new(),
            Leave::Window => self.documents(cx),
            Leave::Tabs(tabs) => {
                let (go, stay): (Vec<_>, Vec<_>) =
                    self.editors().partition(|e| tabs.contains(&e.entity_id()));
                let shown = |document: &Entity<Document>| {
                    stay.iter().any(|e| e.read(cx).document == *document)
                };
                let mut going: Vec<_> = go.iter().map(|e| e.read(cx).document.clone()).collect();
                going.retain(|d| !shown(d));
                going
            }
        };
        if *leave != Leave::Annie {
            let elsewhere = windows::shown_beside(cx.entity_id(), cx);
            going.retain(|d| !elsewhere.contains(d));
        }
        going.retain(|d| d.read(cx).buffer.is_dirty());
        going
    }

    /// Leaves, or asks first if that would lose something.
    fn leave(&mut self, leave: Leave, window: &mut Window, cx: &mut Context<Self>) {
        let unsaved = self.unsaved(&leave, cx);
        if unsaved.is_empty() {
            return self.left(leave, window, cx);
        }
        let names: Vec<String> = unsaved.iter().map(|d| d.read(cx).name()).collect();
        let title = match &names[..] {
            [name] => say!("Save {name}?", name),
            _ => say!("Save {n} file?|Save {n} files?", n = names.len()),
        };
        let detail = match &names[..] {
            [_] => say!("It has changes that will be lost otherwise.").into(),
            _ => say!(
                "{names} have changes that will be lost otherwise.",
                names = names.join(", ")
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
        // What isn't saved by now was given up.
        for document in self.unsaved(&leave, cx) {
            document.update(cx, |document, _| document.forget());
        }
        let tabs = match leave {
            Leave::Tabs(tabs) => tabs,
            Leave::Begin(path) => {
                self.open(path, window, cx);
                return;
            }
            Leave::Window => {
                self.leaving = true;
                windows::closing(self.state(window, cx), cx.entity_id(), cx);
                return window.remove_window();
            }
            Leave::Annie => return cx.defer(windows::quit),
        };
        for tab in tabs {
            let Some((id, at)) = self.find(tab) else {
                continue;
            };
            let state = self.tab_state(&self.panes[&id].tabs[at], cx);
            self.closed.extend(state);
            let pane = self.pane_mut(id);
            pane.tabs.remove(at);
            pane.active -= (at < pane.active) as usize;
            self.drop_empty(id);
        }
        match self.pane().tabs.is_empty() {
            true => {
                self.untitled = 0;
                self.new_file(window, cx)
            }
            false => self.show_again(window, cx),
        }
    }

    /// Closes a tab; the last one leaves an empty page, and an empty page closes the window.
    fn close(&mut self, editor: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.editors().count() == 1 && self.document(cx).read(cx).is_blank();
        match last {
            true => self.leave(Leave::Window, window, cx),
            false => self.leave(Leave::Tabs(vec![editor]), window, cx),
        }
    }

    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.leaving && !self.unsaved(&Leave::Window, cx).is_empty() {
            self.leave(Leave::Window, window, cx);
            return false;
        }
        if !self.leaving {
            self.leaving = true;
            windows::closing(self.state(window, cx), cx.entity_id(), cx);
        }
        true
    }

    /// Yes saves, no doesn't, and None stays.
    fn answer(&mut self, save: Option<bool>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog { leave, .. }) = self.dialog.take() else {
            return;
        };
        self.show_again(window, cx);
        match save {
            None => {}
            Some(false) => self.left(leave, window, cx),
            Some(true) => {
                let unsaved = self.unsaved(&leave, cx);
                cx.spawn_in(window, async move |this, cx| {
                    for document in unsaved {
                        let save = this.update_in(cx, |this, window, cx| {
                            this.save(document, false, window, cx)
                        });
                        let Ok(save) = save else { return };
                        if !save.await {
                            return;
                        }
                    }
                    let _ = this.update_in(cx, |this, window, cx| this.left(leave, window, cx));
                })
                .detach();
            }
        }
    }

    fn change_theme(&mut self, by: isize, cx: &mut Context<Self>) {
        let names = theme::names();
        let now = cx.global::<Theme>().name.clone();
        let now = names.iter().position(|name| *now == **name);
        let next = match now {
            Some(now) => (now as isize + by).rem_euclid(names.len() as isize) as usize,
            None => 0,
        };
        settings::free_theme(cx);
        self.tell(say!("Theme: {name}", name = names[next]), cx);
        self.set("theme", &names[next], cx);
    }

    /// Changes a setting, in the file too.
    fn set(&mut self, key: &str, value: &str, cx: &mut Context<Self>) {
        match settings::write(key, value, cx) {
            Ok(wrong) => self.complain(wrong, cx),
            Err(error) => self.tell(error, cx),
        }
        cx.defer(windows::themed);
    }

    /// Says what is wrong with the settings.
    pub fn complain(&mut self, wrong: Vec<String>, cx: &mut Context<Self>) {
        match &wrong[..] {
            [] if self.complaining => {
                // It was put right.
                self.notice = None;
                cx.notify();
            }
            [] => {}
            [one] => self.tell(one.clone(), cx),
            [first, rest @ ..] => {
                self.tell(say!("{first} (and {n} more)", first, n = rest.len()), cx);
            }
        }
        self.complaining = !wrong.is_empty();
    }

    pub fn themed(&mut self, cx: &mut Context<Self>) {
        for editor in self.editors() {
            editor.update(cx, |editor, cx| editor.themed(cx));
        }
        cx.notify();
    }

    fn zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        settings::set_zoom(zoom, cx);
        let percent = (settings::zoom(cx) * 100.).round();
        self.tell(format!("{percent}%"), cx);
        cx.defer(windows::themed);
    }

    fn show_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let preferences = cx.new(Preferences::new);
        cx.subscribe_in(&preferences, window, |this, _, event, window, cx| {
            use preferences::Event;
            match event {
                Event::Set(key, value) => this.set(key, value, cx),
                Event::Keys(command, keys) => {
                    let now = cx.global::<settings::Settings>();
                    let taken = keys.iter().flatten().find_map(|key| {
                        let has = |info: &&commands::Info| {
                            let keys = now.keys_of(info.command);
                            info.command != *command && keys.iter().any(|(_, k)| k == key)
                        };
                        let other = commands::ALL.iter().find(has)?;
                        let (key, other) = (settings::spelled(key), other.title());
                        Some(say!("{key} was for “{other}” until now", key, other))
                    });
                    match settings::write_keys(*command, keys.as_deref(), cx) {
                        Ok(wrong) => this.complain(wrong, cx),
                        Err(error) => this.tell(error, cx),
                    }
                    if let Some(taken) = taken {
                        this.tell(taken, cx);
                    }
                    cx.notify();
                }
                Event::Pick(key) if *key == "language" || key.ends_with("theme") => {
                    this.pick_theme(key, window, cx)
                }
                Event::Pick(key) => this.pick_font(key, window, cx),
                Event::Run(Command::Register) => this.register(cx),
                Event::Run(command) => {
                    this.preferences = None;
                    this.show_again(window, cx);
                    this.run(*command, window, cx);
                }
                Event::Closed => {
                    this.preferences = None;
                    this.show_again(window, cx);
                }
            }
        })
        .detach();
        window.focus(&preferences.focus_handle(cx), cx);
        self.preferences = Some(preferences);
        cx.notify();
    }

    fn pick_font(&mut self, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let mut names = cx.text_system().all_font_names();
        names.retain(|name| !name.starts_with('.'));
        names.sort_by_key(|name| name.to_lowercase());
        names.dedup();
        names.insert(0, String::new());
        let kind = cx.global::<settings::Settings>().kind.clone();
        let now = match key {
            "font" => kind.font,
            "heading-font" => kind.heading_font,
            _ => kind.code_font,
        };
        let at = now.and_then(|now| names.iter().position(|n| *n == *now));
        let choices = names.iter().map(|name| Choice {
            title: match name.as_str() {
                "" => say!("As the theme has it").into(),
                name => name.into(),
            },
            ..Choice::default()
        });
        let choices = choices.collect();
        let picker = cx.new(|cx| {
            Picker::new(
                say!("Choose a font"),
                say!("There is no such font"),
                choices,
                at.unwrap_or(0),
                cx,
            )
            .narrow()
        });
        self.pick(picker, Pick::Font(key, names), window, cx);
    }

    fn edit_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(colors) = &self.colors {
            return window.focus(&colors.focus_handle(cx), cx);
        }
        let colors = cx.new(Colors::new);
        cx.subscribe_in(&colors, window, |this, _, event, window, cx| {
            use colors::Event;
            match event {
                Event::Changed => cx.defer(windows::themed),
                Event::Saved(Ok(name)) => {
                    let key = settings::theme_saved(cx);
                    if settings::theme_name(cx).as_ref() != Some(name) {
                        settings::free_theme(cx);
                    }
                    this.set(key, name, cx);
                }
                Event::Saved(Err(error)) => this.tell(error.clone(), cx),
                Event::Open(path) => {
                    this.open(path.clone(), window, cx);
                }
                Event::Closed => {
                    this.colors = None;
                    this.show_again(window, cx);
                }
            }
        })
        .detach();
        window.focus(&colors.focus_handle(cx), cx);
        self.colors = Some(colors);
        cx.notify();
    }

    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = settings::path() else {
            return self.tell(say!("There is no folder for the settings"), cx);
        };
        if !path.exists() {
            let folder = path.parent().unwrap_or(&path);
            let made = std::fs::create_dir_all(folder).map_err(|e| e.to_string());
            let made = made.and_then(|()| crate::file::write(&path, settings::FIRST.as_bytes()));
            if let Err(error) = made {
                return self.tell(error, cx);
            }
        }
        self.open(path, window, cx);
    }

    fn help(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = crate::help::text(cx);
        let document = cx.new(|cx| Document::told(say!("Help"), text, cx));
        let editor = self.add(self.focused, document, window, cx);
        editor.update(cx, |editor, cx| {
            editor.run(Command::Reading, window, cx);
        });
        self.show_again(window, cx);
    }

    // ---- choosing from every command, and every theme

    fn palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let all = commands::ALL
            .iter()
            .filter(|c| c.command != Command::Palette);
        let (commands, choices) = all
            .map(|info| {
                let choice = Choice {
                    title: info.title().into(),
                    detail: word(info.group).into(),
                    keys: settings::key(info.command, cx),
                };
                (info.command, choice)
            })
            .unzip();
        let picker = cx.new(|cx| {
            Picker::new(
                say!("Run a command"),
                say!("There is no such command"),
                choices,
                0,
                cx,
            )
        });
        self.pick(picker, Pick::Command(commands), window, cx);
    }

    fn pick_theme(&mut self, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let mut names = match key {
            "language" => lang::ALL.iter().map(|l| l.code.to_owned()).collect(),
            _ => theme::names(),
        };
        let settings = cx.global::<settings::Settings>().clone();
        let now = match key {
            "theme" => cx.global::<Theme>().name.to_string(),
            "light-theme" => settings.light_theme.clone(),
            "dark-theme" => settings.dark_theme.clone(),
            "pdf-theme" => settings.sheet.pdf_theme.clone(),
            "language" => settings.language.clone().unwrap_or("system".into()),
            _ => settings.sheet.html_theme.clone(),
        };
        match key {
            "theme" | "language" => names.insert(0, "system".into()),
            "pdf-theme" | "html-theme" => names.insert(0, "current".into()),
            _ => {}
        }
        let at = match settings.theme.is_none() && key == "theme" {
            true => 0,
            false => names.iter().position(|n| *n == now).unwrap_or(0),
        };
        let choices = names.iter().map(|name| Choice {
            title: match name.as_str() {
                "system" => say!("Follow the system").into(),
                "current" => say!("As on the screen").into(),
                name if key == "language" => {
                    lang::find(name).map_or("", |at| lang::ALL[at].name).into()
                }
                name => name.into(),
            },
            ..Choice::default()
        });
        let choices = choices.collect();
        let hint = match key {
            "theme" => say!("Choose a theme"),
            "language" => say!("Choose a language"),
            "light-theme" => say!("Choose the theme for a light system"),
            "dark-theme" => say!("Choose the theme for a dark system"),
            _ => say!("Choose the theme for exports"),
        };
        let none = match key {
            "language" => say!("There is no such language"),
            _ => say!("There is no such theme"),
        };
        let picker = cx.new(|cx| Picker::new(hint, none, choices, at, cx).narrow());
        let what = match key {
            "language" => Pick::Font(key, names),
            _ => Pick::Theme(key, names),
        };
        self.pick(picker, what, window, cx);
    }

    /// What is picked with a mouse. All else has a key, a button or a place in the settings,
    /// and "All commands" finds it by name.
    fn main_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use Command::*;
        let short = |command: Command, label: &'static str| {
            let mut item = self.command_item(command, cx)?;
            item.label = label.into();
            Some(item)
        };
        let is = |command: Command| self.command_item(command, cx);

        let front = self.document(cx).read(cx).path.clone();
        let paths = state::recent().into_iter();
        let paths = paths.filter(|path| Some(path) != front.as_ref() && path.is_file());
        let this = cx.weak_entity();
        let mut recent: Items = paths
            .take(8)
            .map(|path| {
                let name = path.file_name().unwrap_or_default();
                let (this, to) = (this.clone(), path.clone());
                let mut item = menu::item(name.to_string_lossy().into_owned(), move |w, cx| {
                    let _ = this.update(cx, |this, cx| this.open(to.clone(), w, cx));
                })?;
                item.keys = brief(&short_path(path.parent().unwrap_or(&path))).into();
                Some(item)
            })
            .collect();
        if !recent.is_empty() {
            recent.push(None);
        }
        recent.push(short(Recent, say!("All of them…")));
        let export = vec![
            short(ExportPdf, say!("PDF…")),
            short(ExportDocx, say!("Word…")),
            short(ExportOdt, say!("OpenDocument…")),
            short(ExportRtf, say!("Rich text…")),
            short(ExportEpub, say!("EPUB…")),
            short(ExportHtml, say!("HTML…")),
            short(ExportPng, say!("Picture…")),
            short(ExportText, say!("Plain text…")),
            None,
            short(Export, say!("More choices…")),
        ];
        let zoom = |by: Option<f32>| {
            let this = cx.weak_entity();
            move |_: &mut Window, cx: &mut App| {
                let to = by.map_or(1., |by| settings::zoom(cx) * by);
                let _ = this.update(cx, |this, cx| this.zoom(to, cx));
            }
        };
        let size = menu::Size {
            now: |cx| format!("{:.0}%", settings::zoom(cx) * 100.),
            less: Rc::new(zoom(Some(1. / 1.1))),
            more: Rc::new(zoom(Some(1.1))),
        };
        let items = vec![
            is(New),
            is(Open),
            is(OpenFolder),
            menu::sub(say!("Open recent"), recent),
            None,
            is(Save),
            is(SaveAs),
            menu::sub(say!("Export"), export),
            is(Print),
            None,
            is(Replace),
            short(SearchFolder, say!("Search the folder")),
            None,
            menu::sized(say!("Text size"), zoom(None), size),
            short(Themes, say!("Theme…")),
            short(FullScreen, say!("Full screen")),
            is(Present),
            None,
            short(Palette, say!("All commands…")),
            is(Settings),
            short(Help, say!("Help")),
            is(Quit),
        ];
        self.show_menu(gpui::point(ui(20.), ui(40.)), &items, window, cx);
    }

    fn command_item(&self, command: Command, cx: &App) -> Option<menu::Item> {
        let act = move |w: &mut Window, cx: &mut App| {
            w.dispatch_action(Box::new(Run(command)), cx);
        };
        let mut item = menu::item(commands::info(command).title(), act)?;
        item.keys = settings::key(command, cx).into();
        Some(item)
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
        self.peek = None;
        let picking = self.picker.take();
        if let Some((_, Pick::Theme(..))) = &picking {
            settings::try_theme(None, cx);
            cx.defer(windows::themed);
        }
        if picking.is_some() | self.menu.take().is_some() {
            self.show_again(window, cx);
        }
        let front = self.editor().entity_id();
        let (pane, at) = (self.focused, self.pane().active);
        let count = self.pane().tabs.len();
        match command {
            New => self.new_file(window, cx),
            NewFrom => self.pick_template(window, cx),
            SaveTemplate => self.save_template(cx),
            Templates => match templates::folder() {
                Ok(folder) => self.open_folder(folder, window, cx),
                Err(error) => self.tell(error, cx),
            },
            Register => self.register(cx),
            Updates => self.look_for_updates(cx),
            NewWindow => cx.defer(windows::new),
            Open => self.ask_open(false, window, cx),
            OpenFolder => self.ask_open(true, window, cx),
            Import => self.ask_import(window, cx),
            UseUtf8 => self.use_utf8(cx),
            Recent => self.pick_recent(window, cx),
            OpenNamed => self.open_named(window, cx),
            Find | Replace => self.ask_find(command == Replace, window, cx),
            FindNext | FindPrevious => self.find_next(command == FindNext, window, cx),
            SearchFolder | ReplaceOpen => {
                let same = |s: &Entity<Search>| {
                    let search = s.read(cx);
                    search.is_open() == (command == ReplaceOpen)
                        && search.focus_handle(cx).is_focused(window)
                };
                match self.search_shown && self.search.as_ref().is_some_and(same) {
                    // The same key again puts it away.
                    true => {
                        self.search_shown = false;
                        self.show_again(window, cx);
                    }
                    false => self.ask_search(command == ReplaceOpen, window, cx),
                }
            }
            Map | SwapPanels | LineNumbers | FocusMode | Typewriter | WordCount | Toolbar
            | StatusBar | Checks => {
                let settings = cx.global::<settings::Settings>();
                let on = match command {
                    Map => settings.map,
                    SwapPanels => settings.swap_panels,
                    LineNumbers => settings.line_numbers,
                    FocusMode => settings.focus,
                    Typewriter => settings.typewriter,
                    WordCount => settings.word_count,
                    Checks => settings.checks,
                    Toolbar => settings.toolbar,
                    _ => settings.status_bar,
                };
                let to = if on { "false" } else { "true" };
                self.set(commands::name(command), to, cx);
            }
            FullScreen => self.full_screen(window, cx),
            Present => self.present(window, cx),
            GoTo => self.go_to(window, cx),
            Headings | Backlinks | Tags | Versions => {
                if let Some(view) = View::of(command) {
                    self.toggle_side(view, window, cx)
                }
            }
            NextHeading | PreviousHeading => {
                let editor = self.editor().clone();
                let forward = command == NextHeading;
                editor.update(cx, |editor, cx| editor.next_heading(forward, window, cx));
            }
            NextPicture => {
                let editor = self.editor().clone();
                let said = editor.update(cx, |editor, cx| editor.next_picture(window, cx));
                self.tell(said, cx);
            }
            Links => self.pick_link(window, cx),
            Bookmark => {
                let line = self.editor().read(cx).line_here(cx);
                let document = self.document(cx);
                document.update(cx, |document, cx| {
                    document.bookmark(line);
                    cx.notify();
                });
            }
            Bookmarks => self.pick_bookmark(window, cx),
            Back => self.back(false, window, cx),
            Forward => self.back(true, window, cx),
            Save | SaveAs => self
                .save(self.document(cx), command == SaveAs, window, cx)
                .detach(),
            Export => self.ask_export(window, cx),
            Print => self.print(cx),
            CopyFormatted | CopyText | CopyMarkdown => self.copy_as(command, cx),
            ExportPdf | ExportDocx | ExportOdt | ExportRtf | ExportEpub | ExportHtml
            | ExportPlain | ExportPng | ExportText => {
                if let Some(format) = Format::of(command) {
                    // A picture is most often of something in the page.
                    let chosen = !self.editor().read(cx).selection.is_empty();
                    let which = match format == Format::Png && chosen {
                        true => Which::Selection,
                        false => Which::Document,
                    };
                    self.export(format, which, window, cx);
                }
            }
            SaveAll => {
                for document in self.unsaved(&Leave::Annie, cx) {
                    self.save(document, false, window, cx).detach();
                }
            }
            Close => self.close(front, window, cx),
            CloseOthers => {
                let others = self.pane().tabs.iter().filter(|t| !t.pinned);
                let others = others.map(|t| t.editor.entity_id());
                let others = others.filter(|id| *id != front).collect();
                self.leave(Leave::Tabs(others), window, cx)
            }
            Reopen => self.reopen(window, cx),
            CloseWindow => self.leave(Leave::Window, window, cx),
            Quit => self.leave(Leave::Annie, window, cx),
            NextTab => self.show(pane, (at + 1) % count, window, cx),
            PreviousTab => self.show(pane, (at + count - 1) % count, window, cx),
            TabLeft => self.move_tab(front, pane, at.saturating_sub(1), window, cx),
            TabRight => self.move_tab(front, pane, (at + 2).min(count), window, cx),
            PinTab => self.pin(front, cx),
            SplitRight => self.split(true, window, cx),
            SplitDown => self.split(false, window, cx),
            NextPane => self.next_pane(1, window, cx),
            PreviousPane => self.next_pane(self.panes.len() - 1, window, cx),
            EvenPanes => {
                self.layout.even();
                cx.notify();
            }
            OnlyPane => self.only_pane(window, cx),
            Files => self.toggle_files(window, cx),
            ShowFile => {
                if !self.files_shown || self.search_shown {
                    self.toggle_files(window, cx);
                }
                self.show_file(cx);
            }
            Autosave => {
                let on = !cx.global::<settings::Settings>().autosave;
                self.tell(
                    if on {
                        say!("Autosave is on")
                    } else {
                        say!("Autosave is off")
                    },
                    cx,
                );
                self.set("autosave", if on { "true" } else { "false" }, cx);
            }
            ForgetSession => {
                windows::forget_session(cx);
                self.tell(say!("annie starts empty the next time"), cx);
            }
            Palette => self.palette(window, cx),
            Menu => self.main_menu(window, cx),
            Settings => self.show_settings(window, cx),
            SettingsFile => self.open_settings(window, cx),
            EditTheme => self.edit_theme(window, cx),
            Help => self.help(window, cx),
            Themes => self.pick_theme("theme", window, cx),
            LightTheme => self.pick_theme("light-theme", window, cx),
            DarkTheme => self.pick_theme("dark-theme", window, cx),
            ZoomIn => self.zoom(settings::zoom(cx) * 1.1, cx),
            ZoomOut => self.zoom(settings::zoom(cx) / 1.1, cx),
            ZoomReset => self.zoom(1., cx),
            UiLarger | UiSmaller | UiReset => {
                let now = cx.global::<settings::Settings>().interface_size;
                let to = match command {
                    UiLarger => now + 10.,
                    UiSmaller => now - 10.,
                    _ => 100.,
                };
                let (least, most) = settings::INTERFACE;
                let to = to.clamp(least, most).round();
                self.set("interface-size", &to.to_string(), cx);
                self.tell(say!("Menus and panels: {to}%", to), cx);
            }
            NextTheme => self.change_theme(1, cx),
            PreviousTheme => self.change_theme(-1, cx),
            // Asked for from a panel.
            Live | Preview | Source | Reading | NextMode | Fold | FoldAll | Statistics => {
                let editor = self.editor().clone();
                editor.update(cx, |editor, cx| editor.run(command, window, cx));
            }
            _ => cx.propagate(),
        }
    }

    // ---- what is drawn

    fn tab(&self, id: usize, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (text, muted, hover) = (theme.text, theme.muted, theme.hover);
        let accent = theme.accent;
        let pane = &self.panes[&id];
        let tab = &pane.tabs[index];
        let editor = tab.editor.entity_id();
        let document = tab.editor.read(cx).document.read(cx);
        let (name, dirty) = (document.name(), document.buffer.is_dirty());
        let active = index == pane.active;
        let bright = active && id == self.focused;
        let ghost = SharedString::from(name.clone());
        let icon = match (dirty, tab.pinned) {
            (true, _) => "icons/dot.svg",
            (_, true) => "icons/pin.svg",
            _ => "icons/close.svg",
        };
        let pinned = tab.pinned;
        div()
            .id(("tab", editor))
            .role(Role::Tab)
            .aria_label(match (dirty, pinned) {
                (true, _) => say!("{name}, not saved", name),
                (_, true) => say!("{name}, pinned", name),
                _ => name.clone(),
            })
            .aria_selected(active)
            .aria_position_in_set(index)
            .aria_size_of_set(pane.tabs.len())
            .group("tab")
            .occlude()
            .flex()
            .items_center()
            .gap(ui(4.))
            .h(ui(26.))
            .pl(ui(11.))
            .pr(ui(4.))
            .max_w(ui(190.))
            .min_w(ui(0.))
            .rounded(ui(7.))
            .text_size(ui(12.5))
            .text_color(if bright { text } else { muted })
            .when(active, |d| d.bg(hover))
            .when(!active, |d| d.hover(move |d| d.text_color(text)))
            .child(div().truncate().child(name))
            .child(
                div()
                    .id(("close", editor))
                    .role(Role::Button)
                    .aria_label(if pinned { say!("Unpin") } else { say!("Close") })
                    .flex_none()
                    .size(ui(18.))
                    .rounded(ui(5.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(move |d| d.bg(hover))
                    .child(
                        svg()
                            .path(icon)
                            .size(ui(12.5))
                            .text_color(match active || dirty || pinned {
                                true => muted,
                                false => muted.opacity(0.),
                            })
                            .group_hover("tab", move |s| s.text_color(muted)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        match pinned {
                            true => this.pin(editor, cx),
                            false => this.close(editor, window, cx),
                        }
                    })),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    let other = (id, index) != (this.focused, this.pane().active);
                    if let Some(here) = this.here(cx).filter(|_| other) {
                        this.leave_from(here);
                    }
                    this.show(id, index, window, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, window, cx| this.close(editor, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.tab_menu(editor, event.position, window, cx)
                }),
            )
            .on_drag(DraggedTab(editor), move |_, _, _, cx| {
                let name = ghost.clone();
                cx.new(|_| Ghost(name))
            })
            .drag_over::<DraggedTab>(move |d, _, _, _| d.bg(accent.opacity(0.18)))
            .on_drop(
                cx.listener(move |this, DraggedTab(tab): &DraggedTab, window, cx| {
                    cx.stop_propagation();
                    // To the left of this one from the right, and to its right from the left.
                    let after = this.find(*tab).is_some_and(|(p, at)| p == id && at < index);
                    this.move_tab(*tab, id, index + after as usize, window, cx);
                }),
            )
            .into_any_element()
    }

    fn tabs(&self, id: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let count = self.panes[&id].tabs.len();
        called(div().id(("tabs", id)), Role::TabList, say!("Tabs"))
            .flex()
            .min_w(ui(0.))
            .gap(ui(2.))
            .children((0..count).map(|i| self.tab(id, i, cx)))
    }

    /// Whether the tabs are at the top of the window. With several panes each has its own.
    fn tabs_above(&self) -> bool {
        self.panes.len() == 1 && self.pane().tabs.len() > 1
    }

    /// The file's name, and whether it is saved.
    fn title(&self, cx: &mut Context<Self>) -> AnyElement {
        let document = self.document(cx);
        let document = document.read(cx);
        let theme = cx.global::<Theme>();
        div()
            .flex()
            .items_center()
            .min_w(ui(0.))
            .gap(ui(2.))
            .text_size(ui(12.5))
            .text_color(theme.muted)
            .child(div().truncate().child(document.name()))
            .when(document.buffer.is_dirty(), |d| {
                d.child(
                    svg()
                        .path("icons/dot.svg")
                        .size(ui(12.5))
                        .text_color(theme.accent),
                )
            })
            .into_any_element()
    }

    fn compare(
        &mut self,
        of: &Entity<Document>,
        earlier: Option<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let compare = cx.new(|cx| Compare::new(of.clone(), earlier, cx));
        cx.subscribe_in(
            &compare,
            window,
            |this, _, _: &compare::Closed, window, cx| {
                this.compare = None;
                this.show_again(window, cx);
            },
        )
        .detach();
        window.focus(&compare.focus_handle(cx), cx);
        self.compare = Some(compare);
        cx.notify();
    }

    /// Asks which stays, when another program changed a file that has changes here too.
    fn conflict(&self, document: &Entity<Document>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (hover, line, accent) = (theme.hover, theme.line, theme.accent);
        let button = |label: &'static str, theirs: bool, cx: &mut Context<Self>| {
            let document = document.clone();
            div()
                .id(label)
                .role(Role::Button)
                .aria_label(label)
                .flex_none()
                .px(ui(10.))
                .py(ui(4.))
                .rounded(ui(6.))
                .cursor_pointer()
                .hover(move |d| d.bg(hover))
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(label)
                .on_click(cx.listener(move |_, _, _, cx| {
                    document.update(cx, |document, cx| document.choose(theirs, cx))
                }))
        };
        let name = document.read(cx).name();
        let said = say!("{name} was changed by another program, and here too.", name);
        let (this, both) = (cx.entity(), document.clone());
        let show =
            crate::controls::button(say!("Show what changed"), true, cx, move |window, cx| {
                this.update(cx, |this, cx| this.compare(&both, None, window, cx))
            });
        aloud(div().id("conflict"), said.clone())
            .flex_none()
            .px(ui(16.))
            .py(ui(6.))
            .flex()
            .items_center()
            .gap(ui(6.))
            .bg(accent.opacity(0.1))
            .border_b_1()
            .border_color(line)
            .text_size(ui(12.5))
            .child(div().flex_1().min_w_0().child(said))
            .child(show)
            .child(button(say!("Keep mine"), false, cx))
            .child(button(say!("Take theirs"), true, cx))
            .into_any_element()
    }

    fn node(&self, node: &Node, way: &[usize], cx: &mut Context<Self>) -> AnyElement {
        let (across, parts) = match node {
            Node::Pane(id) => return self.pane_view(*id, cx),
            Node::Split { across, parts } => (*across, parts),
        };
        let line = cx.global::<Theme>().line;
        let whole: f32 = parts.iter().map(|(share, _)| share).sum();
        let mut children = Vec::new();
        for (at, (share, part)) in parts.iter().enumerate() {
            if at > 0 {
                let sizing = Sizing::Split(way.to_owned(), at - 1);
                children.push(self.divider(across, sizing, line, cx));
            }
            let way = [way, &[at]].concat();
            let part = div()
                .flex_basis(relative(share / whole))
                .flex_grow(1.)
                .flex_shrink(1.)
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .child(self.node(part, &way, cx));
            children.push(part.into_any_element());
        }
        let (splits, way) = (self.splits.clone(), way.to_owned());
        div()
            .size_full()
            .relative()
            .flex()
            .when(!across, |d| d.flex_col())
            .child(
                canvas(
                    move |bounds, _, _| {
                        splits.borrow_mut().insert(way.clone(), bounds);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .children(children)
            .into_any_element()
    }

    /// A thin line, with more room around it to take hold of.
    fn divider(
        &self,
        across: bool,
        sizing: Sizing,
        line: gpui::Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let held = self.sizing.as_ref() == Some(&sizing);
        let accent = cx.global::<Theme>().accent;
        let grip = div()
            .id("grip")
            .absolute()
            .occlude()
            .map(|d| match across {
                true => d
                    .top_0()
                    .left(ui(-4.))
                    .w(ui(9.))
                    .h_full()
                    .cursor_col_resize(),
                false => d
                    .left_0()
                    .top(ui(-4.))
                    .h(ui(9.))
                    .w_full()
                    .cursor_row_resize(),
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.sizing = Some(sizing.clone());
                    cx.notify();
                }),
            );
        div()
            .relative()
            .flex_none()
            .map(|d| match across {
                true => d.w(px(1.)).h_full(),
                false => d.h(px(1.)).w_full(),
            })
            .bg(if held { accent } else { line })
            .child(gpui::deferred(grip))
            .into_any_element()
    }

    fn size_to(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.sizing = None;
            return cx.notify();
        }
        let splits = self.splits.borrow();
        match self.sizing.clone() {
            Some(which @ (Sizing::Files | Sizing::Outline)) => {
                let key = usize::MAX - (which == Sizing::Outline) as usize;
                let swapped = cx.global::<settings::Settings>().swap_panels;
                let at = splits.get(&vec![key]).copied().unwrap_or_default();
                let width = match (which == Sizing::Outline) != swapped {
                    true => at.right() - event.position.x,
                    false => event.position.x - at.left(),
                };
                let width = (width / theme::ui_scale()).clamp(px(140.), px(600.));
                match which {
                    Sizing::Files => self.files_width = width,
                    _ => self.outline_width = width,
                }
            }
            Some(Sizing::Split(way, at)) => {
                let Some(bounds) = splits.get(&way).copied() else {
                    return;
                };
                let across = way.iter().try_fold(&self.layout, |node, at| match node {
                    Node::Split { parts, .. } => parts.get(*at).map(|(_, n)| n),
                    Node::Pane(_) => None,
                });
                let across = matches!(across, Some(Node::Split { across: true, .. }));
                let Some(parts) = self.layout.at(&way).filter(|p| at + 1 < p.len()) else {
                    return;
                };
                let (from, whole) = match across {
                    true => (event.position.x - bounds.left(), bounds.size.width),
                    false => (event.position.y - bounds.top(), bounds.size.height),
                };
                let sum: f32 = parts.iter().map(|(s, _)| s).sum();
                let before: f32 = parts[..at].iter().map(|(s, _)| s).sum();
                let both = parts[at].0 + parts[at + 1].0;
                let least = (120. / f32::from(whole) * sum).min(both / 2.);
                let share = f32::from(from) / f32::from(whole) * sum - before;
                parts[at].0 = share.clamp(least, both - least);
                parts[at + 1].0 = both - parts[at].0;
            }
            None => return,
        }
        cx.notify();
    }

    fn pane_view(&self, id: usize, cx: &mut Context<Self>) -> AnyElement {
        let pane = &self.panes[&id];
        let Some(tab) = pane.tabs.get(pane.active) else {
            return div().into_any_element();
        };
        let document = tab.editor.read(cx).document.clone();
        let strip = (self.panes.len() > 1).then(|| {
            div()
                .flex_none()
                .h(ui(34.))
                .px(ui(8.))
                .flex()
                .items_center()
                .overflow_hidden()
                .child(self.tabs(id, cx))
                .on_drop(
                    cx.listener(move |this, DraggedTab(tab): &DraggedTab, window, cx| {
                        this.move_tab(*tab, id, usize::MAX / 2, window, cx)
                    }),
                )
        });
        let conflict = document.read(cx).theirs.is_some();
        div()
            .size_full()
            .flex()
            .flex_col()
            .children(strip)
            .when(conflict, |d| d.child(self.conflict(&document, cx)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(tab.editor.clone())
                    .when_some(
                        self.find.clone().filter(|_| id == self.focused),
                        |d, bar| {
                            let corner = div().absolute().top(ui(6.)).right(ui(18.)).left(ui(8.));
                            d.child(corner.flex().justify_end().child(bar))
                        },
                    ),
            )
            .into_any_element()
    }

    /// Opens and closes the panel at the left or at the right, from that end of the bar.
    fn panel_button(&self, left: bool, cx: &mut Context<Self>) -> AnyElement {
        let icon = if left {
            "icons/files.svg"
        } else {
            "icons/panel.svg"
        };
        let files = self.files_shown && !self.search_shown;
        match left != cx.global::<settings::Settings>().swap_panels {
            true => self.top_button("files", icon, files, Command::Files, cx),
            false => {
                let command = self.side_view(cx).command();
                self.top_button("headings", icon, self.outline_shown, command, cx)
            }
        }
    }

    fn top_button(
        &self,
        name: &'static str,
        icon: &'static str,
        lit: bool,
        command: Command,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (hover, text, muted) = (theme.hover, theme.text, theme.muted);
        let button = div()
            .id(name)
            .role(Role::Button)
            .aria_label(commands::info(command).title())
            .aria_expanded(lit)
            .group(name)
            .occlude()
            .size(ui(28.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(ui(6.))
            .hover(move |d| d.bg(hover))
            .child(
                svg()
                    .path(icon)
                    .size(ui(16.))
                    .text_color(if lit { text } else { muted })
                    .group_hover(name, move |s| s.text_color(text)),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.run(command, window, cx)));
        toolbar::tipped(button, command).into_any_element()
    }

    /// What is first in the window: the menu, and the panel under it.
    fn corner(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_none()
            .gap(ui(2.))
            .child(self.top_button("menu", "icons/menu.svg", false, Command::Menu, cx))
            .child(self.panel_button(true, cx))
            .into_any_element()
    }

    fn dialog(&self, dialog: &Dialog, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (accent, page, hover, line) = (theme.accent, theme.background, theme.hover, theme.line);
        let button =
            |label: &'static str, first: bool, save: Option<bool>, cx: &mut Context<Self>| {
                div()
                    .id(label)
                    .role(Role::Button)
                    .aria_label(label)
                    .px(ui(14.))
                    .py(ui(6.))
                    .rounded(ui(7.))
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
            .pt(ui(110.))
            .child(
                div()
                    .id("dialog")
                    .role(Role::AlertDialog)
                    .aria_label(dialog.title.clone())
                    .aria_description(dialog.detail.clone())
                    .aria_active_descendant()
                    .h_auto()
                    .w(ui(400.))
                    .self_start()
                    .p(ui(22.))
                    .flex()
                    .flex_col()
                    .gap(ui(8.))
                    .rounded(ui(12.))
                    .bg(theme.panel)
                    .border_1()
                    .border_color(line)
                    .shadow_lg()
                    .child(
                        div()
                            .text_size(ui(15.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(dialog.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(ui(12.5))
                            .line_height(ui(20.))
                            .text_color(theme.muted)
                            .child(dialog.detail.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(ui(6.))
                            .mt(ui(12.))
                            .text_size(ui(12.5))
                            .child(button(say!("Cancel"), false, None, cx))
                            .map(|d| match dialog.leave {
                                Leave::Begin(_) => {
                                    d.child(button(say!("Begin it"), true, Some(false), cx))
                                }
                                _ => d
                                    .child(button(say!("Don't save"), false, Some(false), cx))
                                    .child(button(say!("Save"), true, Some(true), cx)),
                            }),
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
            .bottom(ui(22.))
            .w_full()
            .px(ui(40.))
            .flex()
            .justify_center()
            .child(
                aloud(div().id("notice"), text.clone())
                    .px(ui(14.))
                    .py(ui(8.))
                    .rounded(ui(9.))
                    .bg(theme.panel)
                    .border_1()
                    .border_color(theme.line)
                    .shadow_md()
                    .text_size(ui(12.5))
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

/// A path, from the home folder if it is in there.
pub fn short_path(path: &Path) -> String {
    let home = std::env::home_dir();
    match home.and_then(|home| path.strip_prefix(home).ok().map(Path::to_owned)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => Path::new("~").join(rest).display().to_string(),
        None => path.display().to_string(),
    }
}

/// The end of a path that is long, from a folder's name on.
pub fn brief(path: &str) -> String {
    const MOST: usize = 30;
    let from = path.char_indices().rev().nth(MOST).map_or(0, |(i, _)| i);
    if from == 0 {
        return path.to_owned();
    }
    let end = &path[from..];
    let folder = end.find(std::path::is_separator).unwrap_or(0);
    format!("…{}", &end[folder..])
}

impl Focusable for Workspace {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor().focus_handle(cx)
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if window.is_window_active() {
            let home = self.folder(cx);
            if cx.default_global::<files::Home>().0 != home {
                cx.set_global(files::Home(home));
            }
        }
        let line = cx.global::<Theme>().line;
        let layout = self.layout.clone();
        let panel = |key: usize, width: Pixels, view: gpui::AnyView| {
            let splits = self.splits.clone();
            let place = canvas(
                move |bounds, _, _| {
                    splits.borrow_mut().insert(vec![key], bounds);
                },
                |_, _, _, _| {},
            );
            div()
                .relative()
                .w(width * theme::ui_scale())
                .h_full()
                .flex_none()
                .child(place.absolute().size_full())
                .child(view)
                .into_any_element()
        };
        let files = self.files.as_ref().filter(|_| self.files_shown);
        let search = self.search.as_ref().filter(|_| self.search_shown);
        let files = search
            .map(|s| gpui::AnyView::from(s.clone()))
            .or(files.map(|f| f.clone().into()));
        // What was found needs more room than names do.
        let width = match self.search_shown {
            true => self.files_width.max(px(290.)),
            false => self.files_width,
        };
        let files = files.map(|f| panel(usize::MAX, width, f));
        let outline = self.side.as_ref().filter(|_| self.outline_shown);
        let outline = outline.map(|o| panel(usize::MAX - 1, self.outline_width, o.clone().into()));
        let mut sides = [(files, Sizing::Files), (outline, Sizing::Outline)];
        if cx.global::<settings::Settings>().swap_panels {
            sides.reverse();
        }
        let [left, right] = sides;
        // Panels are as wide as they are drawn, in what the bars are measured by.
        let taken = match &left {
            (None, _) => px(0.),
            (_, Sizing::Files) => width,
            _ => self.outline_width,
        };
        let bars = self.bars(left.0.is_none(), taken, window, cx);
        // What lies over the page leaves the first bar free, to move and close the window by.
        let under = ui(if bars.is_empty() { 0. } else { shell::BAR });
        let mut whole = div().size_full().flex();
        if let (Some(panel), sizing) = left {
            let top = (!bars.is_empty()).then(|| {
                let top = shell::bar("corner").px(ui(8.));
                top.child(self.corner(cx))
            });
            let side = div().h_full().flex_none().flex().flex_col();
            let side = side.children(top);
            whole = whole
                .child(side.child(div().flex_1().min_h_0().child(panel)))
                .child(self.divider(true, sizing, line, cx));
        }
        let mut row = div().size_full().flex();
        row = row.child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(self.node(&layout, &[], cx)),
        );
        if let (Some(panel), sizing) = right {
            row = row.child(self.divider(true, sizing, line, cx)).child(panel);
        }
        if let Some(colors) = &self.colors {
            let colors = div().w(ui(286.)).h_full().flex_none().child(colors.clone());
            row = row
                .child(div().w(px(1.)).h_full().flex_none().bg(line))
                .child(colors);
        }
        let bar = cx.global::<settings::Settings>().status_bar && self.bare.is_none();
        let bar = bar.then(|| self.status_bar(cx));
        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .children(bars)
            .children(self.news(cx).filter(|_| self.bare.is_none()))
            .child(div().flex_1().min_h_0().w_full().child(row))
            .children(bar);
        let over = div()
            .absolute()
            .top(under)
            .bottom_0()
            .left_0()
            .right_0()
            .children(self.preferences.clone())
            .when_some(self.picker.as_ref(), |d, (picker, what)| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .px(ui(24.))
                        .pt(ui(30.))
                        .flex()
                        .items_start()
                        .map(|d| match what {
                            Pick::Theme(..) | Pick::Font(..) => d.justify_end(),
                            _ => d.justify_center(),
                        })
                        .child(picker.clone())
                        .with_animation(
                            "picker",
                            Animation::new(Duration::from_millis(110))
                                .with_easing(ease_out_quint()),
                            |d, t| d.opacity(t),
                        ),
                )
            })
            .when_some(self.notice.as_ref().map(|n| n.0.clone()), |d, text| {
                d.child(self.notice(text, cx))
            })
            .when_some(self.dialog.as_ref(), |d, dialog| {
                d.child(self.dialog(dialog, cx))
            })
            .children(self.exporter.clone())
            .children(self.compare.clone())
            .children(self.peek.clone())
            .children(self.menu.clone())
            .children(self.viewer.clone())
            .children(self.slides.as_ref().map(|s| s.0.clone()));
        let page = div()
            .size_full()
            .relative()
            .id("annie")
            .role(Role::Group)
            .aria_label("annie")
            .track_focus(&self.focus)
            .child(whole.child(main))
            .child(over)
            .into_any_element();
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
            .on_mouse_down(
                MouseButton::Navigate(gpui::NavigationDirection::Back),
                cx.listener(|this, _, window, cx| this.back(false, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(gpui::NavigationDirection::Forward),
                cx.listener(|this, _, window, cx| this.back(true, window, cx)),
            )
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                for path in paths.paths() {
                    this.open(path.clone(), window, cx);
                }
            }))
            .when(self.sizing.is_some(), |d| {
                let this = cx.entity();
                // Heard from the window itself, wherever the pointer goes.
                let follow = move |_, _, window: &mut Window, _: &mut App| {
                    let (moved, released) = (this.clone(), this.clone());
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase.capture() {
                            moved.update(cx, |this, cx| this.size_to(event, cx));
                        }
                    });
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                        if phase.capture() {
                            released.update(cx, |this, cx| {
                                this.sizing = None;
                                cx.notify();
                            });
                        }
                    });
                };
                d.child(canvas(|_, _, _| (), follow).absolute())
            })
            .child(shell::shell(
                self.bare.is_some() || self.slides.is_some(),
                page,
                window,
                cx,
            ))
    }
}
