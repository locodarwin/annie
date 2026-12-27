//! An open file. Views share it, and with it its text and its undo.

use std::cell::RefCell;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui::{App, AppContext, Context, Entity, EventEmitter, Global, Task, WeakEntity};

use crate::buffer::{Buffer, Edit, Selection};
use crate::check::{self, Problem};
use crate::code::{self, Tones};
use crate::file::{self, Encoding, Stamp};
use crate::lang::say;
use crate::md::Markdown;
use crate::settings::Settings;
use crate::state;
use crate::versions;

pub struct Document {
    /// Changed only through the document, so that the parse keeps up.
    pub buffer: Buffer,
    pub markdown: Markdown,
    /// What each parse went over again, and the version of the text it was for.
    parsed: Vec<(usize, Edit)>,
    /// The last version at which links began to mean something else.
    pub refs_moved: usize,
    pub path: Option<PathBuf>,
    /// How the file writes its letters.
    pub encoding: Encoding,
    untitled: usize,
    /// What it is called while it has no file, if that isn't Untitled.
    title: Option<&'static str>,
    /// The lines that are marked, in order.
    pub bookmarks: Vec<usize>,
    /// What is likely wrong in it, in order.
    pub problems: Vec<Problem>,
    /// The version they were looked for in, or are now.
    looked: usize,
    looking: Option<Task<()>>,
    /// How many lines there were when they were last right.
    lines: usize,
    /// The colors of a file that is code and no markdown, and the version they are for.
    tones: RefCell<(usize, Rc<Vec<Tones>>)>,
    /// The file as it was last read or written here.
    pub stamp: Stamp,
    /// What another program put in the file while there were changes here too.
    pub theirs: Option<Theirs>,
    /// The last version that was looked at for the two below.
    noticed: usize,
    /// Where the unsaved text is kept in case annie ends all at once, once it is.
    recovery: Option<PathBuf>,
    keeping: Option<Task<()>>,
    autosave: Option<Task<()>>,
}

pub struct Theirs {
    pub text: String,
    encoding: Encoding,
    stamp: Stamp,
}

/// Something the user should hear about.
pub struct Told(pub String);

impl EventEmitter<Told> for Document {}

/// Every document that is open, in any window.
#[derive(Default)]
struct Open(Vec<WeakEntity<Document>>);

impl Global for Open {}

pub fn all(cx: &mut App) -> Vec<Entity<Document>> {
    let open = &mut cx.default_global::<Open>().0;
    open.retain(|d| d.upgrade().is_some());
    open.iter().filter_map(WeakEntity::upgrade).collect()
}

pub fn find(path: &Path, cx: &mut App) -> Option<Entity<Document>> {
    let real = std::fs::canonicalize(path).ok();
    all(cx).into_iter().find(|document| {
        let Some(other) = &document.read(cx).path else {
            return false;
        };
        other == path || real.is_some() && std::fs::canonicalize(other).ok() == real
    })
}

/// Whether files with this ending are markdown.
pub fn is_markdown(ending: &str) -> bool {
    let known = ["md", "markdown", "mdown", "mkd", "mkdn", "mdx"];
    known.iter().any(|k| ending.eq_ignore_ascii_case(k))
}

impl Document {
    fn new(text: String, path: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let this = cx.weak_entity();
        cx.default_global::<Open>().0.push(this);
        cx.observe_self(Self::changed).detach();
        cx.on_release(|this, _| this.forget()).detach();
        Document {
            markdown: Markdown::new(&text),
            buffer: Buffer::new(text),
            parsed: Vec::new(),
            refs_moved: 0,
            path,
            encoding: Encoding::default(),
            untitled: 0,
            title: None,
            bookmarks: Vec::new(),
            problems: Vec::new(),
            looked: usize::MAX,
            looking: None,
            lines: 0,
            tones: RefCell::new((usize::MAX, Rc::default())),
            stamp: None,
            theirs: None,
            noticed: 0,
            recovery: None,
            keeping: None,
            autosave: None,
        }
    }

