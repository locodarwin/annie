//! Pictures that are pasted or dropped, and sections that are moved.

use std::fs;
use std::io::{self, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};

use gpui::{ClipboardEntry, Context, ImageFormat, Window};

use super::{Editor, Event};
use crate::buffer::Selection;
use crate::file::to_link;
use crate::files;
use crate::lang::say;
use crate::md::Kind;
use crate::settings::Settings;

/// Something that comes to stand in the document as a link.
pub(super) enum Taken {
    Bytes(Vec<u8>, &'static str),
    File(PathBuf),
}

fn ending(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Webp => "webp",
        ImageFormat::Gif => "gif",
        ImageFormat::Svg => "svg",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Tiff => "tiff",
        ImageFormat::Ico => "ico",
        ImageFormat::Pnm => "pnm",
    }
}

/// Puts it into the folder, unless it is a file under the document's own, and says how the
/// document links to it.
fn keep(what: &Taken, document: &Path, folder: &str) -> io::Result<String> {
    let home = document.parent().unwrap_or(Path::new(""));
    let to = home.join(folder);
    let link = |path: &Path| {
        let path = path.strip_prefix(home).unwrap_or(path);
        to_link(&path.to_string_lossy().replace('\\', "/"))
    };
    match what {
        Taken::File(path) => {
            let words = path.file_stem().unwrap_or_default().to_string_lossy();
            let words = words.replace(['[', ']'], "");
            if !files::is_picture(path) {
                return Ok(format!("[{words}]({})", link(path)));
            }
            let path = match path.starts_with(home) {
                true => path.clone(),
                false => {
                    fs::create_dir_all(&to)?;
                    let name = path.file_name().unwrap_or_default();
                    let own = files::free(&to, &name.to_string_lossy());
                    io::copy(&mut fs::File::open(path)?, &mut fs::File::create_new(&own)?)?;
                    own
                }
            };
            Ok(format!("![{words}]({})", link(&path)))
        }
        Taken::Bytes(bytes, ending) => {
            fs::create_dir_all(&to)?;
            let stem = document.file_stem().unwrap_or_default().to_string_lossy();
            for n in 1.. {
                let path = to.join(format!("{stem}-{n}.{ending}"));
                match fs::File::create_new(&path) {
                    Ok(mut file) => {
                        file.write_all(bytes)?;
                        return Ok(format!("![]({})", link(&path)));
                    }
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e),
                }
            }
            unreachable!("some number is free")
        }
    }
}

impl Editor {
    /// Takes a picture or files from the clipboard. False if there is only text.
    pub(super) fn paste_files(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(item) = cx.read_from_clipboard() else {
            return false;
        };
        let mut taken = Vec::new();
        for entry in item.into_entries() {
            match entry {
                ClipboardEntry::String(text) if text.text().trim().is_empty() => {}
                ClipboardEntry::String(_) => return false,
                ClipboardEntry::Image(image) => {
                    taken.push(Taken::Bytes(image.bytes, ending(image.format)))
                }
                ClipboardEntry::ExternalPaths(paths) => {
                    let paths = paths.paths().iter().cloned();
                    taken.extend(paths.map(Taken::File));
                }
            }
        }
        !taken.is_empty() && {
            self.take(taken, window, cx);
            true
        }
    }

    /// Keeps them beside the document, away from the window's thread, and links to them.
    pub(super) fn take(&mut self, all: Vec<Taken>, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.document.read(cx);
        if document.language().is_some() {
            return;
        }
        let Some(path) = document.path.clone() else {
            let why = say!("Save this document first: its pictures are kept beside it");
            return cx.emit(Event::Say(why.into()));
        };
        let folder = cx.global::<Settings>().pictures.clone();
        let kept = cx.background_executor().spawn(async move {
            let kept = all.iter().map(|what| keep(what, &path, &folder));
            kept.collect::<io::Result<Vec<_>>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let kept = kept.await;
            let _ = this.update_in(cx, |this, window, cx| match kept {
                Ok(links) => {
                    let eol = this.document.read(cx).buffer.eol;
                    let buffer = &this.document.read(cx).buffer;
                    let line = buffer.line(buffer.line_of(this.selection.head));
                    if this.selection.is_empty() && buffer.text()[line].trim().is_empty() {
                        return this.insert_block(&links.join("\n"), window, cx);
                    }
                    let new = links.join(eol);
                    this.replace(this.selection.range(), &new, false, window, cx);
                }
                Err(e) => cx.emit(Event::Say(say!("That can't be kept here: {e}", e))),
            });
        })
        .detach();
    }

