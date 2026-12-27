//! The Files panel: a folder's tree, and what can be done to the files in it. Nothing here
//! ever writes over a file, and what is deleted goes to the trash.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Duration;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, ClipboardItem, Context, Entity, EventEmitter, FocusHandle,
    Focusable, MouseButton, MouseDownEvent, NavigationDirection, Pixels, Point, Role,
    ScrollStrategy, SharedString, Task, UniformListScrollHandle, Window, canvas, div, point,
    prelude::*, svg, uniform_list,
};

use crate::commands::{Command, Run};
use crate::field::{Changed, Field};
use crate::lang::say;
use crate::menu::{Items, item, ticked};
use crate::settings::Settings;
use crate::state;
use crate::sys;
use crate::theme::{Theme, ui};
use crate::workspace::{brief, says, short_path, tipped};

mod look;

pub use look::{Look, Order};
use look::{MOST_SEEN, Row, is_document, list, seek};

pub enum Event {
    Open(PathBuf),
    OpenBeside(PathBuf),
    /// Files that are open may be among what moved.
    Moved(PathBuf, PathBuf),
    Tell(String),
    Menu(Point<Pixels>, Items),
    /// Another folder shows.
    Went,
    /// The file in front is to be shown.
    Find,
    Set(&'static str, &'static str),
    /// Back to the document.
    Leave,
}

impl EventEmitter<Event> for Files {}

/// A name being typed.
struct Naming {
    what: What,
    /// The file that gets it, or the folder that the new one goes into.
    at: PathBuf,
    field: Entity<Field>,
}

#[derive(Clone, Copy, PartialEq)]
enum What {
    File,
    Folder,
    Rename,
}

/// What is dragged from one folder to another.
struct Dragged(PathBuf);

pub struct Files {
    pub folder: PathBuf,
    /// The folders that showed before this one, and those gone back from.
    before: Vec<PathBuf>,
    after: Vec<PathBuf>,
    open: BTreeSet<PathBuf>,
    rows: Vec<Row>,
    look: Look,
    /// What names are to have in them, if not everything is to show.
    filter: Entity<Field>,
    /// Counts what is asked of the disk. What comes for an earlier turn isn't wanted.
    turn: Arc<AtomicUsize>,
    reading: Task<()>,
    /// The rows are of this folder, and why there are none if it can't be read.
    read: Option<Result<(), String>>,
    /// The chosen one is to be scrolled to once it is there.
    awaited: bool,
    chosen: Option<PathBuf>,
    naming: Option<Naming>,
    /// What was cut or copied, and whether it was cut.
    taken: Option<(PathBuf, bool)>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    /// Where the menus of the folder and of the view open.
    under_name: Rc<Cell<Bounds<Pixels>>>,
    under_more: Rc<Cell<Bounds<Pixels>>>,
    _watch: Task<()>,
}

const ROW: f32 = 26.;

/// The files under a folder that annie can show, but no more than some. What is hidden, or
/// made by programs for themselves, is left out.
pub fn under(folder: &Path, most: usize) -> Vec<PathBuf> {
    walk(folder, most, is_text)
}

/// The files that a document can link to or show.
pub fn linkable(folder: &Path, most: usize) -> Vec<PathBuf> {
    walk(folder, most, |path| is_text(path) || is_picture(path))
}

/// The file that a link leads to: from the folder the document is in, or for a name alone,
/// a note of that name anywhere in `home`.
pub fn lead(link: &str, folder: &Path, home: &Path) -> Option<PathBuf> {
    let name = crate::file::from_link(link);
    let path = folder.join(&name);
    let note = path.with_added_extension("md");
    let beside = [path, note].into_iter().find(|p| p.is_file());
    // From within an embedded note, links come with their folder.
    let name = match Path::new(&name).is_absolute() {
        true => Path::new(&name).file_name()?.to_string_lossy().into_owned(),
        false => name,
    };
    let name = name.to_lowercase();
    beside.or_else(|| {
        let is = |p: &PathBuf| {
            let named = |n: Option<&std::ffi::OsStr>| {
                n.is_some_and(|n| n.to_string_lossy().to_lowercase() == name)
            };
            named(p.file_stem()) || named(p.file_name())
        };
        let alone = !name.is_empty() && !name.contains(['/', '\\']);
        let files = alone.then(|| under(home, 20_000));
        files.into_iter().flatten().find(is)
    })
}

/// A path without `.` and `..` in it.
pub fn flat(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    out
}

/// The way from a folder to a file, as links have it.
pub fn between(folder: &Path, file: &Path) -> String {
    let (folder, file) = (flat(folder), flat(file));
    let same = folder.components().zip(file.components());
    let same = same.take_while(|(a, b)| a == b).count();
    if same == 0 {
        return file.to_string_lossy().replace('\\', "/");
    }
    let mut out: Vec<String> = vec!["..".into(); folder.components().count() - same];
    let rest = file.components().skip(same);
    out.extend(rest.map(|p| p.as_os_str().to_string_lossy().into_owned()));
    out.join("/")
}

/// The folder that notes are looked up in by name alone: that of the window in front.
#[derive(Default)]
pub struct Home(pub PathBuf);

impl gpui::Global for Home {}

pub fn is_picture(path: &Path) -> bool {
    let kind = path.extension().and_then(|e| e.to_str());
    let kind = kind.unwrap_or_default().to_lowercase();
    ["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp"].contains(&&*kind)
}

