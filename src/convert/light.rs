//! What Org, reStructuredText and AsciiDoc have in common: blocks of lines, more of them
//! further in, and signs around words.

use std::collections::HashMap;
use std::rc::Rc;

use super::{
    Block, Doc, Item, List, Picture, Run, Style, Table, What, every, tidy, trimmed, unbold,
};
use crate::file::to_link;
use crate::md::{Align, anchor};
use crate::page::Callout;

/// How far in a line begins.
pub(super) fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

pub(super) fn is_blank(line: &str) -> bool {
    line.trim().is_empty()
}

/// Where the lines end that are further in than this, with empty ones among them.
pub(super) fn under(lines: &[&str], from: usize, than: usize) -> usize {
    let mut end = from;
    for (i, line) in lines.iter().enumerate().skip(from) {
        if is_blank(line) {
            continue;
        }
        if indent(line) <= than {
            break;
        }
        end = i + 1;
    }
    end
}

/// Lines without the room that all of them have before them.
pub(super) fn dedent<'t>(lines: &[&'t str]) -> Vec<&'t str> {
    let least = lines
        .iter()
        .filter(|l| !is_blank(l))
        .map(|l| indent(l))
        .min();
    let least = least.unwrap_or(0);
    lines
        .iter()
        .map(|l| l.get(least..).unwrap_or("").trim_end())
        .collect()
}

/// Code, without the room before it and the empty lines around it.
pub(super) fn code(language: &str, lines: &[&str]) -> Block {
    let mut lines = dedent(lines);
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    let first = lines.iter().position(|l| !l.is_empty()).unwrap_or(0);
    let language = match language.to_lowercase().as_str() {
        "text" | "none" | "example" => String::new(),
        "emacs-lisp" | "elisp" => "lisp".into(),
        "shell" => "sh".into(),
        "ipython" | "python3" => "python".into(),
        language => language.to_owned(),
    };
    Block::Code(language, lines[first..].join("\n"))
}

pub(super) fn paragraph(runs: Vec<Run>) -> Option<Block> {
    let runs = trimmed(runs);
    (!runs.is_empty()).then_some(Block::Paragraph(runs))
}

pub(super) fn heading(level: usize, runs: Vec<Run>) -> Block {
    let mut runs = trimmed(runs);
    unbold(&mut runs);
    Block::Heading(level.clamp(1, 6) as u8, tidy(runs))
}

pub(super) fn list(start: Option<u64>, items: Vec<Item>) -> Block {
    let single = |item: &Item| {
        let words = |b: &&Block| !matches!(b, Block::List(_));
        item.blocks.iter().filter(words).count() < 2
    };
    Block::List(List {
        start,
        tight: items.iter().all(single),
        items,
    })
}

/// A term, and what it means: an item with the term in bold, and the rest in it.
pub(super) fn term(mut runs: Vec<Run>, means: Vec<Block>) -> Item {
    runs.iter_mut().for_each(|r| r.style.bold = true);
    let mut blocks: Vec<Block> = paragraph(runs).into_iter().collect();
    match <[Block; 1]>::try_from(means) {
        // What is short goes right after it.
        Ok([Block::Paragraph(more)]) => {
            if let Some(Block::Paragraph(runs)) = blocks.first_mut() {
                runs.push(Run::text(": "));
                runs.extend(more);
            }
        }
        Ok(one) => blocks.extend(one),
        Err(all) => blocks.extend(all),
    }
    Item { task: None, blocks }
}

/// A table whose first row is its header, or has none.
pub(super) fn table(
    mut rows: Vec<Vec<Vec<Run>>>,
    mut aligns: Vec<Align>,
    header: bool,
) -> Option<Block> {
    let columns = rows.iter().map(Vec::len).max().filter(|c| *c > 0)?;
    if !header {
        rows.insert(0, Vec::new());
    }
    rows.iter_mut().for_each(|r| r.resize(columns, Vec::new()));
    rows[0].iter_mut().for_each(|c| unbold(c));
    aligns.resize(columns, Align::None);
    Some(Block::Table(Table { aligns, rows }))
}

/// Blocks as one line, for a cell.
pub(super) fn cell(blocks: Vec<Block>) -> Vec<Run> {
    let mut runs = Vec::new();
    for (i, block) in blocks.into_iter().enumerate() {
        if i > 0 {
            runs.push(broken(Style::default()));
        }
        super::from_html::lined(block, &mut runs);
    }
    trimmed(runs)
}

pub(super) fn callout(name: &str) -> Option<Callout> {
    Some(match name.to_lowercase().as_str() {
        "note" | "info" | "seealso" | "admonition" => Callout::Note,
        "tip" | "hint" => Callout::Tip,
        "important" | "attention" => Callout::Important,
        "warning" => Callout::Warning,
        "caution" | "danger" | "error" => Callout::Caution,
        _ => return None,
    })
}