    pub fn untitled(number: usize, cx: &mut Context<Self>) -> Self {
        let mut document = Self::new(String::new(), None, cx);
        document.untitled = number;
        document
    }

    /// Something annie has to say, as a document of its own.
    pub fn told(title: &'static str, text: String, cx: &mut Context<Self>) -> Self {
        let mut document = Self::new(text, None, cx);
        document.title = Some(title);
        document
    }

    pub fn is_told(&self) -> bool {
        self.title.is_some()
    }

    /// The language of a file that is code and no markdown.
    pub fn language(&self) -> Option<&str> {
        let name = self.path.as_ref()?.extension()?.to_str()?;
        (!is_markdown(name) && code::is_known(name)).then_some(name)
    }

    /// The colors of every line, if it is code.
    pub fn tones(&self) -> Option<Rc<Vec<Tones>>> {
        let language = self.language()?;
        let mut tones = self.tones.borrow_mut();
        if tones.0 != self.buffer.version() {
            let lines = self.buffer.text().split('\n');
            let new = match self.buffer.len() < 400_000 {
                true => code::tones(language, lines),
                false => Vec::new(),
            };
            *tones = (self.buffer.version(), Rc::new(new));
        }
        Some(tones.1.clone())
    }

    /// A file, or a new one under its name if there is none yet. One that is open already
    /// is that one.
    pub fn open(path: PathBuf, cx: &mut App) -> Result<Entity<Self>, String> {
        let path = std::path::absolute(&path).unwrap_or(path);
        if let Some(document) = find(&path, cx) {
            return Ok(document);
        }
        let stamp = file::stamp(&path);
        let (text, encoding) = match stamp.is_some() {
            true => file::read(&path)?,
            false => match path.parent().is_none_or(Path::is_dir) {
                true => Default::default(),
                false => {
                    return Err(say!(
                        "{path} is in a folder that isn't there",
                        path = path.display()
                    ));
                }
            },
        };
        Ok(cx.new(|cx| {
            let mut document = Self::new(text, Some(path), cx);
            document.encoding = encoding;
            document.stamp = stamp;
            if let Some(path) = &document.path {
                document.bookmarks = state::bookmarks_in(path);
                let last = document.buffer.line_count() - 1;
                document.bookmarks.retain(|line| *line <= last);
            }
            document
        }))
    }

    pub fn edit(
        &mut self,
        changes: Vec<(Range<usize>, String)>,
        before: Selection,
        after: Selection,
        typed: bool,
    ) {
        let from = self.buffer.version();
        self.lines = self.buffer.line_count();
        self.buffer.edit(changes, before, after, typed);
        self.parse(from);
    }

    /// Makes the text another, changing only what differs, as one step.
    pub fn become_text(&mut self, new: &str, cx: &mut Context<Self>) {
        let old = self.buffer.text();
        let same = |a: &u8, b: &u8| a == b;
        let pairs = old.bytes().zip(new.bytes());
        let mut front = pairs.take_while(|(a, b)| same(a, b)).count();
        while !old.is_char_boundary(front) || !new.is_char_boundary(front) {
            front -= 1;
        }
        let pairs = old[front..].bytes().rev().zip(new[front..].bytes().rev());
        let mut back = pairs.take_while(|(a, b)| same(a, b)).count();
        while !old.is_char_boundary(old.len() - back) || !new.is_char_boundary(new.len() - back) {
            back -= 1;
        }
        let change = (
            front..old.len() - back,
            new[front..new.len() - back].to_owned(),
        );
        let at = Selection::at(front);
        self.edit(vec![change], at, at, false);
        cx.notify();
    }

    pub fn undo(&mut self) -> Option<Selection> {
        let from = self.buffer.version();
        self.lines = self.buffer.line_count();
        let to = self.buffer.undo();
        self.parse(from);
        to
    }

    pub fn redo(&mut self) -> Option<Selection> {
        let from = self.buffer.version();
        self.lines = self.buffer.line_count();
        let to = self.buffer.redo();
        self.parse(from);
        to
    }

