//! From reStructuredText, which Python's documents are written in.

use std::collections::HashMap;

use super::light::*;
use super::{Block, Doc, Item, Run, Style, trimmed, words};
use crate::md::Align;

#[derive(Default)]
struct Reader {
    notes: Notes,
    /// The signs of headings, in the order that they came, which is what gives a level.
    signs: Vec<(char, bool)>,
    /// Where names lead: `.. _name: address`.
    targets: HashMap<String, String>,
    /// What `|name|` stands for.
    instead: HashMap<String, Vec<Run>>,
    /// Links by `__` go to the targets without a name, one after the other.
    nameless: Vec<String>,
}

pub fn read(text: &str) -> Doc {
    let text = text.replace("\r\n", "\n").replace('\t', "        ");
    let lines: Vec<&str> = text.split('\n').collect();
    let mut reader = Reader::default();
    let mut places = HashMap::new();
    reader.gather(&lines, &mut places);
    let blocks = reader.blocks(&lines);
    let mut doc = Doc {
        blocks,
        notes: reader.notes.all,
        ..Doc::default()
    };
    if let Some(Block::Heading(1, runs)) = doc.blocks.first() {
        doc.title = words(runs);
    }
    relink(&mut doc, &places);
    doc
}

/// A line of one sign, as under a heading.
fn ruled(line: &str) -> Option<char> {
    let line = line.trim_end();
    let first = line.chars().next().filter(char::is_ascii_punctuation)?;
    (line.len() > 1 && line.chars().all(|c| c == first)).then_some(first)
}

/// `.. name:: words`
fn directive(line: &str) -> Option<(&str, &str)> {
    let (name, words) = line.trim_start().strip_prefix(".. ")?.split_once("::")?;
    let fine = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '+');
    let name = name.trim();
    (!name.is_empty() && name.chars().all(fine)).then_some((name, words.trim()))
}

/// A name as it is compared.
fn named(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let name = words.join(" ").replace('\\', "");
    name.trim_matches('`').to_lowercase()
}

/// The sign of an item: its number if it has one, and where its words begin.
fn bullet(line: &str) -> Option<(Option<u64>, usize)> {
    let lead = indent(line);
    let rest = &line[lead..];
    let sign = rest.split(' ').next().unwrap_or("");
    let room = |at: usize| at + indent(&line[at..]).max(1);
    if matches!(sign, "*" | "-" | "+" | "•") {
        return Some((None, room(lead + sign.len())));
    }
    let number = sign
        .strip_prefix('(')
        .unwrap_or(sign)
        .strip_suffix(['.', ')'])?;
    let number = match number {
        "#" => 1,
        n if n.bytes().all(|b| b.is_ascii_digit()) => n.parse().ok()?,
        // `a.` and `iv.` are numbers of their own.
        n if n.len() == 1 && n.bytes().all(|b| b.is_ascii_alphabetic()) && rest.len() > 2 => {
            (n.to_lowercase().bytes().next()? - b'a') as u64 + 1
        }
        _ => return None,
    };
    Some((Some(number), room(lead + sign.len())))
}

/// `:name: value`
fn field(line: &str) -> Option<(&str, &str)> {
    let (name, value) = line.trim_start().strip_prefix(':')?.split_once(':')?;
    let role = value.starts_with('`');
    (!name.is_empty()
        && !name.starts_with(' ')
        && !role
        && (value.is_empty() || value.starts_with(' ')))
    .then_some((name, value.trim()))
}

