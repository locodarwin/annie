//! Documents on their way to another format, or from one. Every format is read into the
//! same `Doc` and written from it, so that each needs to know only itself.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::diagram::{Drawing, Measure};
use crate::md::Align;

mod from_adoc;
mod from_docx;
mod from_epub;
mod from_html;
mod from_md;
mod from_odt;
mod from_org;
mod from_rst;
mod from_rtf;
mod from_text;
mod from_wiki;
mod light;
mod media;
mod to_docx;
mod to_epub;
mod to_html;
mod to_md;
mod to_odt;
mod to_pages;
mod to_png;
mod to_rtf;
mod to_text;

pub use from_adoc::read as from_adoc;
pub use from_docx::read as from_docx;
pub use from_epub::read as from_epub;
pub use from_html::page as from_html;
pub use from_md::read as from_md;
pub use from_odt::read as from_odt;
pub use from_org::read as from_org;
pub use from_rst::read as from_rst;
pub use from_rtf::read as from_rtf;
pub use from_text::{csv as from_csv, plain as from_text, sheet as from_sheet};
pub use from_wiki::{Wiki, read as from_wiki};
#[cfg(all(test, windows))]
pub use media::png;
pub use media::{Decode, Media, pixels};
pub use to_docx::write as to_docx;
pub use to_epub::write as to_epub;
pub use to_html::{Wish, write as to_html};
pub use to_md::write as to_md;
pub use to_odt::write as to_odt;
pub use to_pages::{Setting, write as to_pages};
pub use to_png::write as to_png;
pub use to_rtf::write as to_rtf;
pub use to_text::write as to_text;

