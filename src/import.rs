//! Other formats as markdown: files, which become documents beside them, and what is pasted.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::convert::{self, Around, Block, Doc, KEPT, Picture, Style, What, Wiki};
use crate::file;
use crate::files;
use crate::lang::say;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Docx,
    Odt,
    Rtf,
    Epub,
    Html,
    Table,
    Wiki(Wiki),
    Adoc,
    Org,
    Rst,
    Text,
}

impl Kind {
    pub fn of(path: &Path) -> Option<Kind> {
        let ending = path.extension()?.to_string_lossy().to_lowercase();
        Some(match ending.as_str() {
            "docx" | "docm" | "dotx" => Kind::Docx,
            "odt" | "ott" | "fodt" => Kind::Odt,
            "rtf" => Kind::Rtf,
            "epub" => Kind::Epub,
            "html" | "htm" | "xhtml" => Kind::Html,
            "csv" | "tsv" | "tab" => Kind::Table,
            "wiki" | "mediawiki" | "mw" | "wikitext" => Kind::Wiki(Wiki::Media),
            "dokuwiki" | "doku" => Kind::Wiki(Wiki::Doku),
            "adoc" | "asciidoc" | "asc" => Kind::Adoc,
            "org" => Kind::Org,
            "rst" | "rest" => Kind::Rst,
            "txt" | "text" => Kind::Text,
            _ => return None,
        })
    }

    /// It can't be opened as text, so opening it is importing it.
    pub fn is_closed(self) -> bool {
        matches!(self, Kind::Docx | Kind::Odt | Kind::Epub | Kind::Rtf)
    }
}

/// Makes a markdown document of a file, beside it and under its name, and never over
/// another. Its pictures go into `pictures`, a folder there.
pub fn file(from: &Path, pictures: &str) -> Result<PathBuf, String> {
    let name = from.file_name().unwrap_or_default().to_string_lossy();
    let kind = Kind::of(from).ok_or(say!("annie can't import files like {name}", name))?;
    let data = fs::read(from).map_err(|e| say!("{name} can't be read: {e}", name, e))?;
    let text = || match file::decode(&data) {
        Some((text, _)) => text,
        None => String::from_utf8_lossy(&data).into_owned(),
    };
    let doc = match kind {
        Kind::Docx => convert::from_docx(&data),
        Kind::Odt => convert::from_odt(&data),
        Kind::Rtf => convert::from_rtf(&data),
        Kind::Epub => convert::from_epub(&data),
        Kind::Html => Some(web(&text(), from.parent())),
        Kind::Table => Some(convert::from_csv(&text())),
        Kind::Wiki(wiki) => Some(convert::from_wiki(&text(), wiki)),
        Kind::Adoc => Some(convert::from_adoc(&text())),
        Kind::Org => Some(convert::from_org(&text())),
        Kind::Rst => Some(convert::from_rst(&text())),
        Kind::Text => Some(convert::from_text(&text())),
    };
    let mut doc = doc.ok_or(say!("{name} is damaged, or not what its ending says", name))?;
    if doc.blocks.is_empty() {
        return Err(say!(
            "There is nothing in {name} that annie can import",
            name
        ));
    }
    mend(&mut doc);
    let folder = from.parent().unwrap_or(Path::new(""));
    let stem = from.file_stem().unwrap_or_default().to_string_lossy();
    let path = files::free(folder, &format!("{stem}.md"));
    // There can be many, which would bury everything else that is there.
    let pictures = if pictures.is_empty() {
        "pictures"
    } else {
        pictures
    };
    let keeper = Keeper::new(&path, pictures);
    let mut text = String::new();
    if !doc.fields.is_empty() {
        text += "---\n";
        for (name, value) in &doc.fields {
            let value = value.replace('\n', " ");
            let plain = !value.contains([':', '#', '"', '\'', '[', '{', '&', '*', '!', '|', '>'])
                && value.starts_with(char::is_alphanumeric);
            text += &match plain {
                true => format!("{name}: {value}\n"),
                false => format!("{name}: {value:?}\n"),
            };
        }
        text += "---\n\n";
    }
    text += &convert::to_md(&doc, &|picture| keeper.place(picture));
    file::write(&path, text.as_bytes())?;
    Ok(path)
}

fn web(html: &str, folder: Option<&Path>) -> Doc {
    let measure = |_: &str, _: f32, _: bool| 0.;
    let around = Around::new(None, Path::new(""), &measure);
    let page = convert::from_html(
        html,
        &around,
        folder.unwrap_or(Path::new("")),
        folder.is_some(),
    );
    let mut doc = Doc {
        title: page.title,
        blocks: page.blocks,
        notes: page.notes,
        ..Doc::default()
    };
    convert::relink(&mut doc, &page.names);
    code(&mut doc.blocks);
    convert::boxes(&mut doc.blocks);
    doc
}