pub(super) fn called(callout: Callout, title: Option<Vec<Run>>, inside: Vec<Block>) -> Block {
    let title = title.filter(|t| !t.is_empty());
    let title = title.unwrap_or_else(|| vec![Run::text(crate::page::named(callout.name()))]);
    Block::Callout(callout, title, inside)
}

// ---- in a line

pub(super) fn is_address(text: &str) -> bool {
    ["https://", "http://", "ftp://", "mailto:", "irc://"]
        .iter()
        .any(|s| text.starts_with(s))
}

/// The address at the start of a text, without what only ends the sentence.
pub(super) fn address(text: &str) -> Option<&str> {
    let end = text.find(|c: char| c.is_whitespace() || "|<>\"[]{}`".contains(c));
    let found = text[..end.unwrap_or(text.len())]
        .trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '\'', '*', '_']);
    (is_address(found) && !found.ends_with([':', '/']) || is_address(found) && found.len() > 9)
        .then_some(found)
}

pub(super) fn broken(style: Style) -> Run {
    Run {
        what: What::Break,
        style,
        link: None,
    }
}

pub(super) fn noted(n: usize) -> Run {
    Run {
        what: What::Note(n),
        style: Style::default(),
        link: None,
    }
}

pub(super) fn picture(url: &str, alt: &str, width: Option<f32>) -> Run {
    let url = if is_address(url) {
        url.to_owned()
    } else {
        to_link(url)
    };
    Run {
        what: What::Picture(Picture {
            url,
            alt: alt.to_owned(),
            width,
            media: None,
        }),
        style: Style::default(),
        link: None,
    }
}

pub(super) fn is_picture(name: &str) -> bool {
    crate::files::is_picture(std::path::Path::new(name))
}

/// A file that a link leads to. One in the same format is markdown once it is imported too.
pub(super) fn leads(to: &str) -> String {
    if is_address(to) {
        return to.to_owned();
    }
    let (file, place) = to.split_once('#').unwrap_or((to, ""));
    let endings = [".org", ".rst", ".adoc", ".asciidoc", ".asc"];
    let bare = endings.iter().find_map(|e| file.strip_suffix(e));
    let mut out = match bare {
        Some(bare) => to_link(&format!("{bare}.md")),
        None => to_link(file),
    };
    if !place.is_empty() {
        out = format!("{out}#{}", anchor(&place.replace('_', " ")));
    }
    out
}

/// Text between two signs that stand at the outer ends of words, as in `*this one*`, and
/// how long it is with them.
pub(super) fn around<'t>(
    rest: &'t str,
    sign: &str,
    last: Option<char>,
) -> Option<(&'t str, usize)> {
    let inside = rest.strip_prefix(sign)?;
    if last.is_some_and(char::is_alphanumeric) || inside.starts_with(char::is_whitespace) {
        return None;
    }
    let mut from = 0;
    while let Some(at) = inside[from..].find(sign).map(|i| from + i) {
        let after = inside[at + sign.len()..].chars().next();
        let ends = !inside[..at].ends_with(char::is_whitespace)
            && !after.is_some_and(|c| c.is_alphanumeric() || sign.starts_with(c));
        if at > 0 && ends {
            return Some((&inside[..at], at + sign.len() * 2));
        }
        from = at + sign.len();
    }
    None
}

/// Gives every run that has no link of its own this one.
pub(super) fn linked(mut runs: Vec<Run>, to: &str) -> Vec<Run> {
    let link: Rc<str> = to.into();
    for run in &mut runs {
        run.link.get_or_insert_with(|| link.clone());
    }
    runs
}

/// Makes links to a place by its name lead to the heading there.
pub(super) fn relink(doc: &mut Doc, places: &HashMap<String, String>) {
    let mut link = |run: &mut Run| {
        if let Some(name) = run.link.as_deref().and_then(|l| l.strip_prefix('#')) {
            let words = places.get(&name.to_lowercase()).map_or(name, |w| w);
            run.link = Some(format!("#{}", anchor(words)).into());
        }
    };
    every(&mut doc.blocks, &mut link);
    doc.notes.iter_mut().for_each(|n| every(n, &mut link));
}

/// The footnotes of a document by their names. Each is read when it is first used, which is
/// what gives it its number.
#[derive(Default)]
pub(super) struct Notes {
    pub texts: HashMap<String, String>,
    pub numbers: HashMap<String, usize>,
    pub all: Vec<Vec<Block>>,
}

/// Without the room that only lines things up, for tests.
#[cfg(test)]
pub(super) fn squeezed(text: &str) -> String {
    let words = |line: &str| line.split_whitespace().collect::<Vec<_>>().join(" ");
    let lines: Vec<String> = text.split('\n').map(words).collect();
    lines.join("\n")
}