    fn parse(&mut self, from: usize) {
        let Some(edit) = self.buffer.since(from) else {
            return;
        };
        self.carry_bookmarks(edit);
        self.problems.retain_mut(|problem| {
            let end = edit.at + edit.old;
            if problem.src.start >= end && edit.old + edit.new > 0 {
                let to = |at: usize| at - edit.old + edit.new;
                problem.src = to(problem.src.start)..to(problem.src.end);
                return true;
            }
            problem.src.end <= edit.at
        });
        let (region, refs) = self.markdown.update(self.buffer.text(), edit);
        self.parsed.push((self.buffer.version(), region));
        if refs {
            self.refs_moved = self.buffer.version();
        }
    }

    /// Marked lines stay with their text. Within what was replaced they keep their number,
    /// since most often it has as many lines as before.
    fn carry_bookmarks(&mut self, edit: Edit) {
        if self.bookmarks.is_empty() {
            return;
        }
        let more = self.buffer.line_count() as isize - self.lines as isize;
        let first = self.buffer.line_of(edit.at);
        let last = self.buffer.line_of(edit.at + edit.new);
        let pushed = self.buffer.line(first).start == edit.at && edit.old == 0;
        for line in &mut self.bookmarks {
            if *line > first && *line as isize + more > last as isize || pushed && *line == first {
                *line = (*line as isize + more) as usize;
            } else if *line > first {
                *line = (*line).min(last);
            }
        }
        self.bookmarks.dedup();
    }

    /// Marks a line, or takes its mark away. True if it is marked now.
    pub fn bookmark(&mut self, line: usize) -> bool {
        let marked = match self.bookmarks.binary_search(&line) {
            Ok(at) => {
                self.bookmarks.remove(at);
                false
            }
            Err(at) => {
                self.bookmarks.insert(at, line);
                true
            }
        };
        self.keep_bookmarks();
        marked
    }

    pub fn keep_bookmarks(&self) {
        if let Some(path) = &self.path {
            state::keep_bookmarks(path, &self.bookmarks);
        }
    }

    /// The stretch that was parsed again since a version of the text, as one edit.
    pub fn parsed_since(&self, version: usize) -> Option<Edit> {
        let first = self.parsed.partition_point(|(v, _)| *v <= version);
        self.parsed[first..]
            .iter()
            .map(|(_, e)| *e)
            .reduce(Edit::then)
    }

    pub fn name(&self) -> String {
        match &self.path {
            Some(path) => path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            None if self.title.is_some() => self.title.unwrap_or_default().into(),
            None if self.untitled > 1 => say!("Untitled {number}", number = self.untitled),
            None => say!("Untitled").into(),
        }
    }

    /// Nothing was ever put in it.
    pub fn is_blank(&self) -> bool {
        self.path.is_none() && self.buffer.len() == 0 && !self.buffer.is_dirty()
    }

    /// Its file is another now, as after a move.
    pub fn moved(&mut self, to: PathBuf, cx: &mut Context<Self>) {
        self.path = Some(to);
        cx.notify();
    }

    // ---- the disk

