//! Documents on their way to another format, or from one. Every format is read into the
//! same `Doc` and written from it, so that each needs to know only itself.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::diagram::{Drawing, Measure};
use crate::md::Align;

mod from_html;
mod from_md;
mod media;
mod to_docx;
mod to_epub;
mod to_html;
mod to_odt;
mod to_pages;
mod to_rtf;
mod to_text;

pub use from_md::read as from_md;
#[cfg(all(test, windows))]
pub use media::png;
pub use media::{Decode, Media, pixels};
pub use to_docx::write as to_docx;
pub use to_epub::write as to_epub;
pub use to_html::{Wish, write as to_html};
pub use to_odt::write as to_odt;
pub use to_pages::{Setting, write as to_pages};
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
                let made = job.make(&text, Some(&path), &[]);
                std::fs::write(path.with_extension(kind), made).unwrap();
            }
        }
    }
}
