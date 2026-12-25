//! From wiki text: MediaWiki's, which Wikipedia is written in, and DokuWiki's.

use std::rc::Rc;

use super::{Block, Doc, Entry, Picture, Run, Style, Table, What, nested, tidy, trimmed, unbold};
use crate::file::to_link;
use crate::md::{Align, entities};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Wiki {
    Media,
    Doku,
}

struct Reader {
    wiki: Wiki,
    notes: Vec<Vec<Block>>,
    /// The notes that have a name, to be used again.
    named: Vec<(String, usize)>,
}

pub fn read(text: &str, wiki: Wiki) -> Doc {
    let text = text.replace("\r\n", "\n");
    let mut reader = Reader {
        wiki,
        notes: Vec::new(),
        named: Vec::new(),
    };
    // Comments can go over several lines.
    let text = match wiki {
        Wiki::Media => without(&text, "<!--", "-->"),
        // Plugins that only say how it looks.
        Wiki::Doku => ["WRAP", "wrap", "HTML", "html"]
            .iter()
            .fold(text, |text, name| {
                without(&text, &format!("<{name}"), ">").replace(&format!("</{name}>"), "")
            }),
    };
    Doc {
        blocks: reader.blocks(&text),
        notes: reader.notes,
        ..Doc::default()
    }
}

/// A text without what is between two marks.
fn without(text: &str, open: &str, close: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(open) {
        out += &rest[..at];
        rest = match rest[at..].find(close) {
            Some(end) => &rest[at + end + close.len()..],
            None => "",
        };
    }
    out + rest
}

/// What a tag at the start of a text holds: its own words, what is in it, and how long all
/// of it is.
fn tagged<'t>(text: &'t str, name: &str) -> Option<(&'t str, &'t str, usize)> {
    let rest = text.strip_prefix('<')?;
    let named = rest.get(..name.len())?.eq_ignore_ascii_case(name);
    let rest = rest.get(name.len()..).filter(|_| named)?;
    if !rest.starts_with(['>', ' ', '/', '\n']) {
        return None;
    }
    let end = rest.find('>')?;
    let inside = &rest[end + 1..];
    let from = text.len() - inside.len();
    if rest[..end].ends_with('/') {
        return Some((rest[..end - 1].trim(), "", from));
    }
    let close = format!("</{name}>");
    let small = inside.to_ascii_lowercase();
    let mut to = small.find(&close)?;
    // The same can be in it.
    let same = format!("<{name}");
    let mut at = 0;
    while let Some(next) = small[at..to].find(&same).map(|n| at + n + same.len()) {
        at = next;
        if small[at..].starts_with(['>', ' ', '\n']) {
            let after = to + close.len();
            to = after + small[after..].find(&close)?;
        }
    }
    Some((rest[..end].trim(), &inside[..to], from + to + close.len()))
}

/// The end of something that can have the same in it: `{{a {{b}} c}}`.
fn paired(text: &str, open: &str, close: &str) -> Option<usize> {
    let (mut at, mut depth) = (0, 0);
    while at < text.len() {
        if text[at..].starts_with(open) {
            depth += 1;
            at += open.len();
        } else if text[at..].starts_with(close) {
            depth -= 1;
            at += close.len();
            if depth == 0 {
                return Some(at);
            }
        } else {
            at += text[at..].chars().next().map_or(1, char::len_utf8);
        }
    }
    None
}