impl Reader {
    /// Everything that is said apart from where it is used.
    fn gather(&mut self, lines: &[&str], places: &mut HashMap<String, String>) {
        let mut waiting: Vec<String> = Vec::new();
        let mut i = 0;
        while i < lines.len() {
            let line = lines[i];
            let lead = indent(line);
            let end = under(lines, i + 1, lead);
            let whole = line.trim();
            if let Some(address) = whole.strip_prefix("__ ") {
                self.nameless.push(address.trim().to_owned());
            }
            let Some(said) = whole.strip_prefix(".. ") else {
                // A name right before a heading is the heading's.
                if !waiting.is_empty() && !is_blank(line) && ruled(line).is_none() {
                    for name in waiting.drain(..) {
                        places.insert(name, whole.to_owned());
                    }
                }
                i += 1;
                continue;
            };
            let more = || {
                let lines = dedent(&lines[i + 1..end]);
                lines.join("\n")
            };
            if let Some((name, text)) = said.strip_prefix('[').and_then(|s| s.split_once(']')) {
                self.notes
                    .texts
                    .insert(name.to_lowercase(), format!("{}\n{}", text.trim(), more()));
                i = end.max(i + 1);
                continue;
            }
            if let Some(address) = said.strip_prefix("__:") {
                self.nameless.push(address.trim().to_owned());
            } else if let Some(target) = said.strip_prefix('_') {
                let (name, to) = match target.strip_prefix('`').and_then(|t| t.split_once("`:")) {
                    Some(parts) => parts,
                    None => target.split_once(':').unwrap_or((target, "")),
                };
                let to: String = format!("{to}{}", more()).split_whitespace().collect();
                match to.is_empty() {
                    true => waiting.push(named(name)),
                    false => _ = self.targets.insert(named(name), to),
                }
            } else if let Some((name, what)) =
                said.strip_prefix('|').and_then(|s| s.split_once('|'))
            {
                let what = format!(".. {}", what.trim());
                let runs = match directive(&what) {
                    Some(("image", to)) => vec![pictured(to, &lines[i + 1..end])],
                    Some(("replace" | "unicode", text)) => self.inline(text),
                    _ => Vec::new(),
                };
                self.instead.insert(named(name), runs);
            }
            i += 1;
        }
    }

    fn blocks(&mut self, lines: &[&str]) -> Vec<Block> {
        let mut out = Vec::new();
        let mut text: Vec<&str> = Vec::new();
        let mut i = 0;
        while i < lines.len() {
            let line = lines[i];
            // A paragraph goes on until there is an empty line or a sign under it.
            let under_it = text.len() == 1
                && ruled(line)
                    .is_some_and(|_| line.trim_end().len() >= text[0].chars().count().min(4));
            let found = match (is_blank(line), text.is_empty()) {
                (true, _) => Some((Vec::new(), i + 1)),
                (_, true) => self.special(lines, i),
                (_, false) if under_it => {
                    let words = text.pop().unwrap_or("");
                    let level = self.level(ruled(line).unwrap_or('='), false);
                    Some((vec![heading(level, self.inline(words))], i + 1))
                }
                _ => None,
            };
            let Some((blocks, next)) = found else {
                text.push(line.trim());
                i += 1;
                continue;
            };
            let next = next.max(i + 1);
            // What two colons end leads to code.
            let words = std::mem::take(&mut text).join("\n");
            let code_next = blocks.is_empty() && words.ends_with("::");
            let words = match words.strip_suffix("::").filter(|_| code_next) {
                Some("") => String::new(),
                Some(w) if w.ends_with(char::is_whitespace) => w.trim_end().to_owned(),
                Some(w) => format!("{w}:"),
                None => words,
            };
            out.extend(paragraph(self.inline(&words)));
            out.extend(blocks);
            i = next;
            if code_next && let Some(from) = (i..lines.len()).find(|n| !is_blank(lines[*n])) {
                let lead = indent(lines[from]);
                if lead > 0 {
                    let end = under(lines, from, lead - 1);
                    out.push(code("", &lines[from..end]));
                    i = end;
                }
            }
        }
        let words = text.join("\n");
        out.extend(paragraph(self.inline(&words)));
        out
    }

    fn level(&mut self, sign: char, over: bool) -> usize {
        let known = self.signs.iter().position(|s| *s == (sign, over));
        let at = known.unwrap_or_else(|| {
            self.signs.push((sign, over));
            self.signs.len() - 1
        });
        at + 1
    }

