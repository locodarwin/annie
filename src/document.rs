//! An open file. Views share it, and with it its text and its undo.

use std::ops::Range;
use std::path::{Path, PathBuf};

use gpui::Context;

use crate::buffer::{Buffer, Edit, Selection};
use crate::file;
use crate::md::Markdown;

pub struct Document {
    /// Changed only through the document, so that the parse keeps up.
    pub buffer: Buffer,
    pub markdown: Markdown,
    /// What each parse went over again, and the version of the text it was for.
    parsed: Vec<(usize, Edit)>,
    /// The last version at which links began to mean something else.
    pub refs_moved: usize,
    pub path: Option<PathBuf>,
    /// The file began with a byte order mark, and gets it back.
    mark: bool,
    untitled: usize,
}

impl Document {
    pub fn untitled(number: usize) -> Self {
        Document {
            buffer: Buffer::new(String::new()),
            markdown: Markdown::new(""),
            parsed: Vec::new(),
            refs_moved: 0,
            path: None,
            mark: false,
            untitled: number,
        }
    }

    /// A file, or a new one under its name if there is none yet.
    pub fn open(path: PathBuf) -> Result<Self, String> {
        let path = std::path::absolute(&path).unwrap_or(path);
        let (text, mark) = match path.exists() {
            true => file::read(&path)?,
            false => match path.parent().is_none_or(Path::is_dir) {
                true => Default::default(),
                false => {
                    return Err(format!(
                        "{} is in a folder that isn't there",
                        path.display()
                    ));
                }
            },
        };
        Ok(Document {
            markdown: Markdown::new(&text),
            buffer: Buffer::new(text),
            parsed: Vec::new(),
            refs_moved: 0,
            path: Some(path),
            mark,
            untitled: 0,
        })
    }

    pub fn edit(
        &mut self,
        changes: Vec<(Range<usize>, String)>,
        before: Selection,
        after: Selection,
        typed: bool,
    ) {
        let from = self.buffer.version();
        self.buffer.edit(changes, before, after, typed);
        self.parse(from);
    }

    pub fn undo(&mut self) -> Option<Selection> {
        let from = self.buffer.version();
        let to = self.buffer.undo();
        self.parse(from);
        to
    }

    pub fn redo(&mut self) -> Option<Selection> {
        let from = self.buffer.version();
        let to = self.buffer.redo();
        self.parse(from);
        to
    }

    fn parse(&mut self, from: usize) {
        let Some(edit) = self.buffer.since(from) else {
            return;
        };
        let (region, refs) = self.markdown.update(self.buffer.text(), edit);
        self.parsed.push((self.buffer.version(), region));
        if refs {
            self.refs_moved = self.buffer.version();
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
            None if self.untitled > 1 => format!("Untitled {}", self.untitled),
            None => "Untitled".into(),
        }
    }

    /// Nothing was ever put in it.
    pub fn is_blank(&self) -> bool {
        self.path.is_none() && self.buffer.len() == 0 && !self.buffer.is_dirty()
    }

    /// Saves to `path`, away from the window's thread. Edits made meanwhile stay unsaved.
    pub fn save(
        &mut self,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) -> gpui::Task<Result<(), String>> {
        let (text, mark) = (self.buffer.text().to_owned(), self.mark);
        let version = self.buffer.version();
        self.buffer.end_step();
        let to = path.clone();
        let write = cx
            .background_executor()
            .spawn(async move { file::save(&to, &text, mark) });
        cx.spawn(async move |this, cx| {
            write.await?;
            let _ = this.update(cx, |this, cx| {
                this.path = Some(path);
                if this.buffer.version() == version {
                    this.buffer.mark_saved();
                }
                cx.notify();
            });
            Ok(())
        })
    }
}