/// Splits at a sign that isn't in brackets of any kind.
fn split<'t>(text: &'t str, sign: &str) -> Vec<&'t str> {
    let (mut out, mut from, mut at, mut depth) = (Vec::new(), 0, 0, 0i32);
    while at < text.len() {
        let rest = &text[at..];
        if ["[[", "{{"].iter().any(|b| rest.starts_with(b)) {
            depth += 1;
            at += 2;
        } else if ["]]", "}}"].iter().any(|b| rest.starts_with(b)) {
            depth -= 1;
            at += 2;
        } else if depth <= 0 && rest.starts_with(sign) {
            out.push(&text[from..at]);
            at += sign.len();
            from = at;
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    out.push(&text[from..]);
    out
}

fn picture(name: &str) -> bool {
    crate::files::is_picture(std::path::Path::new(name))
}

impl Reader {
    fn blocks(&mut self, text: &str) -> Vec<Block> {
        let mut out = Vec::new();
        let mut paragraph = String::new();
        let mut entries: Vec<Entry> = Vec::new();
        let mut quote = String::new();
        let mut rest = text;
        while !rest.is_empty() {
            let line = rest.split('\n').next().unwrap_or("");
            let next = &rest[(line.len() + 1).min(rest.len())..];
            // What a line can be that isn't a paragraph's, and how much of the text it takes.
            let found = self.special(rest, line);
            let entry = self.entry(line);
            let quoted = line.strip_prefix('>').filter(|_| self.wiki == Wiki::Doku);
            // A footnote can go on after an empty line.
            let count = |s: &str| paragraph.matches(s).count();
            let open = match self.wiki {
                Wiki::Doku => count("((") > count("))") && rest.contains("))"),
                Wiki::Media => {
                    let last = paragraph.rfind("<ref").map(|at| &paragraph[at..]);
                    let open = |t: &str| {
                        let alone = t.split('>').next().is_some_and(|t| t.ends_with('/'));
                        !alone && !t.starts_with("<references") && !t.contains("</ref>")
                    };
                    last.is_some_and(open) && rest.contains("</ref>")
                }
            };
            if open {
                paragraph += line;
                paragraph.push('\n');
                rest = next;
                continue;
            }
            let ends = found.is_some() || entry.is_some() || quoted.is_some();
            if (ends || line.trim().is_empty()) && !paragraph.is_empty() {
                let runs = trimmed(self.inline(&std::mem::take(&mut paragraph)));
                // Pictures and headings begin on lines of their own, but so do words.
                if !runs.is_empty() {
                    out.push(Block::Paragraph(runs));
                }
            }
            if entry.is_none() && !entries.is_empty() {
                out.extend(nested(std::mem::take(&mut entries)));
            }
            if quoted.is_none() && !quote.is_empty() {
                let inside = self.blocks(&std::mem::take(&mut quote));
                out.push(Block::Quote(inside));
            }
            if let Some((blocks, len)) = found {
                out.extend(blocks);
                rest = &rest[len.min(rest.len())..];
                rest = rest.strip_prefix('\n').unwrap_or(rest);
                continue;
            }
            if let Some(entry) = entry {
                // The same item goes on, as with a term and what it means.
                entries.extend(entry);
            } else if let Some(line) = quoted {
                quote += line.strip_prefix(' ').unwrap_or(line);
                quote.push('\n');
            } else if !line.trim().is_empty() {
                paragraph += line.trim_start();
                paragraph.push('\n');
            }
            rest = next;
        }
        if !paragraph.is_empty() {
            let runs = trimmed(self.inline(&paragraph));
            if !runs.is_empty() {
                out.push(Block::Paragraph(runs));
            }
        }
        out.extend(nested(entries));
        if !quote.is_empty() {
            let inside = self.blocks(&quote);
            out.push(Block::Quote(inside));
        }
        out
    }

    /// What begins with this line and isn't a paragraph, a list or a quote.
    fn special(&mut self, rest: &str, line: &str) -> Option<(Vec<Block>, usize)> {
        let whole = line.trim();
        let lead = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        // ---- headings
        let signs = whole.len() - whole.trim_start_matches('=').len();
        let after = whole.len() - whole.trim_end_matches('=').len();
        if signs > 0 && after > 0 && whole.len() > signs + after {
            let count = signs.min(after).min(6);
            let level = match self.wiki {
                Wiki::Media => count,
                Wiki::Doku if count < 2 => 0,
                Wiki::Doku => 7 - count,
            };
            if level > 0 {
                let mut runs = trimmed(self.inline(whole[signs..whole.len() - after].trim()));
                unbold(&mut runs);
                let heading = Block::Heading(level as u8, tidy(runs));
                return Some((vec![heading], line.len()));
            }
        }
        if whole.len() >= 4 && whole.chars().all(|c| c == '-') {
            return Some((vec![Block::Rule], line.len()));
        }
        // ---- code
        for name in ["syntaxhighlight", "source", "pre", "code", "file"] {
            let of = match self.wiki {
                Wiki::Media => name != "file",
                Wiki::Doku => matches!(name, "code" | "file"),
            };
            let Some((said, inside, len)) = tagged(&rest[lead..], name).filter(|_| of) else {
                continue;
            };
            let tail = rest[lead + len..].split('\n').next().unwrap_or("");
            if !tail.trim().is_empty() || name == "code" && !inside.contains('\n') {
                continue;
            }
            let language = match self.wiki {
                Wiki::Doku => said.split_whitespace().next().filter(|l| *l != "-"),
                Wiki::Media => said
                    .split_whitespace()
                    .find_map(|p| p.strip_prefix("lang=")),
            };
            let language = language.unwrap_or("").trim_matches(['"', '\'']);
            let text = inside.strip_prefix('\n').unwrap_or(inside).trim_end();
            let text = if name == "pre" {
                entities(text)
            } else {
                text.to_owned()
            };
            let code = Block::Code(language.to_owned(), text);
            return Some((vec![code], lead + len + tail.len()));
        }
        if self.wiki == Wiki::Media && whole.starts_with('<') {
            for name in ["blockquote", "div", "center", "ol", "ul", "details"] {
                let Some((said, inside, len)) = tagged(&rest[lead..], name) else {
                    continue;
                };
                let blocks = match name {
                    "blockquote" => vec![Block::Quote(self.blocks(inside))],
                    "ol" | "ul" => {
                        let start = said.split("start=").nth(1).unwrap_or("1");
                        let start = start.trim_matches(['"', '\'']).split(['"', '\'', ' ']);
                        let start = start.into_iter().next().and_then(|s| s.parse().ok());
                        let start = (name == "ol").then(|| start.unwrap_or(1));
                        nested(self.items(inside, start))
                    }
                    _ => {
                        let inside = inside.replace("<summary>", "\'\'\'");
                        self.blocks(&inside.replace("</summary>", "\'\'\'\n\n"))
                    }
                };
                return Some((blocks, lead + len));
            }
        }
        let entry = matches!(line.trim_start().bytes().next(), Some(b'*' | b'-'));
        let spaces = match self.wiki {
            Wiki::Media => line.starts_with(' ') && !whole.starts_with("{|"),
            Wiki::Doku => line.starts_with("  ") && !entry,
        };
        if spaces && !whole.is_empty() {
            let width = if self.wiki == Wiki::Media { 1 } else { 2 };
            let more = |l: &&str| l.starts_with(&"  "[..width]);
            let lines: Vec<&str> = rest.split('\n').take_while(more).collect();
            let len = lines.iter().map(|l| l.len() + 1).sum::<usize>() - 1;
            let text = lines.iter().map(|l| l[width..].trim_end());
            let code = text.collect::<Vec<_>>().join("\n");
            return Some((vec![Block::Code(String::new(), code)], len));
        }
        // ---- tables
        if self.wiki == Wiki::Media && whole.starts_with("{|") {
            let len = lead + paired(&rest[lead..], "{|", "|}")?;
            let table = self.media_table(&rest[lead + 2..len - 2]);
            return Some((table.map(Block::Table).into_iter().collect(), len));
        }
        if self.wiki == Wiki::Doku && whole.starts_with(['|', '^']) {
            let more = |l: &&str| l.trim_start().starts_with(['|', '^']);
            let lines: Vec<&str> = rest.split('\n').take_while(more).collect();
            let len = lines.iter().map(|l| l.len() + 1).sum::<usize>() - 1;
            let table = self.doku_table(&lines);
            return Some((vec![Block::Table(table)], len));
        }
        // ---- what isn't shown, and what only a wiki can fill in
        let said = whole.starts_with("__") && whole.ends_with("__") && whole.len() > 5;
        let upper = |s: &str| s.chars().all(|c| c.is_uppercase());
        let silent = match self.wiki {
            Wiki::Media => said && upper(whole.trim_matches('_')),
            Wiki::Doku => whole.starts_with("~~") && whole.ends_with("~~") && whole.len() > 4,
        };
        if silent {
            return Some((Vec::new(), line.len()));
        }
        if self.wiki == Wiki::Media && whole.starts_with("{{") {
            let len = lead + paired(&rest[lead..], "{{", "}}")?;
            let tail = rest[len..].split('\n').next().unwrap_or("");
            if tail.trim().is_empty() {
                let text = rest[lead..len].to_owned();
                let inside = &text[2..text.len() - 2];
                if is_silent(inside) {
                    return Some((Vec::new(), len + tail.len()));
                }
                if let Some(said) = self.template(inside) {
                    let runs = trimmed(self.inline(&said));
                    return Some((vec![Block::Paragraph(runs)], len + tail.len()));
                }
                let kept = Block::Code("wiki".into(), text);
                return Some((vec![kept], len + tail.len()));
            }
        }
        None
    }

    /// The items of a list that is written in HTML.
    fn items(&mut self, inside: &str, start: Option<u64>) -> Vec<Entry> {
        let mut out = Vec::new();
        let mut rest = inside;
        while let Some(at) = rest.find("<li") {
            rest = &rest[at..];
            let Some((_, words, len)) = tagged(rest, "li") else {
                break;
            };
            let words = words.replace("<p>", "\n\n").replace("</p>", "\n\n");
            out.push(Entry {
                level: 0,
                start,
                task: None,
                blocks: self.blocks(words.trim()),
            });
            rest = &rest[len..];
        }
        out
    }

    /// An item of a list.
    fn entry(&mut self, line: &str) -> Option<Vec<Entry>> {
        let entry = |level, number: bool, runs| Entry {
            level,
            start: number.then_some(1),
            task: None,
            blocks: vec![Block::Paragraph(runs)],
        };
        if self.wiki == Wiki::Doku {
            let words = line.trim_start_matches([' ', '\t']);
            let lead = line[..line.len() - words.len()].replace('\t', "  ").len();
            let number = words.starts_with('-');
            if lead < 2 || !words.starts_with(['*', '-']) {
                return None;
            }
            let mut runs = trimmed(self.inline(&words[1..]));
            let task = super::ticked(&mut runs);
            let mut entry = entry(lead / 2 - 1, number, runs);
            entry.task = task;
            return Some(vec![entry]);
        }
        let words = line.trim_start_matches(['*', '#', ':', ';']);
        let signs = &line[..line.len() - words.len()];
        let last = signs.chars().last()?;
        let level = signs.len() - 1;
        if last == ';' {
            // A term, with what it means after a colon.
            let (term, means) = words.split_once(" : ").unwrap_or((words, ""));
            let mut runs = trimmed(self.inline(term));
            runs.iter_mut().for_each(|r| r.style.bold = true);
            let mut all = vec![entry(level, false, runs)];
            if !means.is_empty() {
                let means = trimmed(self.inline(means));
                all.push(entry(level + 1, false, means));
            }
            return Some(all);
        }
        let mut runs = trimmed(self.inline(words));
        let task = super::ticked(&mut runs);
        let mut entry = entry(level, last == '#', runs);
        entry.task = task;
        Some(vec![entry])
    }

    fn media_table(&mut self, text: &str) -> Option<Table> {
        let mut table = Table::default();
        let mut row: Vec<Vec<Run>> = Vec::new();
        let mut cell: Option<String> = None;
        let mut depth = 0;
        // Tables within tables go into the cell as they are.
        for line in text.split('\n').skip(1).chain(["|-"]) {
            let words = line.trim_start();
            if words.starts_with("{|") {
                depth += 1;
            }
            let inside = depth > 0;
            if words.starts_with("|}") {
                depth -= 1;
            }
            if inside || !words.starts_with(['|', '!']) {
                if let Some(cell) = &mut cell {
                    cell.push('\n');
                    cell.push_str(line);
                }
                continue;
            }
            if let Some(cell) = cell.take() {
                self.media_cell(&cell, &mut row, &mut table.aligns);
            }
            if words.starts_with("|-") {
                if !row.is_empty() {
                    table.rows.push(std::mem::take(&mut row));
                }
            } else if !words.starts_with("|+") {
                let sign = if words.starts_with('!') { "!!" } else { "||" };
                let mut cells: Vec<&str> = split(&words[1..], sign);
                if sign == "!!" {
                    cells = cells.iter().flat_map(|c| split(c, "||")).collect();
                }
                let last = cells.pop();
                for cell in cells {
                    self.media_cell(cell, &mut row, &mut table.aligns);
                }
                cell = last.map(str::to_owned);
            }
        }
        let columns = table.rows.iter().map(Vec::len).max()?;
        table.aligns.resize(columns, Align::None);
        table
            .rows
            .iter_mut()
            .for_each(|r| r.resize(columns, Vec::new()));
        Some(table)
    }

    fn media_cell(&mut self, text: &str, row: &mut Vec<Vec<Run>>, aligns: &mut Vec<Align>) {
        // Before a single bar is how the cell looks.
        let parts = split(text, "|");
        let text = match parts[..] {
            [look, ..] if parts.len() > 1 && look.contains('=') => {
                let look = look.replace(' ', "");
                let is = |side| look.contains(&format!("align:{side}"));
                aligns.resize(aligns.len().max(row.len() + 1), Align::None);
                aligns[row.len()] = match (is("right"), is("center")) {
                    (true, _) => Align::Right,
                    (_, true) => Align::Center,
                    _ => aligns[row.len()],
                };
                &text[parts[0].len() + 1..]
            }
            _ => text,
        };
        let mut runs = Vec::new();
        for (i, block) in self.blocks(text.trim()).into_iter().enumerate() {
            if i > 0 {
                runs.push(Run {
                    what: What::Break,
                    style: Style::default(),
                    link: None,
                });
            }
            super::from_html::lined(block, &mut runs);
        }
        let mut runs = trimmed(runs);
        unbold(&mut runs);
        row.push(tidy(runs));
    }

    fn doku_table(&mut self, lines: &[&str]) -> Table {
        let mut table = Table::default();
        for line in lines {
            let line = line.trim();
            let mut row = Vec::new();
            let line = line.strip_suffix(['|', '^']).unwrap_or(line);
            let mut ends = split(line, "|");
            ends = ends.iter().flat_map(|c| split(c, "^")).collect();
            for (i, cell) in ends.iter().skip(1).enumerate() {
                // Room on a side pushes the text to the other.
                let (left, right) = (cell.starts_with("  "), cell.ends_with("  "));
                let align = match (left, right) {
                    (true, true) if !cell.trim().is_empty() => Align::Center,
                    (true, false) => Align::Right,
                    _ => Align::None,
                };
                if table.aligns.len() <= i {
                    table.aligns.push(align);
                } else if table.aligns[i] == Align::None {
                    table.aligns[i] = align;
                }
                let text = if cell.trim() == ":::" {
                    ""
                } else {
                    cell.trim()
                };
                let mut runs = trimmed(self.inline(text));
                unbold(&mut runs);
                row.push(tidy(runs));
            }
            table.rows.push(row);
        }
        let columns = table.aligns.len();
        table
            .rows
            .iter_mut()
            .for_each(|r| r.resize(columns, Vec::new()));
        table
    }

    // ---- in a line

    fn inline(&mut self, text: &str) -> Vec<Run> {
        let mut out = Vec::new();
        self.line(text, Style::default(), None, &mut out);
        out
    }

    fn line(&mut self, text: &str, outer: Style, link: Option<Rc<str>>, out: &mut Vec<Run>) {
        let mut style = outer;
        let mut said = String::new();
        let mut at = 0;
        let flush = |said: &mut String, style: Style, out: &mut Vec<Run>| {
            if !said.is_empty() {
                let what = What::Text(entities(&std::mem::take(said)));
                let link = link.clone();
                out.push(Run { what, style, link });
            }
        };
        while at < text.len() {
            let rest = &text[at..];
            let found = self.mark(rest, text[..at].chars().last(), &mut style, outer);
            if let Some((len, before, runs)) = found {
                flush(&mut said, before, out);
                let own = runs.into_iter().map(|mut run| {
                    run.link = run.link.or_else(|| link.clone());
                    run
                });
                out.extend(own);
                at += len;
                continue;
            }
            let c = rest.chars().next().unwrap_or(' ');
            said.push(if c == '\n' { ' ' } else { c });
            at += c.len_utf8();
        }
        flush(&mut said, style, out);
    }

    /// A mark at the start of a text: how long it is, what the text before it looked like,
    /// and what it puts there.
    fn mark(
        &mut self,
        rest: &str,
        last: Option<char>,
        style: &mut Style,
        outer: Style,
    ) -> Option<(usize, Style, Vec<Run>)> {
        let before = *style;
        // Only at these can anything begin.
        let first = rest.bytes().next()?;
        if !b"'[{<*/_\\(%h~".contains(&first) {
            return None;
        }
        let inner = |reader: &mut Self, text: &str, style: Style, link: Option<Rc<str>>| {
            let mut out = Vec::new();
            reader.line(text, style, link, &mut out);
            out
        };
        // ---- tags, which both have
        if first == b'<' {
            for (name, look) in [
                (
                    "s",
                    Style {
                        strike: true,
                        ..before
                    },
                ),
                (
                    "del",
                    Style {
                        strike: true,
                        ..before
                    },
                ),
                (
                    "strike",
                    Style {
                        strike: true,
                        ..before
                    },
                ),
                (
                    "u",
                    Style {
                        under: true,
                        ..before
                    },
                ),
                (
                    "ins",
                    Style {
                        under: true,
                        ..before
                    },
                ),
                (
                    "sub",
                    Style {
                        sub: true,
                        ..before
                    },
                ),
                (
                    "sup",
                    Style {
                        sup: true,
                        ..before
                    },
                ),
                (
                    "small",
                    Style {
                        small: true,
                        ..before
                    },
                ),
                (
                    "b",
                    Style {
                        bold: true,
                        ..before
                    },
                ),
                (
                    "strong",
                    Style {
                        bold: true,
                        ..before
                    },
                ),
                (
                    "i",
                    Style {
                        italic: true,
                        ..before
                    },
                ),
                (
                    "em",
                    Style {
                        italic: true,
                        ..before
                    },
                ),
                (
                    "mark",
                    Style {
                        mark: true,
                        ..before
                    },
                ),
                ("big", before),
                ("span", before),
                ("div", before),
                ("center", before),
                ("p", before),
            ] {
                if let Some((_, inside, len)) = tagged(rest, name) {
                    return Some((len, before, inner(self, inside, look, None)));
                }
            }
            if let Some((said, inside, len)) = tagged(rest, "ref") {
                let run = self.reference(said, inside);
                return Some((len, before, vec![run]));
            }
            if let Some((_, _, len)) = tagged(rest, "references") {
                return Some((len, before, Vec::new()));
            }
            for name in [
                "code",
                "tt",
                "kbd",
                "syntaxhighlight",
                "file",
                "math",
                "pre",
            ] {
                if let Some((_, inside, len)) = tagged(rest, name) {
                    let code = Style {
                        code: true,
                        ..before
                    };
                    return Some((len, before, vec![Run::styled(entities(inside), code)]));
                }
            }
            if let Some((_, inside, len)) = tagged(rest, "nowiki") {
                return Some((len, before, vec![Run::styled(entities(inside), before)]));
            }
            let br = rest.get(..3).filter(|t| t.eq_ignore_ascii_case("<br"))?;
            let end = rest[br.len()..].find('>')?;
            if rest[br.len()..br.len() + end]
                .trim_matches([' ', '/'])
                .is_empty()
            {
                return Some((br.len() + end + 1, before, vec![broken(before)]));
            }
            return None;
        }
        match self.wiki {
            Wiki::Media => {
                if let Some(quotes) = rest.strip_prefix("''") {
                    let count = 2 + quotes.len() - quotes.trim_start_matches('\'').len();
                    let count = match count {
                        4 => 3,
                        n => n.min(5),
                    };
                    if count != 3 {
                        style.italic = !style.italic;
                    }
                    if count != 2 {
                        style.bold = !style.bold;
                    }
                    return Some((count, before, Vec::new()));
                }
                if rest.starts_with("[[") {
                    let len = paired(rest, "[[", "]]")?;
                    let mut runs = self.media_link(&rest[2..len - 2], before);
                    // Letters right after it belong to it: `[[river]]s`.
                    let more = &rest[len..];
                    let end = more.find(|c: char| !c.is_lowercase()).unwrap_or(more.len());
                    let more = match runs.last_mut() {
                        Some(run) if run.link.is_some() => match &mut run.what {
                            What::Text(text) => {
                                text.push_str(&more[..end]);
                                end
                            }
                            _ => 0,
                        },
                        _ => 0,
                    };
                    return Some((len + more, before, runs));
                }
                if rest.starts_with("{{") {
                    let len = paired(rest, "{{", "}}")?;
                    let template = &rest[2..len - 2];
                    if is_silent(template) {
                        return Some((len, before, Vec::new()));
                    }
                    if let Some(said) = self.template(template) {
                        return Some((len, before, inner(self, &said, before, None)));
                    }
                    let code = Style {
                        code: true,
                        ..before
                    };
                    return Some((len, before, vec![Run::styled(&rest[..len], code)]));
                }
                if first == b'[' {
                    let end = rest.find(']')?;
                    let inside = &rest[1..end];
                    if !is_address(inside) {
                        return None;
                    }
                    let (to, words) = inside.split_once(' ').unwrap_or((inside, inside));
                    let runs = inner(self, words, before, Some(to.into()));
                    return Some((end + 1, before, runs));
                }
            }
            Wiki::Doku => {
                let code = Style {
                    code: true,
                    ..before
                };
                if let Some(inside) = rest.strip_prefix("%%") {
                    let end = inside.find("%%")?;
                    let text = Run::styled(&inside[..end], before);
                    return Some((end + 4, before, vec![text]));
                }
                if let Some(inside) = rest.strip_prefix("''") {
                    let end = inside.find("''")?;
                    let text = inside[..end].replace("%%", "");
                    return Some((end + 4, before, vec![Run::styled(text, code)]));
                }
                if let Some(after) = rest.strip_prefix("\\\\")
                    && (after.is_empty() || after.starts_with([' ', '\n', '\t']))
                {
                    let len = 2 + !after.is_empty() as usize;
                    return Some((len, before, vec![broken(before)]));
                }
                if rest.starts_with("((") {
                    let len = paired(rest, "((", "))")?;
                    let note = self.blocks(&rest[2..len - 2]);
                    self.notes.push(note);
                    return Some((len, before, vec![noted(self.notes.len())]));
                }
                if rest.starts_with("[[") {
                    let len = 2 + rest.find("]]")?;
                    let runs = self.doku_link(&rest[2..len - 2], before);
                    return Some((len, before, runs));
                }
                if rest.starts_with("{{") {
                    let len = 2 + rest.find("}}")?;
                    let picture = self.doku_picture(&rest[2..len - 2], before);
                    return Some((len, before, vec![picture]));
                }
                for (mark, on) in [("**", 0), ("//", 1), ("__", 2)] {
                    if !rest.starts_with(mark) || mark == "//" && last == Some(':') {
                        continue;
                    }
                    let (now, was) = match on {
                        0 => (&mut style.bold, outer.bold),
                        1 => (&mut style.italic, outer.italic),
                        _ => (&mut style.under, outer.under),
                    };
                    // It has to end somewhere to be one.
                    if *now == was && !rest[2..].contains(mark) {
                        continue;
                    }
                    *now = !*now;
                    return Some((2, before, Vec::new()));
                }
            }
        }
        if first == b'h' && !last.is_some_and(char::is_alphanumeric) && is_address(rest) {
            let end = rest.find(|c: char| c.is_whitespace() || "|]}<>\"".contains(c));
            let address = &rest[..end.unwrap_or(rest.len())];
            let address = address.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '\'']);
            let mut run = Run::styled(address, before);
            run.link = Some(address.into());
            return Some((address.len(), before, vec![run]));
        }
        None
    }

    /// What a template shows, for the few that nearly every page has. The others are only
    /// known to the wiki, and stay as they are.
    fn template(&self, inside: &str) -> Option<String> {
        let parts = split(inside, "|");
        let name = parts[0].trim().to_lowercase();
        let plain: Vec<&str> = parts[1..]
            .iter()
            .filter(|p| !p.contains('=') || p.contains("[["))
            .map(|p| p.trim())
            .collect();
        let get = |names: &[&str]| {
            names.iter().find_map(|name| {
                let is = |p: &&str| p.split_once('=').is_some_and(|(n, _)| n.trim() == *name);
                let (_, said) = parts[1..].iter().find(|p| is(p))?.split_once('=')?;
                Some(said.trim()).filter(|s| !s.is_empty())
            })
        };
        if name.starts_with("cite ") || name == "citation" {
            let mut out = String::new();
            let people = (1..=8).map_while(|n| {
                let own = |kind: &str| match n {
                    1 => get(&[&format!("{kind}1"), kind]),
                    n => get(&[&format!("{kind}{n}")]),
                };
                let last = own("last").or_else(|| own("author"))?;
                Some(match own("first") {
                    Some(first) => format!("{last}, {first}"),
                    None => last.to_owned(),
                })
            });
            out += &people.collect::<Vec<_>>().join("; ");
            if let Some(when) = get(&["date", "year"]) {
                out += &format!("{}({when})", if out.is_empty() { "" } else { " " });
            }
            let title = get(&["title", "chapter"])?.replace(['[', ']'], "");
            let title = match get(&["url", "chapter-url"]) {
                Some(url) => format!("[{url} \'\'{title}\'\']"),
                None => format!("\'\'{title}\'\'"),
            };
            out += &format!("{}{title}", if out.is_empty() { "" } else { ". " });
            for name in ["journal", "work", "website", "publisher"] {
                out += &get(&[name]).map_or(String::new(), |said| format!(". {said}"));
            }
            if let Some(pages) = get(&["pages", "page"]) {
                out += &format!(", p. {pages}");
            }
            for (name, shown) in [("isbn", "ISBN"), ("doi", "doi")] {
                out += &get(&[name]).map_or(String::new(), |said| format!(". {shown} {said}"));
            }
            return Some(out + ".");
        }
        let first = plain.first().map(|p| p.to_string());
        match name.as_str() {
            "isbn" => Some(format!("ISBN {}", first?)),
            "nowrap" | "nobr" | "small" | "em" | "strong" | "abbr" | "tooltip" => first,
            "lang" | "transliteration" | "transl" => plain.last().map(|p| p.to_string()),
            "convert" | "cvt" => Some(format!("{} {}", first?, plain.get(1)?)),
            "main" | "see also" | "further" | "main article" => {
                let links = plain.iter().map(|p| format!("[[{p}]]"));
                Some(format!(
                    "\'\'See {}\'\'",
                    links.collect::<Vec<_>>().join(", ")
                ))
            }
            _ => None,
        }
    }

    fn media_link(&mut self, inside: &str, style: Style) -> Vec<Run> {
        let parts = split(inside, "|");
        let to = parts[0].trim();
        let (space, name) = to.split_once(':').unwrap_or(("", to));
        match space.trim().to_lowercase().as_str() {
            "file" | "image" | "media" => {
                let mut width = None;
                let mut alt = String::new();
                for part in &parts[1..] {
                    let part = part.trim();
                    let known = [
                        "thumb",
                        "thumbnail",
                        "frame",
                        "frameless",
                        "border",
                        "left",
                        "right",
                        "center",
                        "none",
                        "upright",
                        "baseline",
                        "middle",
                    ];
                    let size = part.strip_suffix("px").map(|p| p.split('x').next());
                    if let Some(size) = size {
                        width = size.and_then(|s| s.parse().ok());
                    } else if let Some(said) = part.strip_prefix("alt=") {
                        alt = said.to_owned();
                    } else if !known.contains(&part) && !part.contains('=') {
                        alt = super::words(&self.inline(part));
                    }
                }
                let what = What::Picture(Picture {
                    url: to_link(name.trim()),
                    alt,
                    width,
                    media: None,
                });
                return vec![Run {
                    what,
                    style,
                    link: None,
                }];
            }
            // It says what the page is about, and shows at its end.
            "category" => return Vec::new(),
            _ => {}
        }
        let to = to.trim_start_matches(':');
        let words = match parts.get(1) {
            Some(words) => words.to_string(),
            None => to.to_owned(),
        };
        let (page, place) = to.split_once('#').unwrap_or((to, ""));
        let mut out = Vec::new();
        self.line(&words, style, Some(leads(page, place)), &mut out);
        out
    }

    fn doku_link(&mut self, inside: &str, style: Style) -> Vec<Run> {
        let (to, words) = match inside.split_once('|') {
            Some((to, words)) => (to.trim(), Some(words.trim())),
            None => (inside.trim(), None),
        };
        let link: Rc<str> = if is_address(to) {
            to.into()
        } else if to.contains('@') && !to.contains(['/', ':']) {
            format!("mailto:{to}").into()
        } else {
            let (page, place) = to.split_once('#').unwrap_or((to, ""));
            leads(&page.trim_matches(':').replace(':', "/"), place)
        };
        let last = to.rsplit([':', '#']).next().unwrap_or(to);
        let words = words.filter(|w| !w.is_empty());
        let own = if is_address(to) { to } else { last };
        let mut out = Vec::new();
        self.line(words.unwrap_or(own), style, Some(link), &mut out);
        out
    }

    fn doku_picture(&mut self, inside: &str, style: Style) -> Run {
        let (to, alt) = inside.split_once('|').unwrap_or((inside, ""));
        let (to, about) = match to.trim().rsplit_once('?') {
            Some((to, about))
                if !is_address(to) || about.starts_with(|c: char| c.is_ascii_digit()) =>
            {
                (to, about)
            }
            _ => (to.trim(), ""),
        };
        let path = match is_address(to) {
            true => to.to_owned(),
            false => to_link(&to.trim_matches(':').replace(':', "/")),
        };
        if !picture(&path) {
            let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
            let mut run = Run::styled(if alt.is_empty() { &name } else { alt }, style);
            run.link = Some(path.into());
            return run;
        }
        let width = about.split(['x', '&']).next().and_then(|w| w.parse().ok());
        let what = What::Picture(Picture {
            url: path,
            alt: alt.trim().to_owned(),
            width,
            media: None,
        });
        Run {
            what,
            style,
            link: None,
        }
    }

    /// The mark of one of MediaWiki's footnotes, which can be used more than once.
    fn reference(&mut self, said: &str, inside: &str) -> Run {
        let name = said.split("name=").nth(1).unwrap_or("");
        let name = name.trim_matches(['"', '\'', ' ', '/']).to_owned();
        let known = self.named.iter().find(|n| !name.is_empty() && n.0 == name);
        if let Some((_, n)) = known {
            let n = *n;
            if self.notes[n - 1].is_empty() {
                let runs = trimmed(self.inline(inside));
                self.notes[n - 1] = match runs.is_empty() {
                    true => Vec::new(),
                    false => vec![Block::Paragraph(runs)],
                };
            }
            return noted(n);
        }
        // Most are one template, which stands for itself in a line of its own.
        let note = match inside.contains("\n\n") {
            true => self.blocks(inside),
            false => match trimmed(self.inline(inside)) {
                runs if runs.is_empty() => Vec::new(),
                runs => vec![Block::Paragraph(runs)],
            },
        };
        self.notes.push(note);
        if !name.is_empty() {
            self.named.push((name, self.notes.len()));
        }
        noted(self.notes.len())
    }
}