    fn special(&mut self, lines: &[&str], i: usize) -> Option<(Vec<Block>, usize)> {
        let line = lines[i];
        let whole = line.trim();
        let get = |n: usize| lines.get(n).copied().unwrap_or("");
        let lead = indent(line);
        // ---- headings, with a line over them too, and rules
        if let Some(sign) = ruled(line).filter(|_| lead == 0) {
            if ruled(get(i + 2)) == Some(sign) && !is_blank(get(i + 1)) && sign != '.' {
                let level = self.level(sign, true);
                let block = heading(level, self.inline(get(i + 1).trim()));
                return Some((vec![block], i + 3));
            }
            if whole.len() >= 4 && is_blank(get(i + 1)) {
                return Some((vec![Block::Rule], i + 1));
            }
        }
        // ---- tables, drawn or with lines of `=`
        if whole.starts_with("+-") && whole.ends_with('+') {
            let more = |l: &&&str| l.trim_start().starts_with(['+', '|']);
            let end = i + lines[i..].iter().take_while(more).count();
            let table = self.drawn(&dedent(&lines[i..end]));
            return Some((table.into_iter().collect(), end));
        }
        if whole.starts_with("==") && whole.contains(' ') && whole.chars().all(|c| "= ".contains(c))
        {
            let is = |l: &str| {
                l.trim() == whole || {
                    let l = l.trim();
                    l.starts_with("==") && l.chars().all(|c| "= ".contains(c))
                }
            };
            let mut end = i + 1;
            let mut last = None;
            // It ends with such a line that has an empty one after it.
            while end < lines.len() {
                if is(get(end)) {
                    last = Some(end);
                    if is_blank(get(end + 1)) {
                        break;
                    }
                }
                end += 1;
            }
            let end = last?;
            let table = self.simple(&dedent(&lines[i..=end]));
            return Some((table.into_iter().collect(), end + 1));
        }
        // ---- what two dots begin
        if let Some((name, said)) = directive(line) {
            let end = under(lines, i + 1, lead);
            return Some((self.directive(name, said, &lines[i + 1..end]), end));
        }
        if whole == ".." || whole.starts_with(".. ") || whole.starts_with("__ ") {
            return Some((Vec::new(), under(lines, i + 1, lead)));
        }
        if whole == "::" {
            return None;
        }
        if whole.starts_with(">>> ") {
            let end = i + lines[i..].iter().take_while(|l| !is_blank(l)).count();
            return Some((vec![code("python", &lines[i..end])], end));
        }
        // ---- lines that keep their ends
        if whole == "|" || whole.starts_with("| ") {
            let more = |l: &&&str| l.trim() == "|" || l.trim_start().starts_with("| ");
            let end = i + lines[i..].iter().take_while(more).count();
            let mut runs = Vec::new();
            for line in &lines[i..end] {
                runs.extend(self.inline(line.trim()[1..].trim()));
                runs.push(broken(Style::default()));
            }
            return Some((paragraph(runs).into_iter().collect(), end));
        }
        if bullet(line).is_some() {
            return Some(self.list(lines, i));
        }
        // ---- fields, and terms with what they mean
        if field(line).is_some() {
            let mut items = Vec::new();
            let mut at = i;
            while let Some((name, value)) = lines.get(at).and_then(|l| field(l)) {
                let end = under(lines, at + 1, lead);
                let more = dedent(&lines[at + 1..end]);
                let inside = self.blocks(&[&[value][..], &more].concat());
                let name = self.inline(name);
                items.push(term(name, inside));
                at = end.max(at + 1);
            }
            return Some((vec![list(None, items)], at));
        }
        let next = get(i + 1);
        if lead == 0 && !is_blank(next) && indent(next) > 0 && !whole.ends_with("::") {
            let mut items = Vec::new();
            let mut at = i;
            loop {
                let end = under(lines, at + 1, lead);
                let name = self.inline(lines[at].trim());
                let inside = self.blocks(&dedent(&lines[at + 1..end]));
                items.push(term(name, inside));
                let next = (end..lines.len()).find(|n| !is_blank(lines[*n]));
                let is = |n: usize| {
                    let after = lines.get(n + 1).copied().unwrap_or("");
                    let plain = bullet(lines[n]).is_none()
                        && !lines[n].starts_with("..")
                        && ruled(lines[n]).is_none();
                    indent(lines[n]) == 0 && !is_blank(after) && indent(after) > 0 && plain
                };
                match next.filter(|n| is(*n)) {
                    Some(next) => at = next,
                    None => return Some((vec![list(None, items)], end)),
                }
            }
        }
        // What is further in is a quote.
        if lead > 0 {
            let end = under(lines, i, lead - 1);
            let inside = self.blocks(&dedent(&lines[i..end]));
            return Some((vec![Block::Quote(inside)], end));
        }
        None
    }

    fn list(&mut self, lines: &[&str], from: usize) -> (Vec<Block>, usize) {
        let deep = indent(lines[from]);
        let first = bullet(lines[from]).and_then(|b| b.0);
        let mut items = Vec::new();
        let mut i = from;
        while let Some((_, at)) = lines
            .get(i)
            .filter(|l| indent(l) == deep)
            .and_then(|l| bullet(l))
            .filter(|b| b.0.is_some() == first.is_some())
        {
            let end = under(lines, i + 1, deep);
            let more = dedent(&lines[i + 1..end]);
            let mut words = lines[i].get(at..).unwrap_or("").trim();
            let boxes = [("[ ] ", false), ("[x] ", true), ("[X] ", true)];
            let task = boxes.iter().find(|(sign, _)| words.starts_with(sign));
            if task.is_some() {
                words = words[4..].trim_start();
            }
            items.push(Item {
                task: task.map(|t| t.1),
                blocks: self.blocks(&[&[words][..], &more].concat()),
            });
            i = end;
            match (i..lines.len()).find(|n| !is_blank(lines[*n])) {
                Some(next) if bullet(lines[next]).is_some() => i = next,
                _ => break,
            }
        }
        (vec![list(first, items)], i)
    }

