//! What the notes in a folder say of each other: their links, and their tags.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{EntityId, SharedString};

use crate::file::{self, Stamp};
use crate::files::{self, flat};
use crate::md::{self, Block, Flow, Inline, Kind, Markdown, Span, inlines};
use crate::relink::is_elsewhere;
use crate::search::{Hit, hit};
use crate::{colors, document};

const LARGEST: u64 = 4_000_000;

/// What a note was read from.
#[derive(Clone, PartialEq)]
pub enum Seen {
    File(Stamp),
    /// It is open, and may have more in it than its file.
    Open(EntityId, usize),
}

pub struct Note {
    seen: Seen,
    /// The path in each link, without the heading.
    links: Vec<(String, Hit)>,
    tags: Vec<(String, Hit)>,
}

/// The notes as they were last read, so that only what changed is read again.
pub type Notes = HashMap<PathBuf, Arc<Note>>;

/// A note that is open: its path, what it is seen as, and its text unless that is known.
pub type Open = (PathBuf, Seen, Option<String>);

#[derive(Clone)]
pub struct Found {
    pub path: PathBuf,
    /// The file, as it is listed.
    pub file: SharedString,
    pub hit: Hit,
}

/// What is listed under a file or a tag.
pub struct Group {
    pub name: SharedString,
    pub found: Vec<Found>,
}

/// A tag in the text of a paragraph.
fn tags_in(text: &str, src: Range<usize>, out: &mut Vec<(Range<usize>, String)>) {
    let mut from = src.start;
    while let Some(at) = text[from..src.end].find('#').map(|i| from + i) {
        from = at + 1;
        let before = text[..at].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || matches!(c, '#' | '/' | '&' | '_' | '\\'))
        {
            continue;
        }
        let rest = &text[from..src.end];
        let sign = |c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '/'));
        let name = &rest[..rest.find(sign).unwrap_or(rest.len())];
        let name = name.trim_end_matches(['-', '/']);
        // `#12` is an issue, and `#c4602f` a color.
        let hex = name.contains(|c: char| c.is_ascii_digit())
            && !colors::within(&text[at..from + name.len()], true).is_empty();
        if name.contains(char::is_alphabetic) && !hex {
            from += name.len();
            out.push((at..from, name.to_owned()));
        }
    }
}

/// Every tag in a note, in its text and in its front matter.
fn tags(markdown: &Markdown, text: &str) -> Vec<(Range<usize>, String)> {
    type Out = Vec<(Range<usize>, String)>;
    fn take(nodes: &[Inline], text: &str, out: &mut Out) {
        // `#one_two` is several pieces of text, since a mark could have been in it.
        let mut whole: Option<Range<usize>> = None;
        for node in nodes {
            let more = node.span == Span::Text;
            match &mut whole {
                Some(range) if more && range.end == node.src.start => {
                    range.end = node.src.end;
                    continue;
                }
                _ => {}
            }
            if let Some(range) = whole.take() {
                tags_in(text, range, out);
            }
            match node.span {
                Span::Text => whole = Some(node.src.clone()),
                Span::Emphasis | Span::Strong | Span::Strike => take(&node.children, text, out),
                _ => {}
            }
        }
        if let Some(range) = whole {
            tags_in(text, range, out);
        }
    }
    fn find(block: &Block, base: usize, text: &str, refs: &md::Refs, out: &mut Out) {
        match &block.kind {
            Kind::Paragraph | Kind::Heading { .. } => {
                let flow = Flow::new(text, base, &block.lines);
                take(&inlines(&flow, refs), text, out);
            }
            Kind::Table { .. } => {
                for (_, line) in block.lines.iter().enumerate().filter(|(i, _)| *i != 1) {
                    let from = base + line.src.start;
                    for cell in md::cells(&text[from..base + line.src.end]) {
                        let flow = Flow::cell(text, from + cell.start..from + cell.end);
                        take(&inlines(&flow, refs), text, out);
                    }
                }
            }
            Kind::FrontMatter => front(text, base + block.src.start..base + block.src.end, out),
            _ => {}
        }
        for child in &block.children {
            find(child, base, text, refs, out);
        }
    }
    let mut out = Vec::new();
    for top in &markdown.tops {
        find(&top.block, top.start, text, &markdown.refs, &mut out);
    }
    out
}