fn walk(folder: &Path, most: usize, takes: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = std::collections::VecDeque::from([folder.to_owned()]);
    let mut seen = 0;
    while let Some(folder) = folders.pop_front() {
        let mut inside: Vec<_> = fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .collect();
        seen += inside.len();
        if seen > MOST_SEEN {
            return found;
        }
        inside.sort_by_cached_key(|entry| natural(&entry.file_name().to_string_lossy()));
        for entry in inside {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            // A link to a folder could lead around in a circle.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if name.starts_with('.') || kind.is_dir() && LEFT_OUT.contains(&&*name) {
                continue;
            }
            if kind.is_dir() {
                folders.push_back(entry.path());
            } else if takes(&entry.path()) {
                found.push(entry.path());
                if found.len() == most {
                    return found;
                }
            }
        }
    }
    found
}

const LEFT_OUT: &[&str] = &["node_modules", "target", "__pycache__"];

pub fn is_text(path: &Path) -> bool {
    let kind = path.extension().and_then(|e| e.to_str());
    let kind = kind.unwrap_or_default().to_lowercase();
    [
        "md", "markdown", "mdown", "mkd", "mkdn", "mdx", "txt", "text", "log", "csv",
    ]
    .contains(&&*kind)
        || crate::code::is_known(&kind)
}

/// For an order where 10 comes after 9, and case makes no difference.
pub fn natural(name: &str) -> Vec<(u64, String)> {
    let mut parts = vec![(0u64, String::new())];
    for c in name.to_lowercase().chars() {
        let last = parts.last_mut().expect("there is one from the start");
        match c.to_digit(10) {
            Some(digit) if last.1.is_empty() => {
                last.0 = last.0.saturating_mul(10).saturating_add(digit as u64)
            }
            Some(digit) => parts.push((digit as u64, String::new())),
            None => last.1.push(c),
        }
    }
    parts
}

/// A name in a folder that nothing has yet: `notes.md`, `notes 2.md`, and so on.
pub fn free(folder: &Path, name: &str) -> PathBuf {
    let (stem, end) = match name.rfind('.').filter(|i| *i > 0) {
        Some(dot) => name.split_at(dot),
        None => (name, ""),
    };
    let numbered = (2..).map(|n| folder.join(format!("{stem} {n}{end}")));
    std::iter::once(folder.join(name))
        .chain(numbered)
        .find(|path| fs::symlink_metadata(path).is_err())
        .expect("some number is free")
}

/// Copies a file, or a folder with all that is in it.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    // All of it is found before any of it is made, for a folder that goes into itself.
    let mut parts = vec![PathBuf::new()];
    let mut at = 0;
    while let Some(part) = parts.get(at).cloned() {
        at += 1;
        let path = from.join(&part);
        if at == 1 || !path.is_symlink() {
            for entry in fs::read_dir(&path).into_iter().flatten() {
                parts.push(part.join(entry?.file_name()));
            }
        }
    }
    for part in parts {
        let (from, to) = match part.as_os_str().is_empty() {
            true => (from.to_owned(), to.to_owned()),
            false => (from.join(&part), to.join(&part)),
        };
        if !from.is_dir() {
            let mut source = fs::File::open(&from)?;
            let mut target = fs::File::create_new(&to)?;
            io::copy(&mut source, &mut target)?;
            target.set_permissions(source.metadata()?.permissions())?;
        } else {
            fs::create_dir(&to)?;
        }
    }
    Ok(())
}