    fn directive(&mut self, name: &str, said: &str, lines: &[&str]) -> Vec<Block> {
        let lines = dedent(lines);
        // Its options come first, right under it.
        let count = lines.iter().take_while(|l| field(l).is_some()).count();
        let options: Vec<(&str, &str)> = lines[..count].iter().filter_map(|l| field(l)).collect();
        let get = |name: &str| options.iter().find(|o| o.0 == name).map(|o| o.1);
        let inside = &lines[count..];
        let name = name.rsplit(':').next().unwrap_or(name);
        match name {
            "image" | "figure" => {
                let mut picture = pictured(said, &lines[..count]);
                if let Some(to) = get("target") {
                    picture = linked(vec![picture], to).remove(0);
                }
                let mut out = vec![Block::Paragraph(vec![picture])];
                let mut under = self.blocks(inside);
                if let Some(Block::Paragraph(runs)) = under.first_mut() {
                    runs.iter_mut().for_each(|r| r.style.italic = true);
                }
                out.extend(under);
                out
            }
            "code" | "code-block" | "sourcecode" | "highlight" if !inside.is_empty() => {
                vec![code(said, inside)]
            }
            "parsed-literal" | "math" | "graphviz" | "productionlist" | "doctest" | "raw" => {
                let language = match name {
                    "math" => "latex",
                    "graphviz" => "dot",
                    "raw" => said,
                    _ => "",
                };
                let all = [&[if name == "math" { said } else { "" }][..], inside].concat();
                vec![code(language, &all)]
            }
            "mermaid" => vec![code("mermaid", inside)],
            "csv-table" => {
                let mut text = get("header").map_or(String::new(), |h| format!("{h}\n"));
                text += &inside
                    .iter()
                    .filter(|l| !l.is_empty())
                    .map(|l| format!("{l}\n"))
                    .collect::<String>();
                let rows = super::from_text::rows(&text.replace(", ", ","), ',');
                let rows = rows
                    .iter()
                    .map(|r| r.iter().map(|c| trimmed(self.inline(c))).collect());
                let header = get("header").is_some() || get("header-rows").is_some();
                let made = table(rows.collect(), Vec::new(), header);
                self.captioned(said, made)
            }
            "list-table" => {
                let mut rows: Vec<Vec<Vec<Run>>> = Vec::new();
                for block in self.blocks(inside) {
                    let Block::List(all) = block else { continue };
                    for row in all.items {
                        let cells = row.blocks.into_iter().filter_map(|b| match b {
                            Block::List(cells) => Some(cells.items),
                            _ => None,
                        });
                        rows.push(cells.flatten().map(|c| cell(c.blocks)).collect());
                    }
                }
                let header = get("header-rows").is_some_and(|n| n != "0");
                let made = table(rows, Vec::new(), header);
                self.captioned(said, made)
            }
            "table" => {
                let made = self.blocks(inside);
                let mut out = self.captioned(said, None);
                out.extend(made);
                out
            }
            "contents" | "toctree" | "index" | "meta" | "include" | "highlightlang"
            | "default-role" | "role" | "sectnum" | "header" | "footer" | "currentmodule"
            | "module" => Vec::new(),
            "rubric" | "centered" | "topic" | "sidebar" => {
                let mut title = self.inline(said);
                title.iter_mut().for_each(|r| r.style.bold = true);
                let title: Vec<Block> = paragraph(title).into_iter().collect();
                let inside = self.blocks(inside);
                match name {
                    "topic" | "sidebar" => vec![Block::Quote([title, inside].concat())],
                    _ => title,
                }
            }
            "epigraph" | "highlights" | "pull-quote" => {
                vec![Block::Quote(self.blocks(&[&[said][..], inside].concat()))]
            }
            "versionadded" | "versionchanged" | "deprecated" => {
                let (version, more) = said.split_once(' ').unwrap_or((said, ""));
                let says = match name {
                    "versionadded" => "New in",
                    "versionchanged" => "Changed in",
                    _ => "Deprecated since",
                };
                let mut runs = vec![Run::styled(
                    format!("{says} {version}"),
                    Style {
                        italic: true,
                        ..Style::default()
                    },
                )];
                if !more.is_empty() {
                    runs.push(Run::text(": "));
                    runs.extend(self.inline(more));
                }
                let mut out = vec![Block::Paragraph(runs)];
                out.extend(self.blocks(inside));
                out
            }
            _ => {
                if let Some(kind) = callout(name) {
                    let title = (name == "admonition").then(|| trimmed(self.inline(said)));
                    let first = if title.is_some() { "" } else { said };
                    let inside = self.blocks(&[&[first][..], inside].concat());
                    return vec![called(kind, title, inside)];
                }
                // `function:: name(x)`, and whatever else a program knows: its words stay.
                let mut out = Vec::new();
                if !said.is_empty() {
                    let look = Style {
                        code: true,
                        ..Style::default()
                    };
                    out.push(Block::Paragraph(vec![Run::styled(said, look)]));
                }
                let inside = self.blocks(inside);
                if !inside.is_empty() {
                    out.extend(inside);
                }
                out
            }
        }
    }

