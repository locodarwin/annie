//! Documents as other kinds of files: what kinds there are, on what paper, and making them.

use std::path::{Path, PathBuf};

use gpui::SvgRenderer;

use crate::commands::Command;
use crate::convert::{self, Around, Decode, Doc, Media, Office, Paper, Setting, Wish};
use crate::lang::{say, text};
use crate::pdf::{self, About, Print};
use crate::theme::{Theme, Type};
use crate::{file, files, font};

mod window;

pub use window::{Event, Exporter, Which};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Format {
    Pdf,
    Docx,
    Odt,
    Rtf,
    Epub,
    Html,
    Plain,
    Png,
    Text,
}

impl Format {
    pub const ALL: [Format; 9] = [
        Format::Pdf,
        Format::Docx,
        Format::Odt,
        Format::Rtf,
        Format::Epub,
        Format::Html,
        Format::Plain,
        Format::Png,
        Format::Text,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Format::Pdf => "PDF",
            Format::Docx => say!("Word"),
            Format::Odt => say!("OpenDocument"),
            Format::Rtf => say!("Rich text"),
            Format::Epub => "EPUB",
            Format::Html => "HTML",
            Format::Plain => say!("Bare HTML"),
            Format::Png => say!("Picture"),
            Format::Text => say!("Plain text"),
        }
    }

    fn said(self) -> &'static str {
        match self {
            Format::Pdf => say!("Pages that look the same everywhere, to send or to print."),
            Format::Docx => {
                say!("For Word and Google Docs, with real headings, lists and footnotes.")
            }
            Format::Odt => say!("For LibreOffice and others that open OpenDocument files."),
            Format::Rtf => say!("For any word processor, however old."),
            Format::Epub => {
                say!("A book for reading devices, with a part for every large heading.")
            }
            Format::Html => {
                say!("One file for a browser, with its pictures, fonts and colors in it.")
            }
            Format::Plain => say!("Only the bare tags, to put in a page of your own."),
            Format::Png => say!("One tall picture of the page, as a PNG, to show anywhere."),
            Format::Text => say!("Only the words."),
        }
    }

    pub fn ending(self) -> &'static str {
        match self {
            Format::Pdf => "pdf",
            Format::Docx => "docx",
            Format::Odt => "odt",
            Format::Rtf => "rtf",
            Format::Epub => "epub",
            Format::Html | Format::Plain => "html",
            Format::Png => "png",
            Format::Text => "txt",
        }
    }

    pub fn of(command: Command) -> Option<Format> {
        Some(match command {
            Command::ExportPdf => Format::Pdf,
            Command::ExportDocx => Format::Docx,
            Command::ExportOdt => Format::Odt,
            Command::ExportRtf => Format::Rtf,
            Command::ExportEpub => Format::Epub,
            Command::ExportHtml => Format::Html,
            Command::ExportPlain => Format::Plain,
            Command::ExportPng => Format::Png,
            Command::ExportText => Format::Text,
            _ => return None,
        })
    }

    /// Whether it has pages of some size.
    fn has_paper(self) -> bool {
        matches!(self, Format::Pdf | Format::Docx | Format::Odt | Format::Rtf)
    }
}

/// Sizes of paper: the name in the settings, the one that is shown, and points.
pub const SIZES: &[(&str, &str, f32, f32)] = &[
    ("a4", "A4", 595.28, 841.89),
    ("letter", text!("Letter"), 612., 792.),
    ("legal", text!("Legal"), 612., 1008.),
    ("a3", "A3", 841.89, 1190.55),
    ("a5", "A5", 419.53, 595.28),
];

pub const MARGINS: &[(&str, &str, f32)] = &[
    ("narrow", text!("Narrow"), 42.),
    ("normal", text!("Standard"), 68.),
    ("wide", text!("Wide"), 100.),
];

/// How exports look, as the settings have it.
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    pub paper: &'static str,
    pub landscape: bool,
    pub margins: &'static str,
    /// The number of each page at its foot, the title over the pages, a page of contents,
    /// and the headings for a reader to show beside the pages.
    pub numbers: bool,
    pub header: bool,
    pub contents: bool,
    pub bookmarks: bool,
    pub pdf_theme: String,
    /// The theme for web pages: `current` for the one on the screen, or a theme's name.
    pub html_theme: String,
}

impl Default for Sheet {
    fn default() -> Self {
        let american = ["US", "CA", "MX", "PH", "CL", "CO", "VE"];
        let region = crate::sys::region();
        Sheet {
            paper: match american.contains(&region.as_str()) {
                true => "letter",
                false => "a4",
            },
            landscape: false,
            margins: "normal",
            numbers: true,
            header: false,
            contents: false,
            bookmarks: true,
            pdf_theme: "paper".into(),
            html_theme: "current".into(),
        }
    }
}

