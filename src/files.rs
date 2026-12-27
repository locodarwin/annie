//! The Files panel: a folder's tree, and what can be done to the files in it. Nothing here
//! ever writes over a file, and what is deleted goes to the trash.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{
    AnyElement, App, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable,
    MouseButton, MouseDownEvent, Pixels, Point, Role, ScrollStrategy, SharedString, Task,
    UniformListScrollHandle, Window, div, prelude::*, svg, uniform_list,
};

use crate::commands::{Command, Run};
use crate::field::Field;
use crate::lang::say;
use crate::menu::{Items, item};
use crate::sys;
use crate::theme::{Theme, ui};

pub enum Event {
    Open(PathBuf),
    OpenBeside(PathBuf),
    /// Files that are open may be among what moved.
    Moved(PathBuf, PathBuf),
    Tell(String),
    Menu(Point<Pixels>, Items),
    /// Back to the document.
    Leave,
}

impl EventEmitter<Event> for Files {}

#[derive(Clone, PartialEq, Debug)]
struct Row {
    path: PathBuf,
    name: SharedString,
    depth: usize,
    folder: bool,
}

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
    open: BTreeSet<PathBuf>,
    rows: Vec<Row>,
    chosen: Option<PathBuf>,
    naming: Option<Naming>,
    /// What was cut or copied, and whether it was cut.
    taken: Option<(PathBuf, bool)>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    _watch: Task<()>,
}

const ROW: f32 = 26.;

/// What a folder and the open ones in it hold, folders first.
fn list(folder: &Path, open: &BTreeSet<PathBuf>, depth: usize, rows: &mut Vec<Row>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let mut found: Vec<Row> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            let path = entry.path();
            Some(Row {
                folder: path.is_dir(),
                path,
                name: name.into(),
                depth,
            })
        })
        .collect();
    found.sort_by_cached_key(|row| (!row.folder, natural(&row.name)));
    for row in found {
        let inside = (row.folder && open.contains(&row.path)).then(|| row.path.clone());
        rows.push(row);
        if let Some(inside) = inside.filter(|_| depth < 40) {
            list(&inside, open, depth + 1, rows);
        }
    }
}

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
    while let Some(folder) = folders.pop_front() {
        let mut inside: Vec<_> = fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .collect();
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
                let Ok(look) = this.update(cx, |this: &mut Files, cx| this.look(cx)) else {
                    return;
                };
                look.await;
            }
        });
        let mut files = Files {
            folder,
            open: BTreeSet::new(),
            rows: Vec::new(),
            chosen: None,
            naming: None,
            taken: None,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            _watch: watch,
        };
        files.refresh(cx);
        files
    }

    fn look(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let (folder, open) = (self.folder.clone(), self.open.clone());
        let read = cx.background_executor().spawn(async move {
            let mut rows = Vec::new();
            list(&folder, &open, 0, &mut rows);
            (folder, open, rows)
        });
        cx.spawn(async move |this, cx| {
            let (folder, open, rows) = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.folder == folder && this.open == open && this.rows != rows {
                    this.rows = rows;
                    cx.notify();
                }
            });
        })
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.rows.clear();
        list(&self.folder, &self.open, 0, &mut self.rows);
        cx.notify();
    }

    pub fn set_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.folder = folder;
        self.naming = None;
        self.refresh(cx);
    }

    /// Opens the folders down to a file, and shows it.
    pub fn show(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.chosen.as_deref() == Some(path) || !path.starts_with(&self.folder) {
            return;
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
        if let Some(at) = self.rows.iter().position(|r| r.path == path) {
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
        let at = self.rows.iter().position(|r| r.path == path);
        match sys::trash(&path) {
            Ok(()) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.tell(say!("{name} is in the trash", name), cx);
                self.refresh(cx);
                let next = at.and_then(|at| self.rows.get(at).or(self.rows.last()));
                self.chosen = next.map(|row| row.path.clone());
            }
            Err(error) => self.tell(error, cx),
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let at = self
            .rows
            .iter()
            .position(|r| Some(&r.path) == self.chosen.as_ref());
        let to = match at {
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
        match (command, chosen) {
            (Up, _) => self.step(-1, cx),
            (Down, _) => self.step(1, cx),
            (PageUp, _) => self.step(-15, cx),
            (PageDown, _) => self.step(15, cx),
            (Top, _) => self.step(isize::MIN / 2, cx),
            (Bottom, _) => self.step(isize::MAX / 2, cx),
            (Newline, Some(path)) if path.is_dir() => self.toggle(&path, cx),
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
        let markdown = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| ["md", "markdown", "mdown", "mkd", "txt"].contains(&e));
        let chosen = self.chosen.as_ref() == Some(&path);
        let cut = self
            .taken
            .as_ref()
            .is_some_and(|(p, cut)| *cut && *p == path);
        let folder = row.folder;
        let (click, menu, inside) = (path.clone(), path.clone(), path.clone());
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
                true => d.child(icon(self.open.contains(&path))),
                false => d.child(div().w(ui(12.)).flex_none()),
            })
            .map(|d| match renaming {
                Some(naming) => d.child(field(&naming.field)),
                None => d.child(div().truncate().child(row.name.clone())),
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.naming.is_some() {
                    return;
                }
                this.choose(click.clone(), cx);
                match folder {
                    true => {
                        window.focus(&this.focus, cx);
                        this.toggle(&click, cx)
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
        let (muted, hover) = (theme.muted, theme.hover);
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
        let button = |id: &'static str, icon: &'static str, what: What, cx: &mut Context<Self>| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(match what {
                    What::Folder => say!("New folder"),
                    _ => say!("New file"),
                })
                .size(ui(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(ui(6.))
                .hover(move |d| d.bg(hover))
                .child(svg().path(icon).size(ui(15.)).text_color(muted))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.name_new(what, this.target(), window, cx)
                }))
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
                        None => cx.emit(Event::Leave),
                    }
                    cx.notify();
                }
            }))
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
                    .pl(ui(16.))
                    .pr(ui(8.))
                    .flex()
                    .items_center()
                    .text_size(ui(12.))
                    .text_color(muted)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(name),
                    )
                    .child(button("new-file", "icons/new-file.svg", What::File, cx))
                    .child(button(
                        "new-folder",
                        "icons/new-folder.svg",
                        What::Folder,
                        cx,
                    )),
            )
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
}