    fn captioned(&mut self, said: &str, made: Option<Block>) -> Vec<Block> {
        let mut runs = self.inline(said);
        runs.iter_mut().for_each(|r| r.style.italic = true);
        paragraph(runs).into_iter().chain(made).collect()
    }

    /// A table that is drawn with lines. Cells that go over several columns stand in the first.
    fn drawn(&mut self, lines: &[&str]) -> Option<Block> {
        let grid: Vec<Vec<char>> = lines.iter().map(|l| l.chars().collect()).collect();
        let edge = |l: &[char]| l.first() == Some(&'+');
        // Every column there is, whichever line shows it.
        let mut columns: Vec<usize> = Vec::new();
        for line in grid.iter().filter(|l| edge(l)) {
            let crosses = line.iter().enumerate().filter(|(_, c)| **c == '+');
            columns.extend(crosses.map(|(i, _)| i));
        }
        columns.sort_unstable();
        columns.dedup();
        let header = lines.iter().any(|l| l.starts_with("+="));
        let mut rows = Vec::new();
        let mut row: Vec<Vec<String>> = vec![Vec::new(); columns.len().checked_sub(1)?];
        for line in grid.iter().skip(1) {
            let whole = line.iter().all(|c| "+-= ".contains(*c)) && edge(line);
            let mut from = 0;
            while !whole && from + 1 < columns.len() {
                // It goes on until there is a bar.
                let is = |n: &usize| line.get(columns[*n]).is_none_or(|c| "|+".contains(*c));
                let to = (from + 1..columns.len())
                    .find(is)
                    .unwrap_or(columns.len() - 1);
                let start = (columns[from] + 1).min(line.len());
                let text: String = line[start..columns[to].clamp(start, line.len())]
                    .iter()
                    .collect();
                // A line between other cells is none in this one.
                if !(edge(line) && text.chars().all(|c| "-=+".contains(c))) {
                    row[from].push(text);
                }
                from = to;
            }
            if whole {
                let cells = row.iter_mut().map(|lines| {
                    let lines = std::mem::take(lines);
                    let lines: Vec<&str> = lines.iter().map(|l| &**l).collect();
                    cell(self.blocks(&dedent(&lines)))
                });
                rows.push(cells.collect::<Vec<_>>());
            }
        }
        table(rows, Vec::new(), header)
    }