/// Templates that say something to the wiki, and show nothing that a document needs.
fn is_silent(template: &str) -> bool {
    let name = template
        .split('|')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let first = [
        "use ",
        "short description",
        "reflist",
        "notelist",
        "authority control",
        "good article",
    ];
    let more = [
        "featured article",
        "defaultsort",
        "commons category",
        "clear",
        "-",
        "pp-",
    ];
    let is = |n: &&str| match n.ends_with([' ', '-']) && n.len() > 1 {
        true => name.starts_with(*n),
        false => name == *n || name.starts_with(&format!("{n}:")),
    };
    first.iter().chain(&more).any(is)
}

fn is_address(text: &str) -> bool {
    ["https://", "http://", "ftp://", "mailto:"]
        .iter()
        .any(|s| text.starts_with(s))
}

fn broken(style: Style) -> Run {
    Run {
        what: What::Break,
        style,
        link: None,
    }
}

fn noted(n: usize) -> Run {
    Run {
        what: What::Note(n),
        style: Style::default(),
        link: None,
    }
}

/// Another page of the wiki, as the file that it is once it is imported too.
fn leads(page: &str, place: &str) -> Rc<str> {
    let page = page.trim();
    let file = match page.is_empty() {
        true => String::new(),
        false => format!("{}.md", to_link(page)),
    };
    let place = match place.trim() {
        "" => String::new(),
        place => format!("#{}", crate::md::anchor(&place.replace('_', " "))),
    };
    format!("{file}{place}").into()
}
