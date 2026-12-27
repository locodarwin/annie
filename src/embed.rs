//! Other documents that show in place in one, as `![[note]]` and `![[note#Heading]]`.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::file::{self, Stamp};
use crate::files;
use crate::lang::say;
use crate::md::{Kind, Markdown, Notes};

/// How many can be in each other.
const DEEP: usize = 4;

pub struct Embed {
    /// Said above it.
    pub name: String,
    pub link: String,
    pub note: Result<Note, String>,
}

pub struct Note {
    pub path: PathBuf,
    pub text: String,
    pub markdown: Markdown,
    /// What of it shows.
    pub region: Range<usize>,
    pub notes: Notes,
    pub embeds: HashMap<String, Embed>,
}

/// One as it was read away from the window's thread, not parsed yet.
pub struct Found {
    name: String,
    link: String,
    note: Result<(PathBuf, Stamp, String, Vec<(String, Found)>), String>,
}

impl Found {
    /// What a document at `from` embeds with this, as files are now. `above` is what it is
    /// in already.
    pub fn read(target: &str, from: &Path, home: &Path, above: &[(PathBuf, String)]) -> Found {
        let (file, heading) = target.split_once('#').unwrap_or((target, ""));
        let mut found = Found {
            name: String::new(),
            link: target.to_owned(),
            note: Err(String::new()),
        };
        let path = match file.is_empty() {
            true => Some(from.to_owned()),
            false => files::lead(file, from.parent().unwrap_or(Path::new("")), home),
        };
        let Some(path) = path else {
            found.name = target.to_owned();
            found.note = Err(say!("There is no file {file} to show here", file));
            return found;
        };
        found.name = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into();
        found.link = file::to_link(&path.to_string_lossy());
        if !heading.is_empty() {
            found.name += " › ";
            found.name += &file::from_link(heading);
            found.link += "#";
            found.link += heading;
        }
        let here = (path.clone(), crate::md::anchor(&file::from_link(heading)));
        if above.contains(&here) {
            found.note = Err(say!("It shows itself, so it stops here").into());
            return found;
        }
        if above.len() > DEEP {
            found.note = Err(say!("Too many are in each other, so it stops here").into());
            return found;
        }
        let text = match file::read(&path) {
            Ok((text, _)) => text,
            Err(error) => {
                found.note = Err(error);
                return found;
            }
        };
        let kind = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let text = match crate::code::is_known(kind) && !crate::document::is_markdown(kind) {
            true => format!("``````{kind}\n{}\n``````\n", text.trim_end()),
            false => text,
        };
        let markdown = Markdown::new(&text);
        let mut above = above.to_vec();
        above.push(here);
        let inside = match section(&text, &markdown, heading) {
            Some(region) => region,
            None => {
                found.note = Err(say!("There is no heading {heading} in it", heading));
                return found;
            }
        };
        let mut embeds: Vec<(String, Found)> = Vec::new();
        for link in markdown.links(&text) {
            if link.picture
                && inside.contains(&link.src.start)
                && is_note(&link.url)
                && text[link.src.start..].starts_with("![[")
                && !embeds.iter().any(|(url, _)| *url == link.url)
            {
                let found = Found::read(&link.url, &path, home, &above);
                embeds.push((link.url, found));
            }
        }
        let stamp = file::stamp(&path);
        found.note = Ok((path, stamp, text, embeds));
        found
    }

    pub fn parse(self, stamps: &mut Vec<(PathBuf, Stamp)>) -> Embed {
        let heading = self.link.split_once('#').map_or("", |(_, h)| h);
        let note = self.note.map(|(path, stamp, text, embeds)| {
            stamps.push((path.clone(), stamp));
            let markdown = Markdown::new(&text);
            let embeds = embeds.into_iter();
            Note {
                region: section(&text, &markdown, heading).unwrap_or(0..0),
                notes: crate::md::notes(&text, &markdown.refs),
                embeds: embeds.map(|(url, e)| (url, e.parse(stamps))).collect(),
                path,
                text,
                markdown,
            }
        });
        Embed {
            name: self.name,
            link: self.link,
            note,
        }
    }
}

/// Whether an embed is another document, and no picture.
pub fn is_note(target: &str) -> bool {
    let file = target.split('#').next().unwrap_or("");
    !target.contains("://") && !files::is_picture(Path::new(file.trim()))
}

/// The part under a heading, or all but the front matter with none.
pub fn section(text: &str, markdown: &Markdown, heading: &str) -> Option<Range<usize>> {
    let start = |i: usize| markdown.tops.get(i).map_or(text.len(), |t| t.start);
    if heading.is_empty() {
        let front = markdown.tops.first();
        let front = front.is_some_and(|t| t.block.kind == Kind::FrontMatter);
        return Some(start(front as usize)..text.len());
    }
    let at = markdown.heading(text, &file::from_link(heading))?;
    let first = markdown.top_at(at);
    let level = |i: usize| match markdown.tops[i].block.kind {
        Kind::Heading { level, .. } => Some(level),
        _ => None,
    };
    let own = level(first).unwrap_or(6);
    let next = (first + 1..markdown.tops.len()).find(|i| level(*i).is_some_and(|l| l <= own));
    Some(start(first)..next.map_or(text.len(), start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_and_loops() {
        let text = "---\na: 1\n---\n# One\n\nx\n\n## Two\n\ny\n\n# Three\n";
        let markdown = Markdown::new(text);
        let of = |heading: &str| section(text, &markdown, heading).map(|r| &text[r]);
        assert_eq!(of("two"), Some("## Two\n\ny\n\n"));
        assert_eq!(of("One"), Some("# One\n\nx\n\n## Two\n\ny\n\n"));
        assert_eq!(of(""), Some(&text[13..]));
        assert_eq!(of("four"), None);

        let dir = std::env::temp_dir().join(format!("annie-embed-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("in")).unwrap();
        std::fs::write(dir.join("a.md"), "![[b]]\n\n![[#Own]]\n\n# Own\n\nhere\n").unwrap();
        std::fs::write(dir.join("in/b.md"), "![[a]]\n").unwrap();
        let from = dir.join("a.md");
        let above = [(from.clone(), String::new())];
        let embed = |target: &str| {
            let found = Found::read(target, &from, &dir, &above);
            found.parse(&mut Vec::new())
        };
        let b = embed("b").note.unwrap();
        assert!(
            b.embeds["a"]
                .note
                .as_ref()
                .is_err_and(|e| e.contains("itself"))
        );
        let own = embed("#Own").note.unwrap();
        assert_eq!(&own.text[own.region], "# Own\n\nhere\n");
        assert!(embed("c").note.is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