impl Sheet {
    /// Takes a line of the settings, or says what is wrong with it; nothing if the line
    /// is about something else.
    pub fn read(&mut self, key: &str, value: &str) -> Option<Result<(), String>> {
        let named = |names: Vec<&'static str>| {
            let found = names.iter().find(|n| **n == value).copied();
            found.ok_or_else(|| say!("{key} is one of {names}", key, names = names.join(", ")))
        };
        let yes = || {
            value
                .parse()
                .map_err(|_| say!("{key} is true or false", key))
        };
        let theme = || match value == "current" || crate::theme::source(value).is_some() {
            true => Ok(value.to_owned()),
            false => Err(say!("there is no theme {value}", value)),
        };
        Some(match key {
            "paper" => named(SIZES.iter().map(|s| s.0).collect()).map(|p| self.paper = p),
            "margins" => named(MARGINS.iter().map(|m| m.0).collect()).map(|m| self.margins = m),
            "landscape" => yes().map(|on| self.landscape = on),
            "page-numbers" => yes().map(|on| self.numbers = on),
            "page-header" => yes().map(|on| self.header = on),
            "pdf-contents" => yes().map(|on| self.contents = on),
            "pdf-bookmarks" => yes().map(|on| self.bookmarks = on),
            "pdf-theme" => theme().map(|t| self.pdf_theme = t),
            "html-theme" => theme().map(|t| self.html_theme = t),
            _ => return None,
        })
    }

    pub fn size(&self) -> Paper {
        let size = SIZES
            .iter()
            .find(|s| s.0 == self.paper)
            .unwrap_or(&SIZES[0]);
        let margin = MARGINS.iter().find(|m| m.0 == self.margins);
        let (mut wide, mut tall) = (size.2, size.3);
        if self.landscape {
            std::mem::swap(&mut wide, &mut tall);
        }
        Paper {
            wide,
            tall,
            margin: margin.map_or(68., |m| m.2),
        }
    }
}

type Link<'a> = &'a dyn Fn(&str) -> String;

/// Everything that making a file takes, so that it can be done away from the window.
#[derive(Clone)]
pub struct Job {
    pub format: Format,
    pub sheet: Sheet,
    /// The theme on the screen.
    pub theme: Theme,
    /// The type as the settings have it.
    pub kind: Type,
    /// Where notes are looked for by name.
    pub home: PathBuf,
    pub renderer: SvgRenderer,
}

impl Job {
    fn theme(&self, name: &str) -> Theme {
        let mut theme = match name {
            "current" => self.theme.clone(),
            name => Theme::named(name).map_or_else(|| self.theme.clone(), |t| t.0),
        };
        theme.kind = self.kind.over(&theme.kind);
        theme
    }

    fn pages(&self, doc: &Doc, paper: Paper, decode: Decode, link: Link) -> Print {
        let setting = Setting {
            paper,
            theme: &self.theme(&self.sheet.pdf_theme),
            decode,
            link,
            numbers: self.sheet.numbers,
            header: self.sheet.header,
            contents: self.sheet.contents,
        };
        convert::to_pages(doc, &setting)
    }

    /// Reads a text as a document, for what is made of it.
    fn read<T>(
        &self,
        text: &str,
        path: Option<&Path>,
        along: &[PathBuf],
        what: impl FnOnce(&Doc, Decode, Link) -> T,
    ) -> T {
        let faces = [font::own(0), font::own(2)];
        let measure = |text: &str, size: f32, bold: bool| faces[bold as usize].wide(text, size);
        let around = Around::new(path, &self.home, &measure);
        let doc = convert::from_md(text, &around);
        let folder = path.and_then(Path::parent).unwrap_or(Path::new(""));
        let link = |url: &str| {
            let (file, place) = url.split_once('#').unwrap_or((url, ""));
            let to = crate::files::flat(&folder.join(file::from_link(file)));
            match along.contains(&to) && !file.is_empty() {
                true => {
                    let bare = file.rsplit_once('.').map_or(file, |f| f.0);
                    let hash = if place.is_empty() { "" } else { "#" };
                    format!("{bare}.{}{hash}{place}", self.format.ending())
                }
                false => url.to_owned(),
            }
        };
        let decode = |media: &Media| {
            let image = media.image()?.to_image_data(self.renderer.clone()).ok()?;
            convert::pixels(&image)
        };
        what(&doc, &decode, &link)
    }

    /// The pages of a text on some paper, for a printer.
    #[cfg(windows)]
    pub fn paged<T>(
        &self,
        text: &str,
        path: Option<&Path>,
        paper: Paper,
        what: impl FnOnce(&Print, Decode) -> T,
    ) -> T {
        self.read(text, path, &[], |doc, decode, link| {
            what(&self.pages(doc, paper, decode, link), decode)
        })
    }