#[derive(Default, Debug)]
pub struct Doc {
    pub title: String,
    /// The language, if the document says, and whatever else front matter has.
    pub fields: Vec<(String, String)>,
    pub blocks: Vec<Block>,
    /// The footnotes, by their number less one.
    pub notes: Vec<Vec<Block>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Paragraph(Vec<Run>),
    Heading(u8, Vec<Run>),
    Rule,
    /// The language, and the text without a line's end after the last line.
    Code(String, String),
    Quote(Vec<Block>),
    /// What it is, its title, and what is in it.
    Callout(crate::page::Callout, Vec<Run>, Vec<Block>),
    List(List),
    Table(Table),
    /// Its source stands for it where it can't be drawn.
    Diagram(Rc<Drawing>, String),
    Middle(Vec<Block>),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct List {
    /// The first number, or none for bullets.
    pub start: Option<u64>,
    /// With no room between its items.
    pub tight: bool,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Item {
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Table {
    pub aligns: Vec<Align>,
    /// The first is the header.
    pub rows: Vec<Vec<Vec<Run>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub under: bool,
    pub code: bool,
    pub mark: bool,
    pub small: bool,
    pub sup: bool,
    pub sub: bool,
}

/// A stretch of text that looks the same all through, or something in its place.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub what: What,
    pub style: Style,
    pub link: Option<Rc<str>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Text(String),
    Break,
    /// The mark of a footnote, by its number.
    Note(usize),
    Picture(Picture),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub url: String,
    pub alt: String,
    /// In pixels, where the document says.
    pub width: Option<f32>,
    /// Missing if it can't be read, as for one on the web.
    pub media: Option<Rc<Media>>,
}

impl Run {
    pub fn text(text: impl Into<String>) -> Run {
        Run::styled(text, Style::default())
    }

    pub fn styled(text: impl Into<String>, style: Style) -> Run {
        Run {
            what: What::Text(text.into()),
            style,
            link: None,
        }
    }
}

/// Only the words of some text.
pub fn words(runs: &[Run]) -> String {
    let mut out = String::new();
    for run in runs {
        match &run.what {
            What::Text(text) => out.push_str(text),
            What::Break => out.push(' '),
            What::Picture(picture) => out.push_str(&picture.alt),
            What::Note(_) => {}
        }
    }
    out
}

/// Every heading, in order, wherever it is.
pub fn headings(blocks: &[Block]) -> Vec<(u8, String)> {
    fn find(blocks: &[Block], out: &mut Vec<(u8, String)>) {
        for block in blocks {
            match block {
                Block::Heading(level, runs) => out.push((*level, words(runs))),
                Block::Quote(inner) | Block::Middle(inner) | Block::Callout(_, _, inner) => {
                    find(inner, out)
                }
                Block::List(list) => list.items.iter().for_each(|i| find(&i.blocks, out)),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    find(blocks, &mut out);
    out
}

/// Names for headings to be linked to, each once.
#[derive(Default)]
pub struct Anchors(HashMap<String, usize>);

impl Anchors {
    pub fn next(&mut self, words: &str) -> String {
        let name = crate::md::anchor(words);
        let times = self.0.entry(name.clone()).or_default();
        *times += 1;
        match *times {
            1 => name,
            n => format!("{name}-{}", n - 1),
        }
    }
}

/// What reading a document needs from around it.
pub struct Around<'a> {
    /// The document's own file, if it has one.
    pub path: Option<&'a Path>,
    /// Where notes are looked for by their names.
    pub home: &'a Path,
    pub measure: Measure<'a>,
    /// The pictures read so far, so that each is read once.
    pub pictures: RefCell<HashMap<PathBuf, Option<Rc<Media>>>>,
}

impl<'a> Around<'a> {
    pub fn new(path: Option<&'a Path>, home: &'a Path, measure: Measure<'a>) -> Self {
        Around {
            path,
            home,
            measure,
            pictures: RefCell::default(),
        }
    }

    fn media(&self, url: &str, folder: &Path) -> Option<Rc<Media>> {
        if let Some(data) = url.strip_prefix("data:") {
            return Media::inline(data).map(Rc::new);
        }
        if url.contains("://") {
            return None;
        }
        let path = folder.join(crate::file::from_link(url));
        let mut known = self.pictures.borrow_mut();
        let read = || Media::new(std::fs::read(&path).ok()?).map(Rc::new);
        known.entry(path.clone()).or_insert_with(read).clone()
    }
}

/// Text for XML, which can't have every letter.
fn xml(text: &str, out: &mut String) {
    let fine = |c: &char| !c.is_control() || matches!(c, '\t' | '\n');
    let text: String = text.chars().filter(fine).collect();
    crate::html::escape(&text, out);
}

fn escaped(text: &str) -> String {
    let mut out = String::new();
    xml(text, &mut out);
    out
}

/// Now, as documents say when they were made.
pub fn when() -> String {
    let seconds = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs());
    let (year, month, day) = crate::diagram::date((seconds / 86_400) as i64);
    let (hour, minute, second) = (seconds / 3600 % 24, seconds / 60 % 60, seconds % 60);
    format!("{year}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// How wide each column is, of what there is: more for more words, and room for a word.
fn columns(table: &Table, room: f32) -> Vec<f32> {
    let long = |runs: &Vec<Run>| {
        let text = words(runs);
        let word = text.split_whitespace().map(|w| w.chars().count()).max();
        (
            text.chars().count().min(60) as f32,
            word.unwrap_or(0).min(24) as f32,
        )
    };
    let of = |i: usize| {
        let cells = table.rows.iter().filter_map(|r| r.get(i)).map(long);
        let (all, word) = cells.fold((3f32, 3f32), |a, b| (a.0.max(b.0), a.1.max(b.1)));
        all.sqrt() * 3. + word
    };
    let parts: Vec<f32> = (0..table.aligns.len()).map(of).collect();
    let whole = parts.iter().sum::<f32>().max(1.);
    // Few and short columns needn't be spread over all of the page.
    let room = room.min(whole * room / 45.).max(1.);
    parts.iter().map(|p| p / whole * room).collect()
}

/// Puts runs together that look the same.
fn tidy(runs: Vec<Run>) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    for run in runs {
        if let (What::Text(new), Some(last)) = (&run.what, out.last_mut())
            && last.style == run.style
            && last.link == run.link
            && let What::Text(text) = &mut last.what
        {
            text.push_str(new);
            continue;
        }
        if run.what != What::Text(String::new()) {
            out.push(run);
        }
    }
    out
}

/// A paragraph of a list, as formats say it that have no lists in lists.
#[derive(Debug, Default)]
struct Entry {
    level: usize,
    start: Option<u64>,
    task: Option<bool>,
    blocks: Vec<Block>,
}

/// Lists in lists, from paragraphs that only say how deep they are.
fn nested(entries: Vec<Entry>) -> Vec<Block> {
    let mut out: Vec<List> = Vec::new();
    let mut entries = entries.into_iter().peekable();
    let base = entries.peek().map_or(0, |e| e.level);
    while let Some(entry) = entries.next() {
        let mut blocks = entry.blocks;
        let mut under = Vec::new();
        while let Some(next) = entries.next_if(|next| next.level > base) {
            under.push(next);
        }
        if !under.is_empty() {
            blocks.extend(nested(under));
        }
        let item = Item {
            task: entry.task,
            blocks,
        };
        match out.last_mut() {
            Some(list) if list.start.is_some() == entry.start.is_some() => list.items.push(item),
            _ => out.push(List {
                start: entry.start,
                tight: true,
                items: vec![item],
            }),
        }
    }
    for list in &mut out {
        let single = |item: &Item| {
            let words = |b: &&Block| !matches!(b, Block::List(_));
            item.blocks.iter().filter(words).count() < 2
        };
        list.tight = list.items.iter().all(single);
    }
    out.into_iter().map(Block::List).collect()
}

/// What a paragraph of a word processor's document is, there being no more than those.
enum Said {
    Block(Block),
    Item(Entry),
    /// It belongs to the list's item before it, if there is one.
    More(Block),
    /// A line of code.
    Code(String),
    Quote(Box<Said>),
}

/// Puts paragraphs together that make up one thing.
#[derive(Default)]
struct Gather {
    out: Vec<Block>,
    entries: Vec<Entry>,
    code: Vec<String>,
    quote: Option<Box<Gather>>,
}

impl Gather {
    fn put(&mut self, said: Said) {
        let more = matches!(said, Said::More(_));
        if !matches!(said, Said::Code(_)) && !self.code.is_empty() {
            let code = Block::Code(String::new(), std::mem::take(&mut self.code).join("\n"));
            self.out.push(code);
        }
        // A callout's name begins another one.
        let begins = match &said {
            Said::Quote(said) => match &**said {
                Said::Block(Block::Paragraph(runs)) => titled(runs).is_some(),
                _ => false,
            },
            _ => true,
        };
        if begins && let Some(quote) = self.quote.take() {
            let quote = quote.done();
            self.out
                .push(callout_of(&quote).unwrap_or(Block::Quote(quote)));
        }
        // Boxes to tick are often no list, but paragraphs that begin with one.
        let said = match said {
            Said::Block(Block::Paragraph(mut runs)) | Said::More(Block::Paragraph(mut runs)) => {
                match ticked(&mut runs) {
                    Some(on) => Said::Item(Entry {
                        level: 0,
                        start: None,
                        task: Some(on),
                        blocks: vec![Block::Paragraph(runs)],
                    }),
                    None if more => Said::More(Block::Paragraph(runs)),
                    None => Said::Block(Block::Paragraph(runs)),
                }
            }
            said => said,
        };
        if !matches!(said, Said::Item(_) | Said::More(_)) && !self.entries.is_empty() {
            self.out.extend(nested(std::mem::take(&mut self.entries)));
        }
        match said {
            Said::Item(entry) => self.entries.push(entry),
            Said::More(block) => match self.entries.last_mut() {
                Some(entry) => entry.blocks.push(block),
                None => self.out.push(block),
            },
            Said::Code(line) => self.code.push(line),
            Said::Quote(said) => self.quote.get_or_insert_default().put(*said),
            Said::Block(block) => self.out.push(block),
        }
    }

    fn done(mut self) -> Vec<Block> {
        // Ends whatever is still going on.
        self.put(Said::Block(Block::Rule));
        self.out.pop();
        self.out
    }
}

/// Makes lists of paragraphs that begin with a box to tick.
pub fn boxes(blocks: &mut Vec<Block>) {
    let mut gather = Gather::default();
    blocks.drain(..).for_each(|b| gather.put(Said::Block(b)));
    *blocks = gather.done();
}

/// Runs without the space around them, and without breaks at the end.
fn trimmed(runs: Vec<Run>) -> Vec<Run> {
    let mut runs = tidy(runs);
    let empty = |run: &Run| match &run.what {
        What::Text(text) => text.trim().is_empty(),
        what => *what == What::Break,
    };
    while runs.last().is_some_and(empty) {
        runs.pop();
    }
    let first = runs.iter().position(|r| !empty(r)).unwrap_or(0);
    runs.drain(..first);
    if let Some(What::Text(text)) = runs.first_mut().map(|r| &mut r.what) {
        *text = text.trim_start().to_owned();
    }
    if let Some(What::Text(text)) = runs.last_mut().map(|r| &mut r.what) {
        text.truncate(text.trim_end().len());
    }
    runs
}

/// Takes the bold away that all of it has, as headings and headers of tables do.
fn unbold(runs: &mut [Run]) {
    let bold = |r: &Run| r.style.bold || matches!(&r.what, What::Text(t) if t.trim().is_empty());
    if runs.iter().all(bold) {
        runs.iter_mut().for_each(|r| r.style.bold = false);
    }
}

/// Does something to every run there is.
pub fn every(blocks: &mut [Block], run: &mut dyn FnMut(&mut Run)) {
    for block in blocks {
        match block {
            Block::Paragraph(runs) | Block::Heading(_, runs) => runs.iter_mut().for_each(&mut *run),
            Block::Quote(inside) | Block::Middle(inside) => every(inside, run),
            Block::Callout(_, title, inside) => {
                title.iter_mut().for_each(&mut *run);
                every(inside, run);
            }
            Block::List(list) => {
                for item in &mut list.items {
                    every(&mut item.blocks, run);
                }
            }
            Block::Table(table) => {
                let cells = table.rows.iter_mut().flatten().flatten();
                cells.for_each(&mut *run);
            }
            Block::Rule | Block::Code(..) | Block::Diagram(..) => {}
        }
    }
}

/// Whether a font is one that code is set in.
fn is_mono(font: &str) -> bool {
    let font = font.to_lowercase();
    let names = [
        "mono",
        "courier",
        "consolas",
        "menlo",
        "monaco",
        "fira code",
        "source code",
        "cascadia",
        "lucida console",
        "inconsolata",
        "terminal",
        "fixedsys",
    ];
    names.iter().any(|n| font.contains(n))
}

/// Takes a box from the beginning of a list's item, and says whether it is ticked.
fn ticked(runs: &mut [Run]) -> Option<bool> {
    let Some(What::Text(text)) = runs.first_mut().map(|r| &mut r.what) else {
        return None;
    };
    let mut signs = [("☐", false), ("☑", true), ("☒", true), ("✓", true)].into_iter();
    let (sign, on) = signs.find(|(sign, _)| text.starts_with(sign))?;
    *text = text[sign.len()..].trim_start().to_owned();
    // The space after it can be a piece of its own.
    if text.is_empty()
        && let Some(What::Text(next)) = runs.get_mut(1).map(|r| &mut r.what)
    {
        *next = next.trim_start().to_owned();
    }
    Some(on)
}

/// Adds what is in a cell to a row, as one line.
fn put_cell(
    table: &mut Table,
    row: &mut Vec<Vec<Run>>,
    blocks: &[Block],
    align: Align,
    wide: usize,
) {
    let mut runs = Vec::new();
    for (i, block) in blocks.iter().enumerate() {
        if i > 0 {
            runs.push(Run {
                what: What::Break,
                style: Style::default(),
                link: None,
            });
        }
        from_html::lined(block.clone(), &mut runs);
    }
    let mut runs = trimmed(runs);
    if table.rows.is_empty() {
        unbold(&mut runs);
    }
    row.push(tidy(runs));
    for _ in 1..wide.min(60) {
        row.push(Vec::new());
    }
    // The header is often centered over what isn't.
    match table.rows.len() {
        0 => table.aligns.push(align),
        1 => {
            if let Some(first) = table.aligns.get_mut(row.len() - wide.clamp(1, 60)) {
                *first = align;
            }
        }
        _ => {}
    }
    while table.aligns.len() < row.len() {
        table.aligns.push(Align::None);
    }
}

/// A table, or what is in it if it is only a frame around that. `only` is what its last
/// cell has.
fn table_of(mut table: Table, only: Vec<Block>) -> Option<Block> {
    let columns = table.aligns.len();
    let cells = table.rows.iter_mut();
    cells.for_each(|r| r.resize(columns, Vec::new()));
    match (columns, table.rows.len()) {
        (0, _) | (_, 0) => None,
        (1, 1) if only.is_empty() => None,
        (1, 1) if matches!(only[..], [Block::Code(..)]) => only.into_iter().next(),
        (1, 1) => Some(callout_of(&only).unwrap_or(Block::Quote(only))),
        _ => Some(Block::Table(table)),
    }
}

/// A frame that begins with a callout's name in bold is one, as annie writes them.
fn callout_of(blocks: &[Block]) -> Option<Block> {
    let [Block::Paragraph(title), rest @ ..] = blocks else {
        return None;
    };
    Some(Block::Callout(titled(title)?, title.clone(), rest.to_vec()))
}

fn titled(title: &[Run]) -> Option<crate::page::Callout> {
    let name = words(title);
    let mut all = crate::page::Callout::ALL.into_iter();
    let is = |own: &str| own.to_lowercase() == name.trim().to_lowercase();
    all.find(|c| is(c.name()) || is(&crate::page::named(c.name())))
        .filter(|_| title.iter().all(|r| r.style.bold))
}

/// What the address of a picture begins with that came inside of a document.
pub const KEPT: &str = "kept:";

/// Makes links within a document lead to its headings, by the names that it has for them,
/// and drops those that lead nowhere.
pub fn relink(doc: &mut Doc, names: &HashMap<String, String>) {
    let mut link = |run: &mut Run| {
        if let Some(name) = run.link.as_deref().and_then(|l| l.strip_prefix('#')) {
            let to = names.get(name).map(|words| crate::md::anchor(words));
            run.link = to.map(|to| Rc::from(format!("#{to}")));
        }
    };
    every(&mut doc.blocks, &mut link);
    doc.notes.iter_mut().for_each(|n| every(n, &mut link));
}

/// The paper that a document is made for, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paper {
    pub wide: f32,
    pub tall: f32,
    pub margin: f32,
}

/// What the writers of files for word processors need besides a document.
pub struct Office<'a> {
    pub paper: Paper,
    /// Its tints color code and callouts. A light one, since these are on white paper.
    pub theme: &'a crate::theme::Theme,
    pub decode: Decode<'a>,
    pub link: &'a dyn Fn(&str) -> String,
}

impl Office<'_> {
    /// The room for text, in points.
    fn room(&self) -> f32 {
        self.paper.wide - self.paper.margin * 2.
    }

    /// A color as `RRGGBB`, on paper.
    fn color(&self, color: gpui::Hsla) -> String {
        let c = gpui::white().blend(color).to_rgb();
        let part = |v: f32| (v * 255.).round() as u8;
        format!("{:02X}{:02X}{:02X}", part(c.r), part(c.g), part(c.b))
    }

    /// A picture that any program can show, and its size in points in so much room.
    fn picture(&self, picture: &Picture, room: f32) -> Option<(Rc<Media>, f32, f32)> {
        let media = picture.media.as_ref()?.common(self.decode)?;
        let wide = (picture.width.unwrap_or(media.wide) * 0.75).min(room);
        let tall = wide * media.tall / media.wide;
        let less = (self.paper.tall * 0.7 / tall).min(1.);
        Some((media, wide * less, tall * less))
    }

    fn diagram(&self, drawing: &Drawing, room: f32) -> Option<(Rc<Media>, f32, f32)> {
        let picture = Picture {
            url: String::new(),
            alt: String::new(),
            width: None,
            media: Some(Rc::new(to_html::drawn(drawing, self.theme, self.decode)?)),
        };
        self.picture(&picture, room)
    }

    /// The code in colors: each line's pieces, with what color each has.
    fn code(&self, language: &str, text: &str) -> Vec<Vec<(String, Option<String>)>> {
        let tones = crate::code::tones(language, text.split('\n'));
        let line = |(i, line): (usize, &str)| {
            let mut out = Vec::new();
            let mut at = 0;
            for (range, tone) in tones.get(i).map_or(&[][..], |t| t) {
                out.push((line[at..range.start].to_owned(), None));
                let color = self.color(self.theme.look_of(*tone).0);
                out.push((line[range.clone()].to_owned(), Some(color)));
                at = range.end;
            }
            out.push((line[at..].to_owned(), None));
            out.retain(|(text, _)| !text.is_empty());
            out
        };
        text.split('\n').enumerate().map(line).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;

    /// Writes a document in every format, to be looked at in other programs:
    /// `ANNIE_CONVERT=folder/document.md cargo test everything`.
    #[test]
    fn everything_there_and_back() {
        use crate::export::{Format, Job, Sheet};
        let Ok(path) = std::env::var("ANNIE_CONVERT") else {
            return;
        };
        let path = PathBuf::from(path);
        let text = std::fs::read_to_string(&path).unwrap();
        for (theme, before) in [("annie-light", ""), ("annie-dark", "dark.")] {
            for format in Format::ALL {
                let job = Job {
                    format,
                    sheet: {
                        let mut sheet = Sheet::default();
                        let set = std::env::var("ANNIE_SHEET").unwrap_or_default();
                        for line in set.split(',').filter_map(|l| l.split_once('=')) {
                            sheet.read(line.0, line.1).unwrap().unwrap();
                        }
                        sheet
                    },
                    theme: Theme::named(theme).unwrap().0,
                    kind: {
                        let mut kind = crate::theme::Type::default();
                        if let Ok(font) = std::env::var("ANNIE_FONT_NAME") {
                            kind.read("font", &font).unwrap().unwrap();
                        }
                        kind
                    },
                    home: path.parent().unwrap().into(),
                    renderer: gpui::SvgRenderer::new(std::sync::Arc::new(())),
                };
                let plain = if format == Format::Plain {
                    "plain."
                } else {
                    ""
                };
                let kind = format!("{before}{plain}{}", format.ending());
                let made = job.make(&text, Some(&path), &[]).unwrap();
                std::fs::write(path.with_extension(kind), made).unwrap();
            }
        }
    }
}
