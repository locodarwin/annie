//! Links that follow a file or a folder when it gets another name or place: those in other
//! documents that lead there, and those out of the documents that went along.

use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::file;
use crate::files::{self, between, flat};
use crate::md::{Address, Markdown};
use crate::versions;

/// What went from one path to another. It is there already.
#[derive(Clone)]
pub struct Move {
    pub from: PathBuf,
    pub to: PathBuf,
    /// Where notes are looked up by name alone.
    pub home: PathBuf,
}

/// Whether an address is one on the web, for mail and the like, and leads to no file here.
pub fn is_elsewhere(url: &str) -> bool {
    let scheme = url.split_once(':').is_some_and(|(s, _)| {
        s.len() > 1
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
    });
    scheme || url.starts_with("//")
}

/// A path that is under one folder, under another.
fn carried(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(from).ok()?;
    Some(match rest.as_os_str().is_empty() {
        true => to.to_owned(),
        false => to.join(rest),
    })
}

impl Move {
    /// Whether anything in the text can have to do with it, without reading it as markdown.
    fn may_matter(&self, text: &str, path: &Path) -> bool {
        let name = self.from.file_stem().unwrap_or_default().to_string_lossy();
        path.starts_with(&self.to)
            || file::from_link(text)
                .to_lowercase()
                .contains(&name.to_lowercase())
    }

    /// The changes to a document's text, whose own path is what it is now.
    pub fn changes(&self, text: &str, path: &Path) -> Vec<(Range<usize>, String)> {
        if !self.may_matter(text, path) {
            return Vec::new();
        }
        let before = carried(path, &self.to, &self.from).unwrap_or(path.to_owned());
        let (Some(old), Some(new)) = (before.parent(), path.parent()) else {
            return Vec::new();
        };
        let addresses = Markdown::new(text).addresses(text);
        let change = |address: Address| {
            let raw = &text[address.src.clone()];
            let new = self.renamed(&address, raw, old, new)?;
            (new != raw).then_some((address.src, new))
        };
        let mut out: Vec<_> = addresses.into_iter().filter_map(change).collect();
        out.sort_by_key(|(src, _)| src.start);
        out.dedup_by_key(|(src, _)| src.start);
        out
    }

    /// What an address in a document that was in `old` and is in `new` has to be now.
    fn renamed(&self, address: &Address, raw: &str, old: &Path, new: &Path) -> Option<String> {
        if is_elsewhere(&address.url) {
            return None;
        }
        let (name, heading) = match address.url.split_once('#') {
            Some((name, heading)) => (name, Some(heading)),
            None => (&*address.url, None),
        };
        let name = file::from_link(name);
        if name.is_empty() {
            return None;
        }
        let absolute = Path::new(&name).is_absolute();
        let went = |path: &Path| carried(path, &self.from, &self.to);
        let here = |path: &PathBuf| path.exists();
        // Without its ending, a note is found too.
        let note = |path: &Path| path.with_added_extension("md");
        let target = flat(&old.join(&name));
        let now = [(target.clone(), false), (note(&target), true)]
            .into_iter()
            .map(|(path, short)| (went(&path).unwrap_or(path), short))
            .find(|(path, _)| here(path));
        let link = match now {
            Some((now, short)) => {
                let same = flat(&new.join(&name));
                if same == now || short && note(&same) == now {
                    return None;
                }
                let alone = now
                    .file_stem()
                    .filter(|_| address.wiki && !name.contains('/'));
                let alone = alone.map(|n| n.to_string_lossy().into_owned());
                let found = |n: &String| files::lead(n, new, &self.home).as_ref() == Some(&now);
                match alone.filter(|n| short && found(n)) {
                    Some(name) => name,
                    None => {
                        let mut link = match absolute {
                            true => now.to_string_lossy().into_owned(),
                            false => between(new, &now),
                        };
                        if short && let Some(cut) = link.strip_suffix(".md") {
                            link.truncate(cut.len());
                        }
                        if name.starts_with("./") && !link.starts_with("..") {
                            link.insert_str(0, "./");
                        }
                        link
                    }
                }
            }
            // By its name alone, from anywhere.
            None if !name.contains(['/', '\\']) => {
                let is = |n: Option<&std::ffi::OsStr>| {
                    n.is_some_and(|n| n.to_string_lossy().to_lowercase() == name.to_lowercase())
                };
                let short = is(self.from.file_stem());
                if !(short || is(self.from.file_name())) || !self.to.is_file() {
                    return None;
                }
                // Another of that name takes its place, or it still has it.
                if files::lead(&name, new, &self.home).is_some() {
                    return None;
                }
                let name = match short {
                    true => self.to.file_stem(),
                    false => self.to.file_name(),
                };
                name?.to_string_lossy().into_owned()
            }
            None => return None,
        };
        let end = heading.map(|heading| {
            let end = format!("#{heading}");
            match raw.trim_end_matches('>').ends_with(&end) {
                true => end,
                false => format!("#{}", file::to_link(heading)),
            }
        });
        let end = end.unwrap_or_default();
        let bare = |link: &str| {
            let mut out = String::new();
            for c in link.chars() {
                match c {
                    '%' | '#' | '?' | '|' | '[' | ']' | '<' | '>' => {
                        out += &format!("%{:02X}", c as u32)
                    }
                    c => out.push(c),
                }
            }
            out
        };
        Some(match raw.starts_with('<') {
            true => format!("<{}{end}>", bare(&link)),
            false if address.wiki => bare(&link) + &end,
            false => file::to_link(&link).replace('"', "%22") + &end,
        })
    }