/// `tags: [one, two]`, `tags: one two`, or a line with a dash for each.
fn front(text: &str, src: Range<usize>, out: &mut Vec<(Range<usize>, String)>) {
    let mut within = false;
    let mut at = src.start;
    for line in text[src].split_inclusive('\n') {
        let start = at;
        at += line.len();
        let bare = line.trim();
        let value = if within && bare.starts_with("- ") {
            &bare[2..]
        } else {
            let named = bare.split_once(':');
            let named = named.filter(|(name, _)| {
                name.eq_ignore_ascii_case("tags") || name.eq_ignore_ascii_case("tag")
            });
            within = named.is_some() && !line.starts_with(char::is_whitespace);
            match named.filter(|_| within) {
                Some((_, after)) => after,
                None => continue,
            }
        };
        let value = value.trim().trim_start_matches('[').trim_end_matches(']');
        let apart: fn(char) -> bool = match value.contains(',') {
            true => |c| c == ',',
            false => char::is_whitespace,
        };
        for tag in value.split(apart) {
            let tag = tag.trim().trim_matches(['"', '\'']).trim_start_matches('#');
            if !tag.is_empty() {
                // It is a part of the line, so this is how far into it.
                let from = start + (tag.as_ptr() as usize - line.as_ptr() as usize);
                out.push((from..from + tag.len(), tag.to_owned()));
            }
        }
    }
}

/// Whether a note was read as it is now.
pub fn known(notes: &Notes, path: &Path, seen: &Seen) -> bool {
    notes.get(path).is_some_and(|note| note.seen == *seen)
}

fn read(text: &str, seen: Seen) -> Note {
    let markdown = Markdown::new(text);
    let hits = |mut found: Vec<(Range<usize>, String)>| {
        found.sort_by_key(|(src, _)| src.start);
        let (mut line, mut counted) = (0, 0);
        let hits = found.into_iter().map(|(src, name)| {
            line += text[counted..src.start].matches('\n').count();
            counted = src.start;
            (name, hit(text, src, line))
        });
        hits.collect()
    };
    let links = markdown.links(text).into_iter().filter_map(|link| {
        let name = link.url.split('#').next().unwrap_or("");
        let leads = !name.is_empty() && !is_elsewhere(name);
        leads.then(|| (link.src, file::from_link(name)))
    });
    Note {
        links: hits(links.collect()),
        tags: hits(tags(&markdown, text)),
        seen,
    }
}

/// Reads what changed in a folder's notes since they were last read. Gives the other files
/// in it too, which links can lead to.
pub fn gather(folder: &Path, old: &Notes, open: Vec<Open>) -> (Notes, Vec<PathBuf>) {
    let files = files::under(folder, 20_000);
    let mut notes = Notes::new();
    for (path, seen, text) in open {
        let known = old.get(&path).filter(|note| note.seen == seen).cloned();
        let note = known.or_else(|| Some(Arc::new(read(&text?, seen))));
        notes.extend(note.map(|note| (path, note)));
    }
    for path in &files {
        let ending = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if notes.contains_key(path) || !document::is_markdown(ending) {
            continue;
        }
        let stamp = file::stamp(path);
        let seen = Seen::File(stamp);
        let known = old.get(path).filter(|note| note.seen == seen).cloned();
        let note = known.or_else(|| {
            stamp.filter(|(_, size)| *size < LARGEST)?;
            Some(Arc::new(read(&file::read(path).ok()?.0, seen)))
        });
        notes.extend(note.map(|note| (path.clone(), note)));
    }
    (notes, files)
}

/// The notes in the order that they are listed in.
fn sorted<'a>(notes: &'a Notes, folder: &Path) -> Vec<(&'a PathBuf, String, &'a Note)> {
    let named = |(path, note): (&'a PathBuf, &'a Arc<Note>)| {
        let name = path.strip_prefix(folder).unwrap_or(path);
        (path, name.to_string_lossy().into_owned(), &**note)
    };
    let mut all: Vec<_> = notes.iter().map(named).collect();
    all.sort_by_cached_key(|(_, name, _)| files::natural(name));
    all
}