/// Lines that are all in a font for code are a block of it.
fn code(blocks: &mut Vec<Block>) {
    let lines = |block: &Block| {
        let Block::Paragraph(runs) = block else {
            return None;
        };
        let mut out = String::new();
        for run in runs {
            match &run.what {
                What::Text(text) if run.style.code || text.trim().is_empty() => out += text,
                What::Break => out.push('\n'),
                _ => return None,
            }
        }
        Some(out.replace('\u{A0}', " "))
    };
    let mut out: Vec<Block> = Vec::new();
    let mut open: Vec<Block> = Vec::new();
    let end = |open: &mut Vec<Block>, out: &mut Vec<Block>| {
        let text: Vec<String> = open.iter().filter_map(lines).collect();
        let text = text.join("\n");
        match text.contains('\n') {
            true => out.push(Block::Code(String::new(), text)),
            false => out.append(open),
        }
        open.clear();
    };
    for block in blocks.drain(..) {
        match lines(&block) {
            Some(_) => open.push(block),
            None => {
                end(&mut open, &mut out);
                out.push(block);
            }
        }
    }
    end(&mut open, &mut out);
    *blocks = out;
}

/// Takes away what is there only by the way other programs work.
fn mend(doc: &mut Doc) {
    let mut run = |run: &mut convert::Run| {
        // Links are underlined as it is, and pictures as wide as they are.
        run.style.under &= run.link.is_none();
        if let What::Picture(picture) = &mut run.what
            && let (Some(wide), Some(media)) = (picture.width, &picture.media)
            && (wide - media.wide).abs() < 2.
        {
            picture.width = None;
        }
        // Spaces that keep words together are mostly there by accident.
        if let What::Text(text) = &mut run.what
            && text.contains('\u{A0}')
        {
            *text = text.replace('\u{A0}', " ");
        }
    };
    convert::every(&mut doc.blocks, &mut run);
    doc.notes
        .iter_mut()
        .for_each(|n| convert::every(n, &mut run));
}

/// Puts pictures that came inside of something into a folder beside the document.
struct Keeper<'a> {
    document: &'a Path,
    folder: &'a str,
    known: RefCell<HashMap<String, String>>,
}

impl<'a> Keeper<'a> {
    fn new(document: &'a Path, folder: &'a str) -> Self {
        Keeper {
            document,
            folder,
            known: RefCell::default(),
        }
    }

    /// The address of a picture, once it is where it can stay.
    fn place(&self, picture: &Picture) -> String {
        let url = picture.url.as_str();
        let own = url.starts_with(KEPT) || url.starts_with("data:");
        let Some(media) = picture.media.as_ref().filter(|_| own) else {
            return match own {
                true => String::new(),
                false => url
                    .replace(' ', "%20")
                    .replace('(', "%28")
                    .replace(')', "%29"),
            };
        };
        // The same picture can be there many times. Rich text has no names for them.
        let key = format!("{url:.200} {} {:?}", media.data.len(), media.data.get(..64));
        if let Some(link) = self.known.borrow().get(&key) {
            return link.clone();
        }
        let ending = if media.kind == "jpeg" {
            "jpg"
        } else {
            media.kind
        };
        let link = self.keep(&media.data, ending).unwrap_or_default();
        self.known.borrow_mut().insert(key, link.clone());
        link
    }