    /// Changes the documents in the folder, except for those that are open. Says how many
    /// it changed, and what went wrong.
    pub fn rewrite(&self, open: &[PathBuf], keeping: bool) -> (usize, Option<String>) {
        let (mut count, mut wrong) = (0, None);
        for path in files::under(&self.home, 20_000) {
            let ending = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if !crate::document::is_markdown(ending) || open.contains(&path) {
                continue;
            }
            let stamp = file::stamp(&path);
            let Ok((mut text, encoding)) = file::read(&path) else {
                continue;
            };
            let changes = self.changes(&text, &path);
            if changes.is_empty() {
                continue;
            }
            for (range, new) in changes.into_iter().rev() {
                text.replace_range(range, &new);
            }
            // Somebody else was faster.
            if file::stamp(&path) != stamp {
                continue;
            }
            match versions::save(&path, &text, encoding, keeping) {
                Ok(_) => count += 1,
                Err(error) => wrong = Some(error),
            }
        }
        (count, wrong)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_follow() {
        let home = std::env::temp_dir().join(format!("annie-relink-{}", std::process::id()));
        std::fs::create_dir_all(home.join("in/deep")).unwrap();
        let put = |name: &str, text: &str| std::fs::write(home.join(name), text).unwrap();
        put("b c.md", "");
        put("other.md", "");
        put("in/pic.png", "");
        let go = |from: &str, to: &str| {
            std::fs::rename(home.join(from), home.join(to)).unwrap();
            Move {
                from: home.join(from),
                to: home.join(to),
                home: home.clone(),
            }
        };
        let changed = |moved: &Move, text: &str, path: &str| {
            let mut out = text.to_owned();
            for (range, new) in moved.changes(text, &home.join(path)).into_iter().rev() {
                out.replace_range(range, &new);
            }
            out
        };
        let all = "[x](b%20c.md \"b c.md\") [y](<b c.md#one two>) [[b c]] [[B C#h|b c]] `[b c](b%20c.md)`\n\
                   [z](./b%20c#h) [[b c.md]] [w](https://x.y/b%20c.md) <a href=\"b%20c.md\">b c</a> [r]\n\n\
                   > [r]: b%20c.md 'title'\n\n| [t](b%20c.md) |\n|--|\n";
        let moved = go("b c.md", "in/d (e).md");
        let new = "[x](in/d%20%28e%29.md \"b c.md\") [y](<in/d (e).md#one two>) [[d (e)]] [[d (e)#h|b c]] `[b c](b%20c.md)`\n\
                   [z](./in/d%20%28e%29#h) [[in/d (e).md]] [w](https://x.y/b%20c.md) <a href=\"in/d%20%28e%29.md\">b c</a> [r]\n\n\
                   > [r]: in/d%20%28e%29.md 'title'\n\n| [t](in/d%20%28e%29.md) |\n|--|\n";
        assert_eq!(changed(&moved, all, "a.md"), new);
        // The other way, all is as it was.
        let own = changed(
            &moved,
            "[o](other.md) ![p](in/pic.png) [s](#s)",
            "in/d (e).md",
        );
        assert_eq!(own, "[o](../other.md) ![p](pic.png) [s](#s)");
        // A folder with a document and what it shows, seen from outside and from within.
        put("in/b.md", "");
        let moved = go("in", "on");
        let text = "![p](in/pic.png) [[b]] [b](in/b.md) [gone](in/gone.md)";
        let new = "![p](on/pic.png) [[b]] [b](on/b.md) [gone](in/gone.md)";
        assert_eq!(changed(&moved, text, "a.md"), new);
        let text = "![p](pic.png) [o](../other.md) [[other]]";
        assert_eq!(changed(&moved, text, "on/b.md"), text);
        std::fs::remove_dir_all(&home).unwrap();
    }
}