    /// A table whose columns are where the lines of `=` are.
    fn simple(&mut self, lines: &[&str]) -> Option<Block> {
        let mut columns: Vec<usize> = Vec::new();
        let first: Vec<char> = lines.first()?.chars().collect();
        for (i, c) in first.iter().enumerate() {
            if *c == '=' && (i == 0 || first[i - 1] == ' ') {
                columns.push(i);
            }
        }
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut header = false;
        for (i, line) in lines.iter().enumerate().skip(1) {
            if line.starts_with("==") {
                header |= i + 1 < lines.len();
                continue;
            }
            if is_blank(line) || line.chars().all(|c| "- ".contains(c)) {
                continue;
            }
            let line: Vec<char> = line.chars().collect();
            let cells = columns.iter().enumerate().map(|(n, from)| {
                let to = columns.get(n + 1).copied().unwrap_or(line.len().max(*from));
                let from = (*from).min(line.len());
                line[from..to.clamp(from, line.len())]
                    .iter()
                    .collect::<String>()
            });
            let cells: Vec<String> = cells.map(|c| c.trim().to_owned()).collect();
            // With nothing in the first column, it goes on with the row before.
            match rows.last_mut().filter(|_| cells[0].is_empty()) {
                Some(last) => {
                    for (cell, more) in last.iter_mut().zip(cells) {
                        if !more.is_empty() {
                            cell.push('\n');
                            cell.push_str(&more);
                        }
                    }
                }
                None => rows.push(cells),
            }
        }
        let rows = rows.iter().map(|row| {
            let cells = row.iter().map(|c| match c.as_str() {
                // What a first column has instead of nothing.
                "\\" | ".." => Vec::new(),
                c => trimmed(self.inline(c)),
            });
            cells.collect()
        });
        let rows: Vec<Vec<Vec<Run>>> = rows.collect();
        table(rows, Vec::<Align>::new(), header)
    }

    // ---- in a line

    fn inline(&mut self, text: &str) -> Vec<Run> {
        let mut out = Vec::new();
        let mut said = String::new();
        let mut at = 0;
        let plain = Style::default();
        while at < text.len() {
            let rest = &text[at..];
            if let Some(after) = rest.strip_prefix('\\') {
                // The next sign is only itself, and a space is nothing.
                let c = after.chars().next();
                said.extend(c.filter(|c| !c.is_whitespace()));
                at += 1 + c.map_or(0, char::len_utf8);
                continue;
            }
            if let Some((back, len, runs)) = self.mark(rest, &said, text[..at].chars().last()) {
                said.truncate(said.len() - back);
                out.push(Run::styled(std::mem::take(&mut said), plain));
                out.extend(runs);
                at += len;
                continue;
            }
            let c = rest.chars().next().unwrap_or(' ');
            said.push(if c == '\n' { ' ' } else { c });
            at += c.len_utf8();
        }
        out.push(Run::styled(said, plain));
        out
    }

    /// A mark at the start of a text: how much of what is before it belongs to it, how long
    /// it is, and what it puts there.
    fn mark(
        &mut self,
        rest: &str,
        before: &str,
        last: Option<char>,
    ) -> Option<(usize, usize, Vec<Run>)> {
        let first = rest.bytes().next()?;
        let plain = Style::default();
        let look = |style: Style, text: &str| vec![Run::styled(text.replace('\n', " "), style)];
        let inside_word = last.is_some_and(char::is_alphanumeric);
        match first {
            b'*' => {
                if let Some((inside, len)) = around(rest, "**", last) {
                    return Some((
                        0,
                        len,
                        look(
                            Style {
                                bold: true,
                                ..plain
                            },
                            inside,
                        ),
                    ));
                }
                let (inside, len) = around(rest, "*", last)?;
                Some((
                    0,
                    len,
                    look(
                        Style {
                            italic: true,
                            ..plain
                        },
                        inside,
                    ),
                ))
            }
            b'`' if rest.starts_with("``") => {
                let end = rest[2..].find("``")?;
                let more = rest[2 + end..].len() - rest[2 + end..].trim_start_matches('`').len();
                let inside = &rest[2..end + more];
                Some((
                    0,
                    2 + end + more,
                    look(
                        Style {
                            code: true,
                            ..plain
                        },
                        inside,
                    ),
                ))
            }
            b'`' => {
                let end = 1 + rest[1..].find('`')?;
                let inside = rest[1..end].replace('\n', " ");
                let after = &rest[end + 1..];
                let lines = after.len() - after.trim_start_matches('_').len();
                if (1..=2).contains(&lines) && !after[lines..].starts_with(char::is_alphanumeric) {
                    return Some((0, end + 1 + lines, self.link(&inside, lines == 2)));
                }
                Some((
                    0,
                    end + 1,
                    look(
                        Style {
                            italic: true,
                            ..plain
                        },
                        &inside,
                    ),
                ))
            }
            // `:role:`words``
            b':' if !inside_word => {
                let end = rest.find(":`")?;
                let role = &rest[1..end];
                let fine = |c: char| c.is_alphanumeric() || "-_:+.".contains(c);
                if role.is_empty() || !role.chars().all(fine) {
                    return None;
                }
                let inside = &rest[end + 2..];
                let to = inside.find('`')?;
                let inside = inside[..to].replace('\n', " ");
                Some((0, end + to + 3, self.role(role, &inside)))
            }
            b'|' if !inside_word => {
                let end = 1 + rest[1..].find('|')?;
                let runs = self.instead.get(&named(&rest[1..end]))?.clone();
                let more = rest[end + 1..].len() - rest[end + 1..].trim_start_matches('_').len();
                Some((0, end + 1 + more, runs))
            }
            b'[' => {
                let end = rest.find("]_")?;
                let name = &rest[1..end];
                if name.is_empty()
                    || name.contains([' ', '['])
                    || rest[end + 2..].starts_with(char::is_alphanumeric)
                {
                    return None;
                }
                let number = self.note(name)?;
                // The space before it is only there for the rules.
                let back = before.len() - before.trim_end_matches(' ').len();
                Some((back, end + 2, vec![noted(number)]))
            }
            // `name_`, once its words are already there.
            b'_' if inside_word => {
                let lines = rest.len() - rest.trim_start_matches('_').len();
                if lines > 2 || rest[lines..].starts_with(char::is_alphanumeric) {
                    return None;
                }
                let is = |c: char| c.is_alphanumeric() || "-.+".contains(c);
                let word = &before[before.trim_end_matches(is).len()..];
                let known = lines == 2 || self.targets.contains_key(&named(word));
                known.then(|| (word.len(), lines, self.link(word, lines == 2)))
            }
            // A place to link to.
            b'_' if rest.starts_with("_`") => {
                let end = 2 + rest[2..].find('`')?;
                Some((0, end + 1, look(plain, &rest[2..end])))
            }
            b'h' | b'f' | b'm' if !inside_word => {
                let to = address(rest)?;
                Some((0, to.len(), linked(look(plain, to), to)))
            }
            _ => None,
        }
    }