    /// Saves to `path`, away from the window's thread. Edits made meanwhile stay unsaved.
    /// It doesn't replace what another program wrote since the file was read, unless that
    /// was seen and turned down.
    pub fn save(&mut self, path: PathBuf, cx: &mut Context<Self>) -> Task<Result<(), String>> {
        if self.theirs.is_some() && self.path.as_ref() == Some(&path) {
            let name = self.name();
            return Task::ready(Err(say!(
                "{name} was changed by another program too: choose which to keep first",
                name
            )));
        }
        if self.language().is_none() && crate::contents::found(self.buffer.text()).is_some() {
            let text = self.buffer.text();
            let headings = self.markdown.headings(text);
            if let Some(change) = crate::contents::renewed(text, &headings, self.buffer.eol) {
                let at = Selection::at(change.0.start);
                self.edit(vec![change], at, at, false);
                cx.notify();
            }
        }
        let (text, encoding) = (self.buffer.text().to_owned(), self.encoding);
        let version = self.buffer.version();
        self.buffer.end_step();
        self.autosave = None;
        let to = path.clone();
        let known = (self.path.as_ref() == Some(&path)).then_some(self.stamp);
        let keeping = cx.global::<Settings>().keep_versions;
        let write = cx.background_executor().spawn(async move {
            let now = file::stamp(&to);
            if now.is_some() && known.is_some_and(|known| known != now) {
                let (theirs, encoding) = file::read(&to)?;
                let stamp = now;
                return Ok(Err(Theirs {
                    text: theirs,
                    encoding,
                    stamp,
                }));
            }
            let encoding = versions::save(&to, &text, encoding, keeping)?;
            Ok::<_, String>(Ok((file::stamp(&to), encoding)))
        });
        cx.spawn(async move |this, cx| {
            let done = write.await?;
            let done = this.update(cx, |this, cx| {
                cx.notify();
                match done {
                    Ok((stamp, went)) => {
                        this.path = Some(path);
                        if went != encoding {
                            this.encoding = went;
                            let name = this.name();
                            let why = say!("it has letters that its old encoding doesn't");
                            cx.emit(Told(say!("{name} is saved as UTF-8 now: {why}", name, why)));
                        }
                        this.stamp = stamp;
                        this.theirs = None;
                        this.keep_bookmarks();
                        if this.buffer.version() == version {
                            this.buffer.mark_saved();
                        }
                        Ok(())
                    }
                    Err(theirs) => {
                        this.met(theirs, cx);
                        match this.theirs {
                            Some(_) => Err(say!(
                                "{name} was changed by another program",
                                name = this.name()
                            )),
                            None => Ok(()),
                        }
                    }
                }
            });
            done.unwrap_or(Ok(()))
        })
    }