    /// The file for a text. `path` is where the text is from, for its pictures; links to
    /// the documents in `along` lead to what those become.
    pub fn make(
        &self,
        text: &str,
        path: Option<&Path>,
        along: &[PathBuf],
    ) -> Result<Vec<u8>, String> {
        if self.format == Format::Plain {
            return Ok(crate::html::plain(text).into_bytes());
        }
        self.read(text, path, along, |doc, decode, link| {
            self.write(doc, decode, link)
        })
    }

    fn write(&self, doc: &Doc, decode: Decode, link: Link) -> Result<Vec<u8>, String> {
        let paper = self.theme("paper");
        let office = Office {
            paper: self.sheet.size(),
            theme: &paper,
            decode,
            link,
        };
        Ok(match self.format {
            Format::Pdf => {
                let print = self.pages(doc, office.paper, decode, link);
                let field = |name: &str| {
                    let found = doc.fields.iter().find(|f| f.0 == name);
                    found.map_or("", |f| f.1.as_str())
                };
                let about = About {
                    title: &doc.title,
                    author: field("author"),
                    language: match field("lang") {
                        "" => "en",
                        language => language,
                    },
                    bookmarks: self.sheet.bookmarks,
                };
                pdf::write(&print, &about, decode)
            }
            Format::Docx => convert::to_docx(doc, &office),
            Format::Odt => convert::to_odt(doc, &office),
            Format::Rtf => convert::to_rtf(doc, &office),
            Format::Epub => convert::to_epub(doc, &paper, decode, link),
            Format::Png => {
                let margin = 36.;
                let setting = Setting {
                    paper: Paper {
                        wide: 540.,
                        tall: f32::INFINITY,
                        margin,
                    },
                    theme: &self.theme(&self.sheet.html_theme),
                    decode,
                    link,
                    numbers: false,
                    header: false,
                    contents: false,
                };
                let print = convert::to_pages(doc, &setting);
                convert::to_png(&print, margin, decode)?
            }
            Format::Text => convert::to_text(doc).into_bytes(),
            Format::Html | Format::Plain => {
                let wish = Wish {
                    theme: &self.theme(&self.sheet.html_theme),
                    whole: true,
                    place: &|_| String::new(),
                    link,
                    book: false,
                };
                convert::to_html(doc, &wish).into_bytes()
            }
        })
    }

    /// Makes a file for each document in a folder, with the folders in it as they are.
    /// Says how many there are, and what went wrong.
    pub fn folder(&self, from: &Path, to: &Path) -> (usize, Vec<String>) {
        let mut all: Vec<PathBuf> = files::under(from, 20_000);
        all.retain(|p| {
            let ending = p.extension().map(|e| e.to_string_lossy().to_lowercase());
            ending.is_some_and(|e| crate::document::is_markdown(&e))
        });
        // What was exported before isn't exported again.
        all.retain(|p| !p.starts_with(to) || to == from);
        let mut wrong = Vec::new();
        for path in &all {
            let place = to.join(path.strip_prefix(from).unwrap_or(path));
            let place = place.with_extension(self.format.ending());
            let done = file::read(path).and_then(|(text, _)| {
                if let Some(folder) = place.parent() {
                    let made = std::fs::create_dir_all(folder);
                    made.map_err(|e| {
                        say!("{path} can't be made: {e}", path = folder.display(), e)
                    })?;
                }
                file::write(&place, &self.make(&text, Some(path), &all)?)
            });
            wrong.extend(done.err());
        }
        (all.len(), wrong)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_keeps_its_links() {
        let top = std::env::temp_dir().join(format!("annie-export-{}", std::process::id()));
        let (from, to) = (top.join("from"), top.join("to"));
        std::fs::create_dir_all(from.join("sub")).unwrap();
        let one = "# One\n\n[two](sub/two.md#here) [[Two]] [web](https://a.b/c.md) [no](no.md)";
        std::fs::write(from.join("one.md"), one).unwrap();
        std::fs::write(from.join("sub/two.md"), "# Two\n\n[back](../one.md)").unwrap();
        let job = Job {
            format: Format::Html,
            sheet: Sheet::default(),
            theme: Theme::named("annie-light").unwrap().0,
            kind: Type::default(),
            home: from.clone(),
            renderer: SvgRenderer::new(std::sync::Arc::new(())),
        };
        assert_eq!(job.folder(&from, &to), (2, vec![]));
        let read = |name| std::fs::read_to_string(to.join(name)).unwrap();
        let (one, two) = (read("one.html"), read("sub/two.html"));
        std::fs::remove_dir_all(&top).unwrap();
        for link in [
            "sub/two.html#here",
            "sub/two.html",
            "https://a.b/c.md",
            "no.md",
        ] {
            assert!(one.contains(&format!("href=\"{link}\"")), "{link} in {one}");
        }
        assert!(two.contains("href=\"../one.html\""), "{two}");
    }
}