impl Files {
    pub fn new(folder: PathBuf, cx: &mut Context<Self>) -> Self {
        // It looks again and again, which costs next to nothing for the few folders that
        // are open, and works on every kind of disk.
        let watch = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(1500))
                    .await;
                let Ok(look) = this.update(cx, |this: &mut Files, cx| this.again(cx)) else {
                    return;
                };
                look.await;
            }
        });
        let filter = cx.new(|cx| Field::new("", say!("Filter"), 12.5, cx));
        cx.subscribe(&filter, |this, _, _: &Changed, cx| this.filtered(cx))
            .detach();
        cx.observe_global::<Settings>(|this, cx| {
            let look = cx.global::<Settings>().files;
            if this.look != look {
                this.look = look;
                this.refresh(cx);
            }
        })
        .detach();
        let mut files = Files {
            folder,
            before: Vec::new(),
            after: Vec::new(),
            open: BTreeSet::new(),
            rows: Vec::new(),
            look: cx.global::<Settings>().files,
            filter,
            turn: Arc::default(),
            reading: Task::ready(()),
            read: None,
            awaited: false,
            chosen: None,
            naming: None,
            taken: None,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            under_name: Rc::default(),
            under_more: Rc::default(),
            _watch: watch,
        };
        files.refresh(cx);
        files
    }

    /// Reads what shows, if it is still the same that is to show.
    fn read(&self, cx: &mut Context<Self>) -> Task<()> {
        let (folder, open, look) = (self.folder.clone(), self.open.clone(), self.look);
        let words = self.filter.read(cx).text().trim().to_owned();
        let (turn, now) = (self.turn.load(Relaxed), self.turn.clone());
        let read = cx.background_executor().spawn(async move {
            let mut rows = Vec::new();
            let read = match words.is_empty() {
                true => list(&folder, &open, look, 0, &mut rows),
                false => {
                    rows = seek(&folder, &words, look, turn, &now);
                    Ok(())
                }
            };
            (rows, read.map_err(|e| e.to_string()), !words.is_empty())
        });
        cx.spawn(async move |this, cx| {
            let (rows, read, sought) = read.await;
            let _ = this.update(cx, |this, cx| {
                let read = Some(read);
                let same = this.rows == rows && this.read == read;
                if this.turn.load(Relaxed) != turn || same && !this.awaited {
                    return;
                }
                (this.rows, this.read) = (rows, read);
                if sought {
                    this.chosen = this.rows.first().map(|r| r.path.clone());
                    this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                }
                if std::mem::take(&mut this.awaited)
                    && let Some(at) = this.at(this.chosen.as_deref())
                {
                    this.scroll.scroll_to_item(at, ScrollStrategy::Center);
                }
                cx.notify();
            });
        })
    }

    /// Looks whether anything changed on the disk. Not for what a filter finds: that can
    /// take a while.
    fn again(&mut self, cx: &mut Context<Self>) -> Task<()> {
        match self.filtering(cx) || self.read.is_none() {
            true => Task::ready(()),
            false => self.read(cx),
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.turn.fetch_add(1, Relaxed);
        self.reading = self.read(cx);
        cx.notify();
    }

    fn at(&self, path: Option<&Path>) -> Option<usize> {
        self.rows.iter().position(|r| Some(&*r.path) == path)
    }

    // ---- from folder to folder

    /// Shows another folder. Back leads to the one before.
    pub fn enter(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        if folder != self.folder {
            self.before.push(self.folder.clone());
            self.after.clear();
        }
        self.turn_to(folder, cx);
    }

    fn turn_to(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let from = std::mem::replace(&mut self.folder, folder);
        if from != self.folder {
            self.rows.clear();
            self.read = None;
            cx.emit(Event::Went);
        }
        self.naming = None;
        // Coming from below, that is where one was.
        let below = from.strip_prefix(&self.folder).ok();
        let below = below.and_then(|rest| rest.components().next());
        if let Some(first) = below {
            self.choose(self.folder.join(first), cx);
        }
        self.filter.update(cx, |f, cx| f.set(String::new(), cx));
        self.refresh(cx);
    }

    fn back(&mut self, forward: bool, cx: &mut Context<Self>) {
        let (from, to) = match forward {
            true => (&mut self.after, &mut self.before),
            false => (&mut self.before, &mut self.after),
        };
        if let Some(folder) = from.pop() {
            to.push(self.folder.clone());
            self.turn_to(folder, cx);
        }
    }

    fn up(&mut self, cx: &mut Context<Self>) {
        if let Some(above) = self.folder.parent() {
            self.enter(above.to_owned(), cx);
        }
    }

    /// Shows a file or a folder in the tree, wherever it is.
    pub fn reveal(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.filter.update(cx, |f, cx| f.set(String::new(), cx));
        if !path.starts_with(&self.folder)
            && let Some(above) = path.parent()
        {
            self.enter(above.to_owned(), cx);
        }
        self.chosen = None;
        self.show(path, cx);
    }

    fn filtering(&self, cx: &App) -> bool {
        !self.filter.read(cx).text().trim().is_empty()
    }

    fn filtered(&mut self, cx: &mut Context<Self>) {
        self.refresh(cx);
        // What was found last is shown where it is.
        if !self.filtering(cx)
            && let Some(path) = self.chosen.take()
        {
            self.show(&path, cx);
        }
    }

    /// The folder's own menu: where one can go from here.
    fn places(&mut self, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let place = |path: PathBuf| {
            let name = path.file_name();
            let label = match name {
                Some(name) => name.to_string_lossy().into_owned(),
                None => short_path(&path),
            };
            let above = path.parent().filter(|_| name.is_some()).map(short_path);
            let this = this.clone();
            let mut item = item(label, move |_, cx| {
                let _ = this.update(cx, |this, cx| this.enter(path.clone(), cx));
            })?;
            item.keys = brief(&above.unwrap_or_default()).into();
            Some(item)
        };
        let mut items: Items = Vec::new();
        let above = self.folder.ancestors().skip(1).take(6);
        items.extend(above.map(|p| place(p.to_owned())));
        items.push(None);
        let disks = std::env::home_dir().into_iter().chain(sys::drives());
        let disks = disks.filter(|p| !self.folder.starts_with(p));
        items.extend(disks.map(&place));
        items.push(None);
        let recent = state::recent_folders().into_iter();
        let recent = recent.filter(|p| *p != self.folder).take(8);
        items.extend(recent.map(&place));
        items.push(None);
        items.push(item(say!("Open folder…"), |window, cx| {
            window.dispatch_action(Box::new(Run(Command::OpenFolder)), cx);
        }));
        items.dedup_by(|a, b| a.is_none() && b.is_none());
        if items.first().is_some_and(Option::is_none) {
            items.remove(0);
        }
        cx.emit(Event::Menu(under_it(&self.under_name), items));
    }

    /// How the panel shows what it does.
    fn view(&mut self, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let act = |label: &'static str, act: fn(&mut Files, &mut Context<Files>)| {
            let this = this.clone();
            item(label, move |_, cx| {
                let _ = this.update(cx, act);
            })
        };
        let set = |label: &'static str, key: &'static str, value: &'static str, on: bool| {
            let this = this.clone();
            ticked(on, label, move |_, cx| {
                let _ = this.update(cx, |_, cx| cx.emit(Event::Set(key, value)));
            })
        };
        let look = self.look;
        let order = |label, value, order| set(label, "files-order", value, look.order == order);
        let yes = |on: bool| if on { "false" } else { "true" };
        let items = vec![
            act(say!("Show the open file"), |_, cx| cx.emit(Event::Find)),
            act(say!("Fold every folder"), |this, cx| {
                this.open.clear();
                this.refresh(cx);
            }),
            None,
            order(say!("Sort by name"), "name", Order::Name),
            order(say!("Last changed first"), "changed", Order::Changed),
            order(say!("Sort by kind"), "kind", Order::Kind),
            None,
            set(
                say!("Only documents"),
                "files-documents",
                yes(look.documents),
                look.documents,
            ),
            set(
                say!("Hidden files too"),
                "files-hidden",
                yes(look.hidden),
                look.hidden,
            ),
        ];
        cx.emit(Event::Menu(under_it(&self.under_more), items));
    }

    /// Opens the folders down to a file, and shows it.
    pub fn show(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.chosen.as_deref() == Some(path) || !path.starts_with(&self.folder) {
            return;
        }
        if self.filtering(cx) {
            // What was found stays as it is, and this may be a part of it.
            self.chosen = Some(path.to_owned());
            return cx.notify();
        }
        let above = path.ancestors().skip(1);
        let above = above.take_while(|p| *p != self.folder);
        let count = self.open.len();
        self.open.extend(above.map(Path::to_owned));
        if self.open.len() != count {
            self.refresh(cx);
        }
        self.choose(path.to_owned(), cx);
    }

    fn choose(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let at = self.at(Some(&path));
        self.awaited = at.is_none();
        if let Some(at) = at {
            self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        }
        self.chosen = Some(path);
        cx.notify();
    }

    fn tell(&self, error: impl Into<String>, cx: &mut Context<Self>) {
        cx.emit(Event::Tell(error.into()));
    }

    fn toggle(&mut self, path: &Path, cx: &mut Context<Self>) {
        if !self.open.remove(path) {
            self.open.insert(path.to_owned());
        }
        self.refresh(cx);
    }

    /// What a click does to a folder. One that was found is shown where it is.
    fn unfold(&mut self, path: &Path, cx: &mut Context<Self>) {
        match self.filtering(cx) {
            true => {
                self.open.insert(path.to_owned());
                self.reveal(path, cx)
            }
            false => self.toggle(path, cx),
        }
    }

    /// The folder that something new goes into: the chosen one, or the one it is in.
    fn target(&self) -> PathBuf {
        match &self.chosen {
            Some(path) if path.is_dir() => path.clone(),
            Some(path) if path.starts_with(&self.folder) => {
                path.parent().unwrap_or(&self.folder).to_owned()
            }
            _ => self.folder.clone(),
        }
    }

    fn name_new(&mut self, what: What, at: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let (text, hint) = match what {
            What::File => ("", say!("New file")),
            What::Folder => ("", say!("New folder")),
            What::Rename => (at.file_name().and_then(|n| n.to_str()).unwrap_or(""), ""),
        };
        if what != What::Rename && at != self.folder && !self.open.contains(&at) {
            self.toggle(&at, cx);
        }
        if what != What::Rename {
            self.filter.update(cx, |f, cx| f.set(String::new(), cx));
        }
        let folder = at.is_dir();
        let field = cx.new(|cx| {
            let mut field = Field::new(text, hint, 12.5, cx);
            // Its ending mostly stays.
            if let Some(dot) = text.rfind('.').filter(|i| *i > 0 && !folder) {
                field.select(0..dot);
            }
            field
        });
        let focus = field.focus_handle(cx);
        window.focus(&focus, cx);
        cx.on_focus_out(&focus, window, |this, _, _, cx| {
            this.naming = None;
            cx.notify();
        })
        .detach();
        self.naming = Some(Naming { what, at, field });
        cx.notify();
    }

    fn named(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(naming) = self.naming.take() else {
            return;
        };
        window.focus(&self.focus, cx);
        cx.notify();
        let mut name = naming.field.read(cx).text().trim().to_owned();
        if name.is_empty() {
            return;
        }
        if name.contains(['/', '\\']) || name == "." || name == ".." {
            return self.tell(say!("{name} can't be the name of a file", name), cx);
        }
        if naming.what == What::File && !name.contains('.') {
            name.push_str(".md");
        }
        let to = match naming.what {
            What::Rename => naming.at.with_file_name(&name),
            _ => naming.at.join(&name),
        };
        let done = match naming.what {
            What::File => fs::File::create_new(&to).map(|_| ()),
            What::Folder => fs::create_dir(&to),
            What::Rename => return self.go(&naming.at, &to, cx),
        };
        match done {
            Ok(()) => {
                self.refresh(cx);
                self.choose(to.clone(), cx);
                if naming.what == What::File {
                    cx.emit(Event::Open(to));
                }
            }
            Err(error) => self.failed(&to, error, cx),
        }
    }

    fn failed(&self, to: &Path, error: io::Error, cx: &mut Context<Self>) {
        let name = to.file_name().unwrap_or_default().to_string_lossy();
        let why = match error.kind() {
            io::ErrorKind::AlreadyExists => say!("There is a {name} here already", name),
            _ => say!("{name} can't be made: {error}", name, error),
        };
        self.tell(why, cx);
    }

    /// Moves a file or a folder, or gives it another name.
    fn go(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        if from == to {
            return;
        }
        if to.starts_with(from) {
            return self.tell(say!("A folder can't go into itself"), cx);
        }
        // Changing only the case of a name finds the file itself.
        let lower = |p: &Path| p.to_string_lossy().to_lowercase();
        let taken = fs::symlink_metadata(to).is_ok()
            && !(lower(from) == lower(to)
                && fs::canonicalize(from).ok() == fs::canonicalize(to).ok());
        let moved = match taken {
            true => Err(io::ErrorKind::AlreadyExists.into()),
            false => fs::rename(from, to),
        };
        if let Err(error) = moved {
            return self.failed(to, error, cx);
        }
        let open = std::mem::take(&mut self.open);
        self.open = open
            .into_iter()
            .map(|p| match p.strip_prefix(from) {
                Ok(rest) => to.join(rest),
                Err(_) => p,
            })
            .collect();
        cx.emit(Event::Moved(from.to_owned(), to.to_owned()));
        self.refresh(cx);
        self.choose(to.to_owned(), cx);
    }

    fn put(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let Some((from, cut)) = self.taken.clone() else {
            return;
        };
        let name = from.file_name().unwrap_or_default().to_owned();
        if cut {
            self.taken = None;
            return self.go(&from, &folder.join(name), cx);
        }
        let to = free(&folder, &name.to_string_lossy());
        let target = to.clone();
        let work = cx
            .background_executor()
            .spawn(async move { copy(&from, &target) });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |this, cx| {
                this.refresh(cx);
                match done {
                    Ok(()) => this.choose(to, cx),
                    Err(error) => this.failed(&to, error, cx),
                }
            });
        })
        .detach();
    }

    fn trash(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let at = self.at(Some(&path));
        let next = at.and_then(|at| {
            let mut after = self.rows[at..].iter();
            let after = after.find(|r| !r.path.starts_with(&path));
            after.or_else(|| self.rows[..at].last())
        });
        let next = next.map(|row| row.path.clone());
        match sys::trash(&path) {
            Ok(()) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.tell(say!("{name} is in the trash", name), cx);
                self.refresh(cx);
                self.chosen = next;
            }
            Err(error) => self.tell(error, cx),
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let to = match self.at(self.chosen.as_deref()) {
            Some(at) => at.saturating_add_signed(by),
            None => 0,
        };
        if let Some(row) = self.rows.get(to.min(self.rows.len().saturating_sub(1))) {
            self.choose(row.path.clone(), cx);
        }
    }

    fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        use Command::*;
        if self.naming.is_some() {
            return match command {
                Newline => self.named(window, cx),
                _ => cx.propagate(),
            };
        }
        let chosen = self.chosen.clone().filter(|p| p != &self.folder);
        if self.filter.focus_handle(cx).is_focused(window)
            && !matches!(
                command,
                Up | Down | PageUp | PageDown | Newline | Back | Forward
            )
        {
            return cx.propagate();
        }
        match (command, chosen) {
            (Back, _) => self.back(false, cx),
            (Forward, _) => self.back(true, cx),
            (Backspace | PreviousHeading, _) => self.up(cx),
            (Find, _) => window.focus(&self.filter.focus_handle(cx), cx),
            (Up, _) => self.step(-1, cx),
            (Down, _) => self.step(1, cx),
            (PageUp, _) => self.step(-15, cx),
            (PageDown, _) => self.step(15, cx),
            (Top | LineStart, _) => self.step(isize::MIN / 2, cx),
            (Bottom | LineEnd, _) => self.step(isize::MAX / 2, cx),
            (Newline, Some(path)) if path.is_dir() => {
                window.focus(&self.focus, cx);
                self.unfold(&path, cx)
            }
            (Newline, Some(path)) => cx.emit(Event::Open(path)),
            (Right, Some(path)) if path.is_dir() => match self.open.contains(&path) {
                true => self.step(1, cx),
                false => self.toggle(&path, cx),
            },
            (Left, Some(path)) => match self.open.contains(&path) {
                true => self.toggle(&path, cx),
                false => {
                    let above = path.parent().filter(|p| *p != self.folder);
                    if let Some(above) = above {
                        self.choose(above.to_owned(), cx);
                    }
                }
            },
            (Rename, Some(path)) => self.name_new(What::Rename, path, window, cx),
            (Delete, Some(path)) => self.trash(path, cx),
            (Copy | Cut, Some(path)) => {
                self.taken = Some((path, command == Cut));
                cx.notify();
            }
            // A copy goes beside what was copied, not into it.
            (Paste, Some(path)) if self.taken.as_ref().is_some_and(|(p, _)| *p == path) => {
                self.put(path.parent().unwrap_or(&self.folder).to_owned(), cx)
            }
            (Paste, _) => self.put(self.target(), cx),
            _ => cx.propagate(),
        }
    }

    fn menu(&mut self, at: Point<Pixels>, path: PathBuf, cx: &mut Context<Self>) {
        let root = path == self.folder;
        let folder = match path.is_dir() {
            true => path.clone(),
            false => path.parent().unwrap_or(&self.folder).to_owned(),
        };
        let this = cx.weak_entity();
        let act =
            |label: &'static str,
             act: Box<dyn Fn(&mut Files, &mut Window, &mut Context<Files>)>| {
                let this = this.clone();
                item(label, move |window, cx| {
                    let _ = this.update(cx, |this, cx| act(this, window, cx));
                })
            };
        let mut items: Items = Vec::new();
        if !path.is_dir() {
            let (open, beside) = (path.clone(), path.clone());
            items.extend([
                act(
                    say!("Open"),
                    Box::new(move |_, _, cx| cx.emit(Event::Open(open.clone()))),
                ),
                act(
                    say!("Open beside"),
                    Box::new(move |_, _, cx| cx.emit(Event::OpenBeside(beside.clone()))),
                ),
                None,
            ]);
        }
        if path.is_dir() && !root {
            let into = path.clone();
            items.push(act(
                say!("Go into this folder"),
                Box::new(move |this, _, cx| this.go_into(&into, cx)),
            ));
            items.push(None);
        }
        if self.filtering(cx) {
            let found = path.clone();
            items.push(act(
                say!("Show in its folder"),
                Box::new(move |this, w, cx| {
                    w.focus(&this.focus, cx);
                    this.reveal(&found, cx)
                }),
            ));
            items.push(None);
        }
        let (file, new, put) = (folder.clone(), folder.clone(), folder);
        items.push(act(
            say!("New file"),
            Box::new(move |this, w, cx| this.name_new(What::File, file.clone(), w, cx)),
        ));
        items.push(act(
            say!("New folder"),
            Box::new(move |this, w, cx| this.name_new(What::Folder, new.clone(), w, cx)),
        ));
        items.push(None);
        if !root {
            for (label, cut) in [(say!("Cut"), true), (say!("Copy"), false)] {
                let path = path.clone();
                items.push(act(
                    label,
                    Box::new(move |this, _, cx| {
                        this.taken = Some((path.clone(), cut));
                        cx.notify();
                    }),
                ));
            }
        }
        if self.taken.is_some() {
            items.push(act(
                say!("Paste"),
                Box::new(move |this, _, cx| this.put(put.clone(), cx)),
            ));
        }
        let whole = path.to_string_lossy().into_owned();
        items.push(act(
            say!("Copy path"),
            Box::new(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(whole.clone()))
            }),
        ));
        let shown = path.clone();
        items.push(act(
            say!("Show in the file manager"),
            Box::new(move |_, _, cx| cx.reveal_path(&shown)),
        ));
        if !root {
            let (rename, trash) = (path.clone(), path);
            items.extend([
                None,
                act(
                    say!("Rename"),
                    Box::new(move |this, w, cx| this.name_new(What::Rename, rename.clone(), w, cx)),
                ),
                act(
                    say!("Move to trash"),
                    Box::new(move |this, _, cx| this.trash(trash.clone(), cx)),
                ),
            ]);
        }
        cx.emit(Event::Menu(at, items));
    }

    fn go_into(&mut self, folder: &Path, cx: &mut Context<Self>) {
        state::opened_folder(folder);
        self.enter(folder.to_owned(), cx);
    }

    // ---- what is drawn

    /// The rows, with the one a new name is typed in among them.
    fn lines(&self) -> Vec<Option<usize>> {
        let mut lines: Vec<Option<usize>> = (0..self.rows.len()).map(Some).collect();
        if let Some(naming) = self.naming.as_ref().filter(|n| n.what != What::Rename) {
            let at = self.rows.iter().position(|r| r.path == naming.at);
            lines.insert(at.map_or(0, |at| at + 1), None);
        }
        lines
    }

    fn row(&self, at: Option<usize>, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (text, muted, hover) = (theme.text, theme.muted, theme.hover);
        let (accent, back, page) = (theme.accent, theme.selection, theme.background);
        let line = |depth: usize| {
            div()
                .h(ui(ROW))
                .w_full()
                .pl(ui(8. + 14. * depth as f32))
                .pr(ui(8.))
                .flex()
                .items_center()
                .gap(ui(5.))
                .rounded(ui(6.))
                .text_size(ui(12.5))
        };
        let icon = |open: bool| {
            svg()
                .path(if open {
                    "icons/down.svg"
                } else {
                    "icons/right.svg"
                })
                .size(ui(12.))
                .flex_none()
                .text_color(muted)
        };
        let field = |field: &Entity<Field>| {
            div()
                .flex_1()
                .px(ui(4.))
                .ml(ui(-5.))
                .rounded(ui(4.))
                .bg(page)
                .border_1()
                .border_color(accent)
                .child(field.clone())
        };
        let naming = self.naming.as_ref();
        let Some(row) = at.map(|at| &self.rows[at]) else {
            let Some(naming) = naming else {
                return div().into_any_element();
            };
            let above = self.rows.iter().find(|r| r.path == naming.at);
            return line(above.map_or(0, |r| r.depth + 1))
                .child(div().w(ui(12.)).flex_none())
                .child(field(&naming.field))
                .into_any_element();
        };
        let path = row.path.clone();
        let renaming = naming.filter(|n| n.what == What::Rename && n.at == path);
        let markdown = is_document(&path);
        let chosen = self.chosen.as_ref() == Some(&path);
        let cut = self
            .taken
            .as_ref()
            .is_some_and(|(p, cut)| *cut && *p == path);
        let folder = row.folder;
        let (click, menu, inside) = (path.clone(), path.clone(), path.clone());
        let (arrow, sought) = (path.clone(), self.filtering(cx));
        let name = row.name.clone();
        line(row.depth)
            .id(at.unwrap_or(0))
            .role(Role::TreeItem)
            .aria_label(row.name.clone())
            .aria_level(row.depth + 1)
            .aria_selected(chosen)
            .when(folder, |d| d.aria_expanded(self.open.contains(&path)))
            .when(chosen && focused, |d| d.aria_active_descendant())
            .text_color(if markdown || folder || chosen {
                text
            } else {
                muted
            })
            .when(cut, |d| d.opacity(0.5))
            .when(chosen, |d| d.bg(hover))
            .when(!chosen, |d| d.hover(move |d| d.bg(hover.opacity(0.5))))
            .map(|d| match folder {
                // Quick clicks on the arrow fold and unfold, and don't go into the folder.
                true => d.child(
                    div()
                        .id("arrow")
                        .child(icon(self.open.contains(&path) && !sought))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            window.focus(&this.focus, cx);
                            this.choose(arrow.clone(), cx);
                            this.unfold(&arrow, cx);
                        })),
                ),
                false => d.child(div().w(ui(12.)).flex_none()),
            })
            .map(|d| match renaming {
                Some(naming) => d.child(field(&naming.field)),
                None => d.child(div().truncate().child(row.name.clone())).when(
                    !row.place.is_empty(),
                    |d| {
                        let place = div().flex_1().min_w_0().truncate().text_size(ui(11.));
                        d.child(place.text_color(muted).child(row.place.clone()))
                    },
                ),
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if this.naming.is_some() {
                    return;
                }
                if folder && event.click_count() == 2 {
                    window.focus(&this.focus, cx);
                    this.open.remove(&click);
                    return this.go_into(&click, cx);
                }
                this.choose(click.clone(), cx);
                match folder {
                    true => {
                        window.focus(&this.focus, cx);
                        this.unfold(&click, cx)
                    }
                    false => cx.emit(Event::Open(click.clone())),
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.focus(&this.focus, cx);
                    this.choose(menu.clone(), cx);
                    this.menu(event.position, menu.clone(), cx);
                }),
            )
            .on_drag(Dragged(path), move |_, _, _, cx| {
                let name = name.clone();
                cx.new(|_| Ghost(name))
            })
            .when(folder, |d| {
                d.drag_over::<Dragged>(move |d, _, _, _| d.bg(back))
                    .on_drop(cx.listener(move |this, Dragged(from): &Dragged, _, cx| {
                        cx.stop_propagation();
                        let name = from.file_name().unwrap_or_default();
                        this.go(from, &inside.join(name), cx);
                    }))
            })
            .into_any_element()
    }
}

