//! What is likely a mistake in a document: links to nothing, headings that skip a level,
//! footnotes that nothing refers to.

use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;

use crate::file;
use crate::files;
use crate::md::{Block, Kind, Markdown, fold, notes};

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub src: Range<usize>,
    pub said: String,
}

/// Looks a text over. It reads the disk, so not on the window's thread. `path` is the
/// document's own; without one, links to other files can't be told.
pub fn look(text: &str, path: Option<&Path>, home: &Path) -> Vec<Problem> {
    let markdown = Markdown::new(text);
    let mut out = Vec::new();
    let mut put = |src: Range<usize>, said: String| out.push(Problem { src, said });

    let headings = markdown.headings(text);
    let mut before = 0;
    for heading in &headings {
        if before > 0 && heading.level > before + 1 {
            let end = text[heading.at..]
                .find('\n')
                .unwrap_or(text.len() - heading.at);
            let src = heading.at..heading.at + text[heading.at..heading.at + end].trim_end().len();
            let level = heading.level;
            put(
                src,
                format!("A level {level} heading right after one of level {before}"),
            );
        }
        before = heading.level;
    }

    let used = notes(text, &markdown.refs);
    fn defined(block: &Block, base: usize, out: &mut Vec<Range<usize>>) {
        if let Kind::Footnote { label } = &block.kind {
            out.push(base + label.start..base + label.end);
        }
        block.children.iter().for_each(|c| defined(c, base, out));
    }
    let mut labels = Vec::new();
    for top in &markdown.tops {
        defined(&top.block, top.start, &mut labels);
    }
    for src in labels {
        if !used.contains_key(&fold(&text[src.start + 2..src.end - 1])) {
            let end = text[src.start..]
                .find('\n')
                .unwrap_or(text.len() - src.start);
            let whole = src.start..src.start + text[src.start..src.start + end].trim_end().len();
            put(whole, "Nothing refers to this footnote".into());
        }
    }

    let folder = path.and_then(Path::parent);
    // Where each link leads, since many go to the same file, and the headings there.
    let mut known: HashMap<String, Option<String>> = HashMap::new();
    let mut files: HashMap<String, Option<std::path::PathBuf>> = HashMap::new();
    for link in markdown.links(text) {
        let url = link.url;
        let own = |url: &str| {
            let scheme = url.split_once(':').is_some_and(|(s, _)| {
                s.len() > 1
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
            });
            scheme || url.starts_with("//")
        };
        if own(&url) || url.starts_with("[^") {
            continue;
        }
        let (name, heading) = url.split_once('#').unwrap_or((&url, ""));
        if name.is_empty() {
            let top = heading.is_empty() || heading == "top";
            if !top && markdown.heading(text, heading).is_none() {
                put(link.src, format!("There is no heading {heading} here"));
            }
            continue;
        }
        let Some(folder) = folder else { continue };
        let wrong = known.entry(url.clone()).or_insert_with(|| {
            let found = files.entry(name.to_owned()).or_insert_with(|| {
                let there = folder.join(file::from_link(name));
                let there = there.exists().then_some(there);
                there.or_else(|| files::lead(name, folder, home))
            });
            let Some(found) = found else {
                return Some(format!("There is no file {}", file::from_link(name)));
            };
            let ending = found.extension().and_then(|e| e.to_str()).unwrap_or("");
            if heading.is_empty() || !crate::document::is_markdown(ending) {
                return None;
            }
            let (text, _) = file::read(found).ok()?;
            let missing = Markdown::new(&text).heading(&text, heading).is_none();
            missing.then(|| format!("There is no heading {heading} in {name}"))
        });
        if let Some(said) = wrong {
            put(link.src, said.clone());
        }
    }
    out.sort_by_key(|p| p.src.start);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mistakes_are_found() {
        let folder = std::env::temp_dir().join(format!("annie-check-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("b c.md"), "# There\n").unwrap();
        let text = "# One\n\n### Deep\n\n[a](#one) [b](#two) [c](b%20c.md) [d](b%20c.md#there) \
                    [e](b%20c.md#not) [[b c]] [[gone]] [f](https://x.y/z.md) ![g](no.png) \
                    `[h](no.md)` [i][^1]\n\n[^1]: x\n[^2]: y\n";
        let found = look(text, Some(&folder.join("a.md")), &folder);
        std::fs::remove_dir_all(&folder).unwrap();
        let found: Vec<&str> = found.iter().map(|p| &text[p.src.clone()]).collect();
        let all = [
            "[b](#two)",
            "[e](b%20c.md#not)",
            "[[gone]]",
            "![g](no.png)",
            "[^2]: y",
        ];
        assert!(found[0].ends_with("Deep"));
        assert_eq!(found[1..], all);
    }
}