/// Which notes link to a file, and where.
pub fn linking(notes: &Notes, files: &[PathBuf], folder: &Path, target: &Path) -> Vec<Group> {
    let lower = |name: Option<&std::ffi::OsStr>| name.map(|n| n.to_string_lossy().to_lowercase());
    let named = |path: &Path, name: &str| {
        let is = |n: Option<String>| n.is_some_and(|n| n == name);
        is(lower(path.file_stem())) || is(lower(path.file_name()))
    };
    let leads = |link: &str, from: &Path| {
        let at = flat(&from.parent().unwrap_or(from).join(link));
        if at == target {
            return true;
        }
        let note = at.with_added_extension("md");
        if note == target {
            return !at.is_file();
        }
        // By its name alone, unless a file beside it has that name.
        let name = link.to_lowercase();
        !link.contains(['/', '\\'])
            && named(target, &name)
            && !at.is_file()
            && !note.is_file()
            && files.iter().find(|f| named(f, &name)).map(|f| &**f) == Some(target)
    };
    let mut groups = Vec::new();
    for (path, name, note) in sorted(notes, folder) {
        let hits = note.links.iter().filter(|(link, _)| leads(link, path));
        let name = SharedString::from(name);
        let found: Vec<Found> = hits
            .map(|(_, hit)| Found {
                path: path.clone(),
                file: name.clone(),
                hit: hit.clone(),
            })
            .collect();
        if path != target && !found.is_empty() {
            groups.push(Group { name, found });
        }
    }
    groups
}

/// Every tag in the folder, and where it is.
pub fn tagged(notes: &Notes, folder: &Path) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut places: HashMap<String, usize> = HashMap::new();
    for (path, _, note) in sorted(notes, folder) {
        let file = path.file_stem().unwrap_or_default().to_string_lossy();
        let file = SharedString::from(file.into_owned());
        for (tag, hit) in &note.tags {
            // However it is written, it is the same one.
            let at = *places.entry(tag.to_lowercase()).or_insert_with(|| {
                groups.push(Group {
                    name: tag.clone().into(),
                    found: Vec::new(),
                });
                groups.len() - 1
            });
            groups[at].found.push(Found {
                path: path.clone(),
                file: file.clone(),
                hit: hit.clone(),
            });
        }
    }
    groups.sort_by_cached_key(|group| files::natural(&group.name));
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_found_where_they_are_meant() {
        let text = "---\ntitle: x\ntags: [one, \"two b\"]\n---\n# #Head\n\nA #tag, (#a/b-c) and *#my_own_one*. Not a#b, #12, #c4602f,\n\
                    `#code`, [#link](x#y), \\#no, https://a.b/#c or &#35;.\n\n| #cell |\n|--|\n";
        let found = tags(&Markdown::new(text), text);
        let names: Vec<&str> = found.iter().map(|(_, name)| &**name).collect();
        let all = ["one", "two b", "Head", "tag", "a/b-c", "my_own_one", "cell"];
        assert_eq!(names, all);
        assert!(
            found
                .iter()
                .all(|(src, name)| text[src.clone()].ends_with(name.as_str()))
        );
        let text = "---\nTags:\n  - x y\n  - '#z'\nother:\n  - no\n---\n";
        let found = tags(&Markdown::new(text), text);
        let names: Vec<&str> = found.iter().map(|(_, name)| &**name).collect();
        assert_eq!(names, ["x", "y", "z"]);
    }

    #[test]
    fn links_lead_back() {
        let home = std::env::temp_dir().join(format!("annie-notes-{}", std::process::id()));
        std::fs::create_dir_all(home.join("in")).unwrap();
        let put = |name: &str, text: &str| std::fs::write(home.join(name), text).unwrap();
        put("b c.md", "[[b c]]");
        put(
            "a.md",
            "x\n[x](b%20c.md#h) [[B C|y]] [z](in/b%20c.md) [w](https://x.y/b%20c.md)",
        );
        put("in/b c.md", "");
        put("in/d.md", "[[b c]] [up](../b%20c)");
        let (notes, files) = gather(&home, &Notes::new(), Vec::new());
        let to = |name: &str| -> Vec<(String, usize)> {
            let groups = linking(&notes, &files, &home, &home.join(name));
            groups
                .iter()
                .map(|g| (g.name.replace('\\', "/"), g.found.len()))
                .collect()
        };
        assert_eq!(to("b c.md"), [("a.md".into(), 2), ("in/d.md".into(), 1)]);
        assert_eq!(to("in/b c.md"), [("a.md".into(), 1), ("in/d.md".into(), 1)]);
        std::fs::remove_dir_all(&home).unwrap();
    }
}