    /// `words <address>`, or the name of a target.
    fn link(&mut self, inside: &str, nameless: bool) -> Vec<Run> {
        if let Some((words, to)) = inside
            .strip_suffix('>')
            .and_then(|i| i.rsplit_once('<'))
            .filter(|(_, to)| !to.ends_with('\\'))
        {
            let words = if words.trim().is_empty() {
                to
            } else {
                words.trim()
            };
            let to = match to.strip_suffix('_') {
                Some(name) => self.leads(name),
                None => {
                    self.targets.insert(named(words), to.to_owned());
                    leads(to)
                }
            };
            return linked(vec![Run::text(words)], &to);
        }
        let inside = &inside.replace('\\', "");
        let to = match nameless && !self.nameless.is_empty() {
            true => leads(&self.nameless.remove(0)),
            false => self.leads(inside),
        };
        linked(vec![Run::text(inside)], &to)
    }

    /// Where a name leads, which can be to another name.
    fn leads(&self, name: &str) -> String {
        let mut name = named(name);
        for _ in 0..5 {
            match self.targets.get(&name) {
                Some(to) => match to.strip_suffix('_').filter(|_| !is_address(to)) {
                    Some(next) => name = named(next),
                    None => return leads(to),
                },
                None => break,
            }
        }
        format!("#{name}")
    }

    fn role(&mut self, role: &str, inside: &str) -> Vec<Run> {
        let plain = Style::default();
        let style = match role {
            "emphasis" | "title-reference" | "title" | "t" | "dfn" => Style {
                italic: true,
                ..plain
            },
            "strong" | "guilabel" | "menuselection" => Style {
                bold: true,
                ..plain
            },
            "sub" | "subscript" => Style { sub: true, ..plain },
            "sup" | "superscript" => Style { sup: true, ..plain },
            "abbr" | "term" => plain,
            "rfc" | "pep" => {
                let (number, place) = inside.split_once('#').unwrap_or((inside, ""));
                let place = if place.is_empty() {
                    ""
                } else {
                    &inside[number.len()..]
                };
                let to = match role {
                    "rfc" => format!("https://www.rfc-editor.org/rfc/rfc{number}{place}"),
                    _ => format!("https://peps.python.org/pep-{number:0>4}{place}"),
                };
                let words = format!("{} {number}", role.to_uppercase());
                return linked(vec![Run::text(words)], &to);
            }
            "ref" | "doc" | "numref" | "download" => {
                let (words, to) = match inside.strip_suffix('>').and_then(|i| i.rsplit_once('<')) {
                    Some((words, to)) => (words.trim(), to),
                    None => (inside, inside),
                };
                let to = match role {
                    "doc" => leads(&format!("{}.rst", to.trim_start_matches('/'))),
                    "download" => leads(to),
                    _ => format!("#{}", named(to)),
                };
                let words = words.trim_start_matches('/');
                return linked(vec![Run::text(words)], &to);
            }
            _ => {
                // `~a.b.c` shows only the last of it.
                let short = inside
                    .strip_prefix('~')
                    .map(|i| i.rsplit('.').next().unwrap_or(i));
                let words = inside.split(" <").next().unwrap_or(inside);
                let text = short.unwrap_or(words).trim_start_matches('!');
                return vec![Run::styled(
                    text,
                    Style {
                        code: true,
                        ..plain
                    },
                )];
            }
        };
        vec![Run::styled(inside, style)]
    }