    fn keep(&self, data: &[u8], ending: &str) -> Option<String> {
        let home = self.document.parent()?;
        let folder = home.join(self.folder);
        fs::create_dir_all(&folder).ok()?;
        let stem = self.document.file_stem()?.to_string_lossy();
        for n in 1.. {
            let path = folder.join(format!("{stem}-{n}.{ending}"));
            match fs::File::create_new(&path) {
                Ok(mut file) => {
                    file.write_all(data).ok()?;
                    let path = path.strip_prefix(home).unwrap_or(&path);
                    let path = path.to_string_lossy().replace('\\', "/");
                    return Some(file::to_link(&path));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(_) => return None,
            }
        }
        None
    }
}

/// What was copied on a page or in a word processor, as markdown. None if it is best pasted
/// as the plain text that comes with it: it has no formatting, or it is code.
pub fn pasted(html: &str, text: &str, document: Option<&Path>, pictures: &str) -> Option<String> {
    let mut doc = web(html, None);
    mend(&mut doc);
    // Editors and terminals say with it how it looks, and that is all.
    let head: String = html.chars().take(1500).collect::<String>().to_lowercase();
    let look = head.replace(' ', "");
    if look.contains("white-space:pre;") && look.contains("font-family") && !look.contains("docs-")
    {
        return None;
    }
    let plain = |block: &Block| match block {
        Block::Paragraph(runs) => {
            let bare = |r: &convert::Run| {
                r.style == Style::default()
                    && r.link.is_none()
                    && matches!(r.what, What::Text(_) | What::Break)
            };
            runs.iter().all(bare)
        }
        Block::Code(..) => true,
        _ => false,
    };
    if doc.blocks.iter().all(plain) {
        return None;
    }
    if let [Block::Table(_)] = doc.blocks[..]
        && let Some(table) = convert::from_sheet(text)
    {
        doc.blocks = vec![table];
    }
    // Word has its pictures in files of its own, for as long as the clipboard lasts.
    let none = Path::new("");
    let keeper = Keeper::new(document.unwrap_or(none), pictures);
    let place = |picture: &Picture| {
        let path = picture.url.strip_prefix("file://").map(|path| {
            let path = file::from_link(path);
            let windows = path.as_bytes().get(2) == Some(&b':');
            PathBuf::from(if windows { path[1..].to_owned() } else { path })
        });
        let kept = document.and(path).and_then(|path| {
            let ending = path.extension()?.to_string_lossy().to_lowercase();
            keeper.keep(&fs::read(&path).ok()?, &ending)
        });
        kept.unwrap_or_else(|| match document {
            None if picture.media.is_some() => String::new(),
            _ => keeper.place(picture),
        })
    };
    let made = convert::to_md(&doc, &place);
    Some(made.trim_end().to_owned())
}

/// Cells that were copied from a spreadsheet, as a table.
pub fn sheet(text: &str) -> Option<String> {
    let doc = Doc {
        blocks: vec![convert::from_sheet(text)?],
        ..Doc::default()
    };
    Some(
        convert::to_md(&doc, &|_| String::new())
            .trim_end()
            .to_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paste(html: &str) -> String {
        pasted(html, "", None, "pictures").unwrap_or("(plain)".into())
    }

    #[test]
    fn what_is_pasted() {
        let word = "<p class=MsoNormal>One <b>two</b></p>\
            <p class=MsoListParagraphCxSpFirst style='text-indent:-.25in;mso-list:l0 level1 lfo1'>\
            <![if !supportLists]><span style='mso-list:Ignore'>·<span>&nbsp;&nbsp; </span></span>\
            <![endif]>First</p>\n<p class=MsoListParagraph style='mso-list:l0 level2 lfo1'>\
            <span style='mso-list:Ignore'>1.<span>&nbsp; </span></span>Inner</p>\
            <p class=MsoNormal>End</p>";
        assert_eq!(paste(word), "One **two**\n\n- First\n  1. Inner\n\nEnd");
        let docs = "<meta charset='utf-8'><b style=\"font-weight:normal;\" id=\"docs-internal-guid-1\">\
            <h2 dir=\"ltr\"><span style=\"font-weight:400\">Title</span></h2><ul>\
            <li dir=\"ltr\"><p dir=\"ltr\" role=\"presentation\"><span>a</span></p></li>\
            <li dir=\"ltr\"><p dir=\"ltr\" role=\"presentation\">\
            <span style=\"font-weight:700\">b</span></p></li></ul></b>";
        assert_eq!(paste(docs), "## Title\n\n- a\n- **b**");
        assert_eq!(
            paste("<meta charset='utf-8'><span>only words</span>"),
            "(plain)"
        );
        let code = "<div style=\"color: #ccc;font-family: 'Fira Code';white-space: pre;\"><div>\
            <span>let</span></div></div>";
        assert_eq!(paste(code), "(plain)");
        assert_eq!(
            paste("a <a href=\"https://x.y/\">link</a>"),
            "a [link](https://x.y/)"
        );
        assert_eq!(
            sheet("Name\tAmount\r\nA|b\t12.50\r\n").as_deref(),
            Some("| Name | Amount |\n| ---- | -----: |\n| A\\|b |  12.50 |")
        );
        assert_eq!(sheet("a\tb"), None);
        assert_eq!(sheet("\tif x:\n\t\ty\n"), None);
    }

    /// Imports files, to be looked at: `ANNIE_IMPORT=file,file cargo test imports_files`.
    #[test]
    fn imports_files() {
        let Ok(all) = std::env::var("ANNIE_IMPORT") else {
            return;
        };
        for path in all.split(',').map(PathBuf::from) {
            println!("{path:?}: {:?}", file(&path, "pictures"));
        }
    }

    /// Imports every file of a folder, to look at what comes out:
    /// `ANNIE_IMPORT=folder cargo test every_file`.
    #[test]
    fn every_file_of_a_folder() {
        let Ok(folder) = std::env::var("ANNIE_IMPORT") else {
            return;
        };
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if super::Kind::of(&path).is_none() {
                continue;
            }
            let begun = std::time::Instant::now();
            let made = super::file(&path, "pictures");
            let took = begun.elapsed().as_millis();
            if took > 200 || made.is_err() {
                println!("{} {took} ms {made:?}", path.display());
            }
        }
    }
}