    /// Moves the section of a heading before another heading, or to the end.
    pub fn move_section(
        &mut self,
        heading: usize,
        before: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync(cx);
        let document = self.document.read(cx);
        let (buffer, markdown) = (&document.buffer, &document.markdown);
        let text = buffer.text();
        // Ones in quotes and lists are parts of those.
        let own = |at: usize| {
            let (base, block) = markdown.leaf_at(at)?;
            let level = match block.kind {
                Kind::Heading { level, .. } => level,
                _ => return None,
            };
            let start = buffer.line(buffer.line_of(at)).start;
            (start == base + block.src.start && markdown.is_top(at)).then_some((start, level))
        };
        let to = match before {
            Some(at) => own(at).map(|(start, _)| start),
            None => Some(text.len()),
        };
        let (Some((start, level)), Some(to)) = (own(heading), to) else {
            let why = say!("A heading in a quote or a list stays where it is");
            return cx.emit(Event::Say(why.into()));
        };
        let after = markdown.headings(text).into_iter();
        let mut after = after.filter(|h| h.at > heading && h.level <= level);
        let end = after.find_map(|h| own(h.at)).map_or(text.len(), |(s, _)| s);
        if (start..=end).contains(&to) {
            return;
        }
        let (changes, at) = moved(text, start..end, to, buffer.eol);
        self.edit(changes, Selection::at(at), false, window, cx);
    }
}

/// The edits that move a section, with an empty line on each side of it, and where it
/// starts then.
fn moved(
    text: &str,
    section: Range<usize>,
    to: usize,
    eol: &str,
) -> (Vec<(Range<usize>, String)>, usize) {
    let ends = |s: &str| s.trim_end_matches(['\n', '\r']).len();
    let piece = &text[section.clone()];
    let piece = &piece[..ends(piece)];
    if to < section.start {
        let cut = match section.end == text.len() {
            // What is last now ends the text as this did.
            true => ends(&text[..section.start])..section.start + piece.len(),
            false => section,
        };
        let new = format!("{piece}{eol}{eol}");
        return (vec![(to..to, new), (cut, String::new())], to);
    }
    if to < text.len() {
        let new = format!("{piece}{eol}{eol}");
        let at = to - section.len();
        return (vec![(section, String::new()), (to..to, new)], at);
    }
    let last = ends(text);
    let at = last - section.len() + eol.len() * 2;
    let new = format!("{eol}{eol}{piece}");
    (vec![(section, String::new()), (last..last, new)], at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_section_moves_whole() {
        let text = "# A\n\none\n\n# B\ntwo\n\n# C\n\nthree\n";
        let (a, b, c) = (0..10, 10..19, 19..30);
        let run = |section: &Range<usize>, to: usize| {
            let (changes, at) = moved(text, section.clone(), to, "\n");
            let mut out = text.to_owned();
            for (range, new) in changes.iter().rev() {
                out.replace_range(range.clone(), new);
            }
            assert!(out[at..].starts_with(&text[section.start..section.start + 3]));
            out
        };
        assert_eq!(run(&a, c.start), "# B\ntwo\n\n# A\n\none\n\n# C\n\nthree\n");
        assert_eq!(
            run(&a, text.len()),
            "# B\ntwo\n\n# C\n\nthree\n\n# A\n\none\n"
        );
        assert_eq!(run(&c, 0), "# C\n\nthree\n\n# A\n\none\n\n# B\ntwo\n");
        assert_eq!(run(&b, 0), "# B\ntwo\n\n# A\n\none\n\n# C\n\nthree\n");
    }
}