    fn note(&mut self, name: &str) -> Option<usize> {
        let name = name.to_lowercase();
        // `[#]_` is the next one that has no name.
        let auto = matches!(name.as_str(), "#" | "*");
        if let Some(number) = self.notes.numbers.get(&name).filter(|_| !auto) {
            return Some(*number);
        }
        let text = self.notes.texts.get(&name)?.clone();
        self.notes.all.push(Vec::new());
        let number = self.notes.all.len();
        self.notes.numbers.insert(name, number);
        let lines: Vec<&str> = text.split('\n').collect();
        self.notes.all[number - 1] = self.blocks(&lines);
        Some(number)
    }
}

fn pictured(to: &str, options: &[&str]) -> Run {
    let get = |name: &str| {
        let all = options.iter().filter_map(|l| field(l));
        all.filter(|o| o.0 == name).map(|o| o.1).next()
    };
    let width = get("width").map(|w| w.trim_end_matches("px").trim());
    picture(
        to,
        get("alt").unwrap_or(""),
        width.and_then(|w| w.parse().ok()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rst_becomes_markdown() {
        let text = "=====\nTitle\n=====\n\nPart one\n--------\n\nSome *it*, **bold**, ``a*b``, :sup:`2` and :func:`~os.path.join`; a_b and 2*3*4.\n\
A `link <https://a.b>`_, Python_, `the docs`_, :ref:`Part <one>`. Note [1]_ and [#n]_.\n|pic| stands.\n\n\
.. _Python: https://python.org\n.. _the docs: other.rst\n.. |pic| image:: a.png\n   :width: 40px\n.. _one:\n\nPart two\n--------\n\n\
* one\n  more\n\n  - in it\n* two\n\n#. first\n#. second\n\nCode::\n\n    a\n      b\n\n.. code-block:: python\n   :linenos:\n\n   x = 1\n\n\
.. note:: Mind this.\n\n   And that.\n\nterm\n    What it means.\n\n    quoted\n\n:Author: Ann\n\n\
+-----+-------+\n| a   | b     |\n+=====+=======+\n| 1   | two   |\n|     | lines |\n+-----+-------+\n| both cells  |\n+-----+-------+\n\n\
=====  =====\nA      B\n=====  =====\n1      *2*\n       more\n=====  =====\n\n\
.. a comment\n   goes on\n\n.. list-table::\n   :header-rows: 1\n\n   * - H\n     - I\n   * - x\n     - y\n\n.. [1] The *note*\n   goes on.\n.. [#n] Named.\n";
        let doc = read(text);
        let made = crate::convert::to_md(&doc, &|p| p.url.clone());
        let wanted = "# Title\n\n## Part one\n\nSome *it*, **bold**, `a*b`, <sup>2</sup> and `join`; a_b and 2\\*3\\*4. A [link](https://a.b), [Python](https://python.org), [the docs](other.md), [Part](#part-two). Note[^1] and[^2]. ";
        assert!(made.starts_with(wanted), "{made}");
        for part in [
            "\n## Part two\n",
            "- one more\n",
            "  - in it\n",
            "1. first\n",
            "Code:\n\n```\na\n  b\n```\n",
            "```python\nx = 1\n```\n",
            "> [!NOTE]\n> Mind this.\n>\n> And that.\n",
            "- **term**\n",
            "* **Author**: Ann\n",
            "| 1 | two lines |\n",
            "| both cells | |\n",
            "| 1 | *2* more |\n",
            "| x | y |\n",
            "[^1]: The *note* goes on.\n",
            "[^2]: Named.\n",
        ] {
            assert!(
                squeezed(&made).contains(&squeezed(part)),
                "{part:?} in {made}"
            );
        }
        assert!(!made.contains("comment"), "{made}");
        assert_eq!(doc.title, "Title");
    }
}