/// Where a menu goes: under what opens it.
fn under_it(place: &Cell<Bounds<Pixels>>) -> Point<Pixels> {
    let place = place.get();
    point(place.left(), place.bottom() + ui(4.))
}

/// Keeps where something is drawn.
fn kept(place: &Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    let place = place.clone();
    canvas(move |bounds, _, _| place.set(bounds), |_, _, _, _| {})
        .absolute()
        .inset_0()
}

/// The name that goes along with the pointer while something is dragged.
pub struct Ghost(pub SharedString);

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        div()
            .px(ui(10.))
            .py(ui(4.))
            .rounded(ui(6.))
            .bg(theme.panel)
            .border_1()
            .border_color(theme.line)
            .text_color(theme.text)
            .font_family("Inter")
            .text_size(ui(12.5))
            .child(self.0.clone())
    }
}

impl Focusable for Files {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Files {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let (muted, hover, text) = (theme.muted, theme.hover, theme.text);
        let lines = self.lines();
        let count = lines.len();
        let name = self.folder.file_name().unwrap_or(self.folder.as_os_str());
        let name = name.to_string_lossy().into_owned();
        let rows = cx.processor(move |this: &mut Self, range: Range<usize>, window, cx| {
            let focused = this.focus.is_focused(window);
            let lines = lines.get(range).unwrap_or_default();
            let rows = lines
                .iter()
                .filter(|l| l.is_none_or(|l| l < this.rows.len()));
            rows.map(|line| this.row(*line, focused, cx))
                .collect::<Vec<_>>()
        });
        let button = |id: &'static str, icon: &'static str, name: &'static str, works: bool| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(name)
                .relative()
                .size(ui(24.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(ui(6.))
                .when(works, |d| d.hover(move |d| d.bg(hover)))
                .child(
                    svg()
                        .path(icon)
                        .size(ui(15.))
                        .text_color(muted.opacity(if works { 1. } else { 0.35 })),
                )
        };
        let new = |id, icon, name, what: What, cx: &mut Context<Self>| {
            says(button(id, icon, name, true), name.into(), "".into()).on_click(cx.listener(
                move |this, _, window, cx| this.name_new(what, this.target(), window, cx),
            ))
        };
        let step = |forward: bool, cx: &mut Context<Self>| {
            let (id, icon, command, on) = match forward {
                true => ("forward", "icons/ahead.svg", Command::Forward, &self.after),
                false => ("back", "icons/back.svg", Command::Back, &self.before),
            };
            let name = crate::commands::info(command).title();
            tipped(button(id, icon, name, !on.is_empty()), command)
                .on_click(cx.listener(move |this, _, _, cx| this.back(forward, cx)))
        };
        let above = self.folder.parent().is_some();
        let up = button("up", "icons/above.svg", say!("The folder above"), above);
        let keys = crate::settings::spelled("backspace");
        let up = says(up, say!("The folder above").into(), keys.into())
            .on_click(cx.listener(|this, _, _, cx| this.up(cx)));
        let more = button("more", "icons/more.svg", say!("Order and what shows"), true);
        let more = says(more, say!("Order and what shows").into(), "".into())
            .child(kept(&self.under_more))
            .on_click(cx.listener(|this, _, _, cx| this.view(cx)));
        let filtering = self.filtering(cx);
        let clear = button("clear", "icons/close.svg", say!("Show everything"), true)
            .size(ui(18.))
            .mr(ui(-4.))
            .on_click(cx.listener(|this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.filter.update(cx, |f, cx| f.set(String::new(), cx));
            }));
        let filter = div()
            .flex_1()
            .min_w_0()
            .h(ui(24.))
            .mx(ui(4.))
            .px(ui(7.))
            .flex()
            .items_center()
            .rounded(ui(6.))
            .bg(text.opacity(0.055))
            .child(div().flex_1().min_w_0().child(self.filter.clone()))
            .when(filtering, |d| d.child(clear));
        let place = says(
            div().id("folder").relative(),
            short_path(&self.folder).into(),
            "".into(),
        )
        .role(Role::Button)
        .aria_label(say!("{name}, go to another folder", name))
        .min_w_0()
        .h(ui(24.))
        .px(ui(6.))
        .flex()
        .items_center()
        .gap(ui(3.))
        .rounded(ui(6.))
        .hover(move |d| d.bg(hover))
        .child(kept(&self.under_name))
        .child(
            div()
                .truncate()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(name.clone()),
        )
        .child(
            svg()
                .path("icons/down.svg")
                .size(ui(11.))
                .flex_none()
                .text_color(muted),
        )
        .on_click(cx.listener(|this, _, _, cx| this.places(cx)));
        let nothing = match &self.read {
            Some(Err(error)) => Some(say!("This folder can't be read: {error}", error)),
            Some(Ok(())) if self.rows.is_empty() && self.naming.is_none() => {
                Some(match filtering {
                    true => say!("Nothing was found").into(),
                    false => say!("Nothing here").into(),
                })
            }
            _ => None,
        };
        div()
            .id("files-panel")
            .role(Role::Tree)
            .aria_label(say!("Files in {name}", name))
            .size_full()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, Run(c): &Run, window, cx| this.run(*c, window, cx)))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    match this.naming.take() {
                        Some(_) => window.focus(&this.focus, cx),
                        None if this.filtering(cx) => {
                            window.focus(&this.focus, cx);
                            this.filter.update(cx, |f, cx| f.set(String::new(), cx));
                        }
                        None => cx.emit(Event::Leave),
                    }
                    return cx.notify();
                }
                // Typing in the tree looks for a name.
                let held = event.keystroke.modifiers;
                let plain = !(held.control || held.alt || held.platform || held.function);
                let typed = event.keystroke.key_char.as_deref();
                let typed = typed.filter(|t| !t.trim().is_empty() && !t.contains(char::is_control));
                if let Some(typed) = typed.filter(|_| plain && this.focus.is_focused(window)) {
                    cx.stop_propagation();
                    let text = format!("{}{typed}", this.filter.read(cx).text());
                    window.focus(&this.filter.focus_handle(cx), cx);
                    this.filter.update(cx, |f, cx| f.set(text, cx));
                }
            }))
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.back(false, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.back(true, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.menu(event.position, this.folder.clone(), cx)
                }),
            )
            .on_drop(cx.listener(|this, Dragged(from): &Dragged, _, cx| {
                let to = this.folder.join(from.file_name().unwrap_or_default());
                this.go(from, &to, cx);
            }))
            .child(
                div()
                    .flex_none()
                    .h(ui(34.))
                    .pl(ui(10.))
                    .pr(ui(8.))
                    .flex()
                    .items_center()
                    .text_size(ui(12.))
                    .text_color(muted)
                    .child(place)
                    .child(div().flex_1())
                    .child(new(
                        "new-file",
                        "icons/new-file.svg",
                        say!("New file"),
                        What::File,
                        cx,
                    ))
                    .child(new(
                        "new-folder",
                        "icons/new-folder.svg",
                        say!("New folder"),
                        What::Folder,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex_none()
                    .px(ui(8.))
                    .pb(ui(6.))
                    .flex()
                    .items_center()
                    .child(step(false, cx))
                    .child(step(true, cx))
                    .child(up)
                    .child(filter)
                    .child(more),
            )
            .children(nothing.map(|said| {
                div()
                    .px(ui(16.))
                    .py(ui(4.))
                    .text_size(ui(12.))
                    .text_color(muted)
                    .child(said)
            }))
            .child(
                uniform_list("files", count, rows)
                    .track_scroll(&self.scroll)
                    .px(ui(6.))
                    .flex_1()
                    .min_h_0(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_written_over() {
        let dir = std::env::temp_dir().join(format!("annie-files-{}", std::process::id()));
        fs::create_dir_all(dir.join("in")).unwrap();
        fs::write(dir.join("a.md"), "one").unwrap();
        fs::write(dir.join("in/b.md"), "two").unwrap();
        assert_eq!(free(&dir, "a.md"), dir.join("a 2.md"));
        assert_eq!(free(&dir, "in"), dir.join("in 2"));
        assert!(copy(&dir.join("in/b.md"), &dir.join("a.md")).is_err());
        assert!(copy(&dir.join("in"), &dir.join("in")).is_err());
        copy(&dir, &dir.join("in/all")).unwrap();
        assert_eq!(fs::read_to_string(dir.join("a.md")).unwrap(), "one");
        assert_eq!(fs::read_to_string(dir.join("in/all/a.md")).unwrap(), "one");
        fs::remove_dir_all(&dir).unwrap();
        assert!(natural("page 9.md") < natural("Page 10.md"));
    }

    #[test]
    fn a_filter_finds_what_is_below() {
        let dir = std::env::temp_dir().join(format!("annie-look-{}", std::process::id()));
        fs::create_dir_all(dir.join("garden/beds")).unwrap();
        for name in [
            "Thumbs.db",
            ".git",
            "notes.md",
            "a.png",
            "garden/beds/north bed.md",
        ] {
            fs::write(dir.join(name), "").unwrap();
        }
        let names = |rows: Vec<Row>| rows.iter().map(|r| r.name.to_string()).collect::<Vec<_>>();
        let tree = |look: Look| {
            let mut rows = Vec::new();
            list(&dir, &BTreeSet::new(), look, 0, &mut rows).unwrap();
            names(rows)
        };
        let all = Look::default();
        assert_eq!(tree(all), ["garden", "a.png", "notes.md"]);
        let documents = Look {
            documents: true,
            ..all
        };
        assert_eq!(tree(documents), ["garden", "notes.md"]);
        let hidden = Look {
            hidden: true,
            ..all
        };
        assert_eq!(tree(hidden).len(), 5);
        let now = AtomicUsize::new(1);
        let find = |words| names(seek(&dir, words, all, 1, &now));
        assert_eq!(find("BED"), ["beds", "north bed.md"]);
        assert_eq!(find("garden north"), ["north bed.md"]);
        assert_eq!(find("garden"), ["garden"]);
        assert!(seek(&dir, "bed", all, 0, &now).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