    /// Looks whether the file is still as it was read or written here.
    pub fn check(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let known = match &self.theirs {
            Some(theirs) => theirs.stamp,
            None => self.stamp,
        };
        let look = cx.background_executor().spawn(async move {
            let stamp = file::stamp(&path);
            if stamp == known {
                return None;
            }
            // What can't be read now is looked at again the next time.
            let read = stamp.map(|_| file::read(&path));
            Some((stamp, read.transpose().ok()?))
        });
        cx.spawn(async move |this, cx| {
            let Some((stamp, read)) = look.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let now = this.theirs.as_ref().map_or(this.stamp, |t| t.stamp);
                // It was saved here while that went on.
                if now != known {
                    return;
                }
                match read {
                    Some((text, encoding)) => {
                        let theirs = Theirs {
                            text,
                            encoding,
                            stamp,
                        };
                        this.met(theirs, cx)
                    }
                    None => {
                        this.stamp = None;
                        this.theirs = None;
                        this.buffer.mark_unsaved();
                        let name = this.name();
                        let said =
                            say!("{name} is gone from its folder. Saving puts it back", name);
                        cx.emit(Told(said));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The file is another than the one that was read.
    fn met(&mut self, theirs: Theirs, cx: &mut Context<Self>) {
        if theirs.text == self.buffer.text() {
            self.stamp = theirs.stamp;
            self.encoding = theirs.encoding;
            self.theirs = None;
            self.buffer.mark_saved();
        } else if self.buffer.is_dirty() {
            self.theirs = Some(theirs);
        } else {
            self.take(theirs, cx);
        }
    }

    fn take(&mut self, theirs: Theirs, cx: &mut Context<Self>) {
        self.become_text(&theirs.text, cx);
        self.stamp = theirs.stamp;
        self.encoding = theirs.encoding;
        self.buffer.mark_saved();
    }

    /// Settles which one stays, when both annie and another program changed the file.
    pub fn choose(&mut self, theirs: bool, cx: &mut Context<Self>) {
        let Some(other) = self.theirs.take() else {
            return;
        };
        match theirs {
            true => self.take(other, cx),
            false => self.stamp = other.stamp,
        }
        cx.notify();
    }

    /// Settles it with something of both.
    pub fn settle(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(other) = self.theirs.take() else {
            return;
        };
        self.become_text(text, cx);
        self.stamp = other.stamp;
        if other.text == self.buffer.text() {
            self.buffer.mark_saved();
        }
        cx.notify();
    }

    // ---- unsaved work

    /// Keeps a copy of what isn't saved, a while after it begins to change, and saves by
    /// itself if it is to.
    /// Looks for problems, once there was time for more changes. `again` does so even if
    /// the text is the same, since other files matter too.
    pub fn look_over(&mut self, again: bool, cx: &mut Context<Self>) {
        let version = self.buffer.version();
        let wanted = cx.global::<Settings>().checks && self.language().is_none();
        if !wanted || self.is_told() {
            if !self.problems.is_empty() {
                self.problems.clear();
                cx.notify();
            }
            self.looked = usize::MAX;
            return;
        }
        if self.looked == version && !again {
            return;
        }
        let first = self.looked == usize::MAX;
        self.looked = version;
        self.looking = Some(cx.spawn(async move |this, cx| {
            let pause = Duration::from_millis(if first { 60 } else { 700 });
            cx.background_executor().timer(pause).await;
            let look = this.update(cx, |this, cx| {
                let (text, path) = (this.buffer.text().to_owned(), this.path.clone());
                let home = cx.try_global::<crate::files::Home>().map(|h| h.0.clone());
                let home = home.unwrap_or_default();
                cx.background_executor()
                    .spawn(async move { check::look(&text, path.as_deref(), &home) })
            });
            let Ok(look) = look else { return };
            let found = look.await;
            let _ = this.update(cx, |this, cx| {
                if this.buffer.version() == version && this.problems != found {
                    this.problems = found;
                    cx.notify();
                }
            });
        }));
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.look_over(false, cx);
        if !self.buffer.is_dirty() {
            self.forget();
            self.noticed = self.buffer.version();
            return;
        }
        if self.noticed == self.buffer.version() {
            return;
        }
        self.noticed = self.buffer.version();
        self.keep_soon(cx);
        if cx.global::<Settings>().autosave && self.path.is_some() {
            self.autosave = Some(cx.spawn(async move |this, cx| {
                let pause = Duration::from_millis(1500);
                cx.background_executor().timer(pause).await;
                let _ = this.update(cx, |this, cx| this.save_alone(cx));
            }));
        }
    }

    fn keep_soon(&mut self, cx: &mut Context<Self>) {
        if self.keeping.is_some() {
            return;
        }
        self.keeping = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let kept = this.update(cx, |this, cx| {
                if this.recovery.is_none() {
                    this.recovery = state::recovery_file();
                }
                let (path, text) = (this.path.clone(), this.buffer.text().to_owned());
                let (at, version) = (this.recovery.clone(), this.buffer.version());
                let keep = cx.background_executor().spawn(async move {
                    if let Some(at) = at {
                        state::keep_recovery(&at, path.as_deref(), &text);
                    }
                });
                (keep, version)
            });
            let Ok((keep, version)) = kept else { return };
            keep.await;
            let _ = this.update(cx, |this, cx| {
                this.keeping = None;
                if !this.buffer.is_dirty() {
                    this.forget();
                } else if this.buffer.version() != version {
                    this.keep_soon(cx);
                }
            });
        }));
    }

    /// The unsaved text isn't needed any more: it was saved, or it was given up.
    pub fn forget(&mut self) {
        if let Some(at) = self.recovery.take() {
            let _ = std::fs::remove_file(at);
        }
    }

    /// Puts back what was typed before annie ended all at once.
    pub fn recover(&mut self, text: &str, from: PathBuf, cx: &mut Context<Self>) {
        self.become_text(text, cx);
        if self.buffer.is_dirty() {
            self.recovery = Some(from);
        } else {
            let _ = std::fs::remove_file(from);
        }
    }

    /// Saves without being asked. If it can't, asking will say why.
    pub fn save_alone(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.path.clone()
            && self.buffer.is_dirty()
            && self.theirs.is_none()
        {
            self.save(path, cx).detach();
        }
    }
}
