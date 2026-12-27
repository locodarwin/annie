//! From AsciiDoc, which many manuals are written in.

use std::collections::HashMap;

use super::light::*;
use super::{Block, Doc, Item, Run, Style, trimmed, words};
use crate::md::{Align, entities};
use crate::page::Callout;

#[derive(Default)]
struct Reader {
    notes: Notes,
    /// `:name: value`, which `{name}` stands for.
    said: HashMap<String, String>,
    places: HashMap<String, String>,
}

/// What stands on the lines before a block, about it.
#[derive(Default, Clone)]
struct About {
    title: Option<String>,
    /// What is in brackets, by its place, and what has a name.
    plain: Vec<String>,
    named: Vec<(String, String)>,
    id: Option<String>,
}

impl About {
    fn first(&self) -> &str {
        self.plain.first().map_or("", |p| p)
    }

    fn get(&self, name: &str) -> Option<&str> {
        let found = self.named.iter().find(|(n, _)| n == name);
        found.map(|(_, v)| v.as_str())
    }

    /// `[source,rust]`, `[NOTE]`, `[cols="1,2", options="header"]`, `[#id.role%option]`
    fn add(&mut self, inside: &str) {
        for part in parts(inside) {
            let part = part.trim();
            if let Some((name, value)) = part.split_once('=')
                && name.trim().chars().all(|c| c.is_alphanumeric() || c == '-')
            {
                let value = value.trim().trim_matches(['"', '\'']);
                self.named.push((name.trim().to_owned(), value.to_owned()));
                continue;
            }
            let part = part.trim_matches(['"', '\'']);
            let end = part.find(['#', '%', '.']).unwrap_or(part.len());
            let (style, more) = part.split_at(end);
            self.plain.push(style.to_owned());
            for piece in more
                .split_inclusive(['#', '%', '.'])
                .collect::<Vec<_>>()
                .windows(2)
            {
                let value = piece[1].trim_end_matches(['#', '%', '.']).to_owned();
                match piece[0].chars().last() {
                    Some('#') => self.id = Some(value),
                    Some('%') => self.named.push(("options".into(), value)),
                    _ => {}
                }
            }
        }
    }

    fn has(&self, option: &str) -> bool {
        let options = self
            .named
            .iter()
            .filter(|(n, _)| n == "options" || n == "opts");
        options
            .flat_map(|(_, v)| v.split(','))
            .any(|o| o.trim() == option)
    }
}

/// Splits at commas that aren't in quotes.
fn parts(text: &str) -> Vec<&str> {
    let (mut out, mut from, mut quoted) = (Vec::new(), 0, false);
    for (i, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => {
                out.push(&text[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(&text[from..]);
    out
}

pub fn read(text: &str) -> Doc {
    let text = text.replace("\r\n", "\n");
    let mut reader = Reader::default();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut doc = Doc::default();
    // Under the title are who wrote it and when, up to an empty line.
    let mut from = lines
        .iter()
        .position(|l| !is_blank(l) && !l.starts_with("//") && attribute(l).is_none());
    let old = from.is_some_and(|at| underlined(&lines, at) == Some(1));
    if let Some(at) = from.filter(|at| old || lines[*at].starts_with("= ")) {
        let mut next = at + 1 + old as usize;
        let own = lines[next..]
            .iter()
            .take_while(|l| !is_blank(l))
            .filter(|l| !l.starts_with("//") && attribute(l).is_none());
        for (n, line) in own.take(2).enumerate() {
            let line = line.trim();
            let value = match n {
                0 => line.split('<').next().unwrap_or(line).trim(),
                _ => line.rsplit(", ").next().unwrap_or(line).trim(),
            };
            let name = if n == 0 { "author" } else { "date" };
            doc.fields.push((name.into(), value.to_owned()));
        }
        while lines.get(next).is_some_and(|l| !is_blank(l)) {
            reader.attribute(lines[next]);
            next += 1;
        }
        lines[..at].iter().for_each(|l| reader.attribute(l));
        let title = reader.inline(lines[at].trim_start_matches("= ").trim());
        doc.title = words(&title);
        doc.blocks.push(heading(1, title));
        from = Some(next);
    } else {
        lines[..from.unwrap_or(0)]
            .iter()
            .for_each(|l| reader.attribute(l));
    }
    for (name, field) in [
        ("author", "author"),
        ("description", "description"),
        ("keywords", "tags"),
        ("lang", "lang"),
        ("revdate", "date"),
    ] {
        if let Some(value) = reader
            .said
            .get(name)
            .filter(|_| !doc.fields.iter().any(|f| f.0 == field))
        {
            doc.fields.push((field.into(), value.clone()));
        }
    }
    let blocks = reader.blocks(&lines[from.unwrap_or(0)..]);
    doc.blocks.extend(blocks);
    doc.notes = reader.notes.all;
    relink(&mut doc, &reader.places);
    doc
}

/// `:name: value`
fn attribute(line: &str) -> Option<(&str, &str)> {
    let (name, value) = line.strip_prefix(':')?.split_once(':')?;
    let fine = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '!');
    (!name.is_empty() && name.chars().all(fine) && (value.is_empty() || value.starts_with(' ')))
        .then_some((name, value.trim()))
}

/// The signs that a block is between, which are the same at its end.
fn fence(line: &str) -> Option<char> {
    let line = line.trim_end();
    if line == "--" {
        return Some('~');
    }
    if line.starts_with("```") {
        return Some('`');
    }
    let first = line.chars().next()?;
    (line.len() >= 4 && "-.=*_+/".contains(first) && line.chars().all(|c| c == first))
        .then_some(first)
}

/// `== Words`, or with `#` as in markdown.
fn headed(line: &str) -> Option<(usize, &str)> {
    let words = line.trim_start_matches('=');
    let words = if words.len() == line.len() {
        line.trim_start_matches('#')
    } else {
        words
    };
    let level = line.len() - words.len();
    ((1..=6).contains(&level) && words.starts_with(' ') && !is_blank(words))
        .then(|| (level, words.trim().trim_end_matches(" =").trim_end()))
}

/// The older way: a line of signs under the words, about as long as they are.
fn underlined(lines: &[&str], i: usize) -> Option<usize> {
    let (words, line) = (lines.get(i)?.trim_end(), lines.get(i + 1)?.trim_end());
    let first = line.chars().next()?;
    let level = "=-~^+".find(first)? + 1;
    let near = words.chars().count().abs_diff(line.len()) < 3;
    let fine = near && line.len() > 1 && line.chars().all(|c| c == first);
    let begins = words.starts_with(|c: char| c.is_alphanumeric() || "`_*\"'{<$".contains(c));
    (fine && begins).then_some(level)
}

/// The sign of an item, which says how deep it is, and its words.
fn bullet(line: &str) -> Option<(String, &str)> {
    let line = line.trim_start();
    let (sign, words) = line.split_once(' ')?;
    let all = |c: char| sign.len() <= 6 && sign.chars().all(|s| s == c);
    let number = sign
        .strip_suffix('.')
        .is_some_and(|n| !n.is_empty() && n.len() < 4 && n.bytes().all(|b| b.is_ascii_digit()));
    let callout = sign.starts_with('<')
        && sign.ends_with('>')
        && sign[1..sign.len() - 1]
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b'.');
    let sign = match (number, callout) {
        (true, _) => "1.",
        (_, true) if sign.len() > 2 => "<1>",
        _ if all('*') || all('.') || sign == "-" => sign,
        _ => return None,
    };
    (!is_blank(words)).then(|| (sign.to_owned(), words.trim()))
}

/// `term:: what it means`
fn meaning(line: &str) -> Option<(String, &str, &str)> {
    let line = line.trim_start();
    let (at, sign) = ["::::", ":::", "::", ";;"].iter().find_map(|sign| {
        let mut all = line.match_indices(sign).map(|(at, _)| at);
        let ends = |at: &usize| {
            let after = &line[at + sign.len()..];
            *at > 0 && (after.is_empty() || after.starts_with([' ', '\t']))
        };
        all.find(ends).map(|at| (at, *sign))
    })?;
    Some((sign.to_owned(), &line[..at], line[at + sign.len()..].trim()))
}

fn item(line: &str) -> Option<String> {
    bullet(line)
        .map(|b| b.0)
        .or_else(|| meaning(line).map(|m| m.0))
}

impl Reader {
    fn attribute(&mut self, line: &str) {
        if let Some((name, value)) = attribute(line) {
            let value = self.filled(value);
            self.said.insert(name.to_lowercase(), value);
        }
    }

    /// A text with the values that names in it stand for.
    fn filled(&self, text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = rest.find('{') {
            out += &rest[..at];
            rest = &rest[at..];
            let name = rest[1..].split('}').next().unwrap_or("");
            let known = match name {
                "nbsp" => Some("\u{A0}"),
                "empty" | "sp" => Some(if name == "sp" { " " } else { "" }),
                "zwsp" => Some("\u{200B}"),
                "asterisk" => Some("*"),
                "plus" => Some("+"),
                "amp" => Some("&"),
                "lt" => Some("<"),
                "gt" => Some(">"),
                "apos" => Some("'"),
                name => self.said.get(&name.to_lowercase()).map(|v| &**v),
            };
            match known.filter(|_| rest.len() > name.len() + 1) {
                Some(value) => {
                    out += value;
                    rest = &rest[name.len() + 2..];
                }
                None => {
                    out.push('{');
                    rest = &rest[1..];
                }
            }
        }
        out + rest
    }

    fn blocks(&mut self, lines: &[&str]) -> Vec<Block> {
        let mut out = Vec::new();
        let mut text: Vec<&str> = Vec::new();
        let mut about = About::default();
        let mut i = 0;
        while i < lines.len() {
            let line = lines[i];
            let whole = line.trim_end();
            // Only these can end a paragraph without an empty line.
            let ends = is_blank(line)
                || fence(line).is_some()
                || whole.starts_with("|===")
                || block_line(whole);
            if !text.is_empty() && !ends {
                text.push(line);
                i += 1;
                continue;
            }
            if !text.is_empty() {
                let text = std::mem::take(&mut text);
                out.extend(self.paragraph(&text, &std::mem::take(&mut about)));
            }
            if is_blank(line) {
                i += 1;
                continue;
            }
            // ---- what is about the next block
            if let Some(id) = whole.strip_prefix("[[").and_then(|l| l.strip_suffix("]]")) {
                about.id = Some(id.split(',').next().unwrap_or(id).to_owned());
                i += 1;
                continue;
            }
            if block_line(whole) {
                about.add(&whole[1..whole.len() - 1]);
                i += 1;
                continue;
            }
            if let Some(title) = whole.strip_prefix('.')
                && !title.starts_with(['.', ' '])
                && !title.is_empty()
            {
                about.title = Some(title.to_owned());
                i += 1;
                continue;
            }
            if let Some((blocks, next)) = self.special(lines, i, &about) {
                out.extend(blocks);
                about = About::default();
                i = next.max(i + 1);
                continue;
            }
            text.push(line);
            i += 1;
        }
        if !text.is_empty() {
            out.extend(self.paragraph(&text, &about));
        }
        out
    }

    fn titled(&mut self, about: &About) -> Vec<Block> {
        let Some(title) = &about.title else {
            return Vec::new();
        };
        let mut runs = self.inline(title);
        runs.iter_mut().for_each(|r| r.style.italic = true);
        paragraph(runs).into_iter().collect()
    }

    fn paragraph(&mut self, lines: &[&str], about: &About) -> Vec<Block> {
        let first = lines[0];
        let style = about.first();
        if matches!(style, "source" | "listing" | "literal" | "synopsis")
            || first.starts_with([' ', '\t'])
        {
            let language = about.plain.get(1).map_or("", |l| l);
            let language = if style == "source" { language } else { "" };
            return [self.titled(about), vec![code(language, lines)]].concat();
        }
        // `NOTE: words`
        if let Some((name, words)) = first.split_once(": ")
            && let Some(kind) = admonition(name)
        {
            let text = [&[words][..], &lines[1..]].concat().join("\n");
            let inside = paragraph(self.inline(&text)).into_iter().collect();
            let title = about.title.as_ref().map(|t| self.inline(t));
            return vec![called(kind, title, inside)];
        }
        let ends = if style == "verse" { " +\n" } else { "\n" };
        let block = paragraph(self.inline(&lines.join(ends)));
        let block: Vec<Block> = block.into_iter().collect();
        if let Some(kind) = admonition(style) {
            let title = about.title.as_ref().map(|t| self.inline(t));
            return vec![called(kind, title, block)];
        }
        if matches!(style, "quote" | "verse") {
            return vec![self.quote(block, about)];
        }
        [self.titled(about), block].concat()
    }

    /// With who said it, and where, after it.
    fn quote(&mut self, mut inside: Vec<Block>, about: &About) -> Block {
        let from: Vec<&str> = about
            .plain
            .iter()
            .skip(1)
            .map(|p| &**p)
            .filter(|p| !p.is_empty())
            .collect();
        if !from.is_empty() {
            let runs = self.inline(&format!("— {}", from.join(", ")));
            inside.extend(paragraph(runs));
        }
        Block::Quote(inside)
    }

    fn special(&mut self, lines: &[&str], i: usize, about: &About) -> Option<(Vec<Block>, usize)> {
        let line = lines[i];
        let whole = line.trim_end();
        let old = underlined(lines, i).map(|level| (level, whole));
        if let Some((level, said)) = headed(line).or(old) {
            let runs = self.inline(said);
            if let Some(id) = &about.id {
                self.places.insert(id.to_lowercase(), words(&runs));
            }
            // AsciiDoc makes such a name of its own of every heading.
            let own: String = said
                .to_lowercase()
                .chars()
                .map(|c| if c.is_alphanumeric() { c } else { '_' })
                .collect();
            self.places.insert(format!("_{own}"), words(&runs));
            return Some((vec![heading(level, runs)], i + 1 + old.is_some() as usize));
        }
        if let Some(sign) = fence(line) {
            let ends = |l: &&str| match sign {
                '`' => l.trim_end() == "```",
                _ => l.trim_end() == whole,
            };
            let end = i + 1 + lines[i + 1..].iter().position(ends)?;
            return Some((self.fenced(sign, whole, &lines[i + 1..end], about), end + 1));
        }
        if whole.starts_with("//") {
            return Some((Vec::new(), i + 1));
        }
        if attribute(whole).is_some() {
            self.attribute(whole);
            return Some((Vec::new(), i + 1));
        }
        if matches!(whole, "'''" | "---" | "***" | "- - -" | "* * *") {
            return Some((vec![Block::Rule], i + 1));
        }
        if whole == "<<<" {
            return Some((Vec::new(), i + 1));
        }
        if whole.starts_with("|===") || whole.starts_with(",===") || whole.starts_with(":===") {
            let end = i + 1 + lines[i + 1..].iter().position(|l| l.trim_end() == whole)?;
            let mut out = self.titled(about);
            let comma = !whole.starts_with('|') || about.get("format") == Some("csv");
            out.extend(self.table(&lines[i + 1..end], about, comma));
            return Some((out, end + 1));
        }
        // ---- `name::to[words]`
        if whole.ends_with(']')
            && let Some((name, rest)) = whole.split_once("::")
            && name.chars().all(|c| c.is_alphanumeric() || c == '_')
            && let Some((to, inside)) = rest[..rest.len() - 1].split_once('[')
        {
            let to = self.filled(to);
            let blocks = match name {
                "image" => {
                    let run = self.picture(&to, inside);
                    let picture = vec![Block::Paragraph(vec![run])];
                    [picture, self.titled(about)].concat()
                }
                "video" | "audio" => {
                    let link = linked(vec![Run::text(to.clone())], &leads(&to));
                    vec![Block::Paragraph(link)]
                }
                "include" => {
                    let link = linked(vec![Run::text(to.clone())], &leads(&to));
                    vec![Block::Paragraph(link)]
                }
                "toc" | "ifdef" | "ifndef" | "endif" | "ifeval" => Vec::new(),
                _ => return None,
            };
            return Some((blocks, i + 1));
        }
        if item(line).is_some() {
            let (list, end) = self.list(lines, i, &[], about);
            let mut out = self.titled(about);
            out.push(list);
            return Some((out, end));
        }
        None
    }

    fn fenced(&mut self, sign: char, line: &str, lines: &[&str], about: &About) -> Vec<Block> {
        let style = about.first();
        let mut out = Vec::new();
        let is_code = match sign {
            '-' | '.' | '`' => true,
            '~' => matches!(style, "source" | "listing" | "literal"),
            _ => false,
        };
        if sign == '/' {
            return out;
        }
        if let Some(kind) = admonition(style).filter(|_| !is_code) {
            let title = about.title.as_ref().map(|t| self.inline(t));
            let inside = self.blocks(lines);
            return vec![called(kind, title, inside)];
        }
        out.extend(self.titled(about));
        if is_code {
            let known = matches!(style, "mermaid" | "plantuml" | "graphviz" | "ditaa");
            let language = match sign {
                '`' => line[3..].trim(),
                _ if known => style,
                _ => about.plain.get(1).map_or("", |l| l),
            };
            // `<1>` leads to what is said about the line, after the code.
            let lines: Vec<String> = lines.iter().map(|l| marked(l)).collect();
            let lines: Vec<&str> = lines.iter().map(|l| &**l).collect();
            out.push(code(language, &lines));
            return out;
        }
        match sign {
            '_' if style == "verse" => {
                let mut runs = Vec::new();
                for line in lines {
                    runs.extend(self.inline(line));
                    runs.push(broken(Style::default()));
                }
                let inside = paragraph(runs).into_iter().collect();
                out.push(self.quote(inside, about));
            }
            '_' => {
                let inside = self.blocks(lines);
                out.push(self.quote(inside, about));
            }
            '+' => {
                let language = if matches!(style, "stem" | "latexmath" | "asciimath") {
                    "latex"
                } else {
                    "html"
                };
                out.push(code(language, lines));
            }
            '*' => {
                let inside = self.blocks(lines);
                out = vec![Block::Quote([out, inside].concat())];
            }
            _ => out.extend(self.blocks(lines)),
        }
        out
    }

    /// A list, with those in it whose signs are none of its own or of the ones around it.
    fn list(
        &mut self,
        lines: &[&str],
        from: usize,
        outer: &[String],
        about: &About,
    ) -> (Block, usize) {
        let own = item(lines[from]).unwrap_or_default();
        let signs = [outer, &[own.clone()][..]].concat();
        let mut items: Vec<Item> = Vec::new();
        let mut names: Vec<Run> = Vec::new();
        let mut i = from;
        while let Some(line) = lines.get(i).filter(|l| item(l).as_ref() == Some(&own)) {
            let (name, first) = match bullet(line) {
                Some((_, words)) => (None, words),
                None => match meaning(line) {
                    Some((_, name, words)) => (Some(name), words),
                    None => break,
                },
            };
            let mut text = vec![first];
            let mut blocks: Vec<Block> = Vec::new();
            i += 1;
            let boxes = [("[ ] ", false), ("[x] ", true), ("[*] ", true)];
            let task = boxes.iter().find(|(sign, _)| first.starts_with(sign));
            if task.is_some() {
                text[0] = first[4..].trim_start();
            }
            // ---- what else is in it
            while let Some(line) = lines.get(i) {
                let blank = is_blank(line);
                if line.trim_end() == "+" {
                    self.said_in(&mut text, &mut blocks);
                    let end = attached(lines, i + 1);
                    blocks.extend(self.blocks(&lines[i + 1..end]));
                    i = end;
                    continue;
                }
                let next = (i..lines.len()).find(|n| !is_blank(lines[*n]));
                let sign = next.and_then(|n| item(lines[n]));
                match (blank, sign) {
                    // One further in, also after an empty line.
                    (_, Some(sign)) if !signs.contains(&sign) => {
                        self.said_in(&mut text, &mut blocks);
                        let at = next.unwrap_or(i);
                        let (list, end) = self.list(lines, at, &signs, &About::default());
                        blocks.push(list);
                        i = end;
                    }
                    (true, Some(_)) => {
                        i = next.unwrap_or(i);
                        break;
                    }
                    (false, Some(_)) => break,
                    // What a term means can begin after an empty line.
                    (true, None) => {
                        let fine = name.is_some()
                            && text.iter().all(|t| t.is_empty())
                            && blocks.is_empty();
                        let deep = next.filter(|n| {
                            lines[*n].starts_with([' ', '\t']) && text.iter().all(|t| !t.is_empty())
                        });
                        match next.filter(|_| fine) {
                            Some(next) if next > i => i = next,
                            _ => {
                                // Further in, it is code of the item.
                                if let Some(at) = deep {
                                    let more = |l: &&&str| !is_blank(l);
                                    let end = at + lines[at..].iter().take_while(more).count();
                                    self.said_in(&mut text, &mut blocks);
                                    blocks.push(code("", &lines[at..end]));
                                    i = end;
                                    continue;
                                }
                                break;
                            }
                        }
                    }
                    (false, None) => {
                        if fence(line).is_some()
                            || block_line(line.trim_end())
                            || headed(line).is_some()
                        {
                            break;
                        }
                        if !line.starts_with("//") {
                            text.push(line.trim());
                        }
                        i += 1;
                    }
                }
            }
            self.said_in(&mut text, &mut blocks);
            let Some(name) = name else {
                items.push(Item {
                    task: task.map(|t| t.1),
                    blocks,
                });
                continue;
            };
            if !names.is_empty() {
                names.push(Run::text(", "));
            }
            names.extend(trimmed(self.inline(name.trim())));
            // Several terms can mean the same, and only the last says what.
            let more = lines.get(i).and_then(|l| item(l)).as_ref() == Some(&own);
            if !blocks.is_empty() || !more {
                items.push(term(std::mem::take(&mut names), blocks));
            }
        }
        let numbered = own.starts_with(['.', '1', '<']);
        let start = about.get("start").and_then(|s| s.parse().ok()).unwrap_or(1);
        // Where something else ends it, that comes next.
        (list(numbered.then_some(start), items), i)
    }

    fn said_in(&mut self, text: &mut Vec<&str>, blocks: &mut Vec<Block>) {
        let words = std::mem::take(text).join("\n");
        blocks.extend(paragraph(self.inline(&words)));
    }

    fn table(&mut self, lines: &[&str], about: &About, comma: bool) -> Option<Block> {
        let first = lines.iter().position(|l| !is_blank(l))?;
        // The first line is the header if an empty one comes after it.
        let alone = first == 0 && lines.get(1).is_some_and(|l| is_blank(l));
        let mut header = about.has("header") || alone && !about.has("noheader");
        header |= about.first() == "header";
        let mut aligns = Vec::new();
        let mut styles = Vec::new();
        if let Some(columns) = about.get("cols") {
            // One number alone is how many there are.
            let count = columns.trim().parse::<usize>().ok().filter(|n| *n < 100);
            let columns = count.map_or(columns.to_owned(), |n| format!("{n}*"));
            for column in columns.split([',', ';']) {
                let column = column.trim();
                let (times, look) = match column.split_once('*') {
                    Some((n, look)) => (n.parse().unwrap_or(1), look),
                    None => (1, column),
                };
                let align = match look.chars().find(|c| "<^>".contains(*c)) {
                    Some('^') => Align::Center,
                    Some('>') => Align::Right,
                    _ => Align::None,
                };
                let style = look.chars().last().filter(char::is_ascii_lowercase);
                let times = times.min(100);
                aligns.extend(std::iter::repeat_n(align, times));
                styles.extend(std::iter::repeat_n(style, times));
            }
        }
        if comma {
            let rows = super::from_text::rows(&lines.join("\n"), ',');
            let rows = rows.iter().filter(|r| r.iter().any(|c| !c.is_empty()));
            let rows = rows.map(|r| r.iter().map(|c| trimmed(self.inline(c.trim()))).collect());
            return table(rows.collect(), aligns, header);
        }
        let mut cells: Vec<(String, String)> = Vec::new();
        let mut wide = aligns.len();
        for line in &lines[first..] {
            let mut rest = *line;
            let mut count = 0;
            let mut start = true;
            while let Some(at) = bar(rest) {
                // What is right before a bar says how the cell is: `2+|`, `a|`, `^.^s|`.
                let (before, look) = looked(&rest[..at], start);
                match cells.last_mut() {
                    Some(cell) => cell.1 += before,
                    None if !before.trim().is_empty() => return None,
                    None => {}
                }
                let times = match look.split_once('*') {
                    Some((n, _)) => n.parse().unwrap_or(1),
                    None => 1usize,
                };
                for _ in 1..times.min(50) {
                    cells.push((look.to_owned(), String::new()));
                }
                cells.push((look.to_owned(), String::new()));
                count += times;
                count += spans(look) - 1;
                rest = &rest[at + 1..];
                start = false;
            }
            if let Some(cell) = cells.last_mut() {
                cell.1 += rest;
                cell.1.push('\n');
            }
            if wide == 0 {
                wide = count;
            }
        }
        let wide = wide.max(1);
        let mut rows: Vec<Vec<Vec<Run>>> = vec![Vec::new()];
        // How many rows down a cell of an earlier one still reaches, by its column.
        let mut down: Vec<usize> = vec![0; wide];
        for (look, text) in cells {
            let row = rows.last_mut()?;
            while row.len() < wide && down[row.len()] > 0 {
                down[row.len()] -= 1;
                row.push(Vec::new());
            }
            if row.len() >= wide {
                rows.push(Vec::new());
            }
            let count = rows.len();
            let row = rows.last_mut()?;
            while row.len() < wide && down[row.len()] > 0 {
                down[row.len()] -= 1;
                row.push(Vec::new());
            }
            let text = text.replace("\\|", "|");
            let lines: Vec<&str> = text.trim().split('\n').collect();
            let own = look.chars().last().filter(char::is_ascii_lowercase);
            let style = own.or(styles
                .get(row.len())
                .copied()
                .flatten()
                .filter(|_| !header || count > 1));
            let mut runs = match matches!(style, Some('a' | 'l')) {
                true => cell(self.blocks(&lines)),
                false => {
                    let parts = text.trim().split("\n\n").map(|t| self.inline(t.trim()));
                    cell(parts.filter_map(paragraph).collect())
                }
            };
            for run in &mut runs {
                run.style.bold |= matches!(style, Some('s' | 'h'));
                run.style.italic |= style == Some('e');
                run.style.code |= style == Some('m');
            }
            let tall = look
                .split_once('+')
                .and_then(|(n, _)| n.split_once('.'))
                .and_then(|(_, n)| n.parse().ok())
                .unwrap_or(1usize);
            let from = row.len().min(wide - 1);
            let to = (from + spans(&look)).min(wide);
            row.push(runs);
            row.resize(to.max(row.len()), Vec::new());
            down[from..to]
                .iter_mut()
                .for_each(|d| *d = tall.saturating_sub(1).min(1000));
        }
        rows.retain(|r| !r.is_empty());
        table(rows, aligns, header)
    }

    // ---- in a line

    fn inline(&mut self, text: &str) -> Vec<Run> {
        let text = self.filled(text);
        self.line(&text, Style::default())
    }

    fn line(&mut self, text: &str, style: Style) -> Vec<Run> {
        let mut out = Vec::new();
        let mut said = String::new();
        let mut at = 0;
        while at < text.len() {
            let rest = &text[at..];
            if let Some(after) = rest.strip_prefix('\\')
                && after.starts_with(['*', '_', '`', '#', '^', '~', '{', '<', '[', 'h', '\\'])
            {
                let c = after.chars().next().unwrap_or(' ');
                said.push(c);
                at += 1 + c.len_utf8();
                continue;
            }
            if let Some((len, runs)) = self.mark(rest, text[..at].chars().last(), style) {
                out.push(Run::styled(entities(&std::mem::take(&mut said)), style));
                out.extend(runs);
                at += len;
                continue;
            }
            let c = rest.chars().next().unwrap_or(' ');
            if c == '\n' {
                // With the room before the next line's words.
                said.push(' ');
                at += rest.len() - rest.trim_start().len();
                continue;
            }
            said.push(c);
            at += c.len_utf8();
        }
        out.push(Run::styled(entities(&said), style));
        out
    }

    fn mark(&mut self, rest: &str, last: Option<char>, style: Style) -> Option<(usize, Vec<Run>)> {
        let first = rest.chars().next()?;
        let in_word = last.is_some_and(char::is_alphanumeric);
        // Two signs work within words, too.
        let twice = |sign: &str| {
            let inside = rest.strip_prefix(sign)?;
            let end = inside.find(sign).filter(|e| *e > 0)?;
            Some((&inside[..end], end + sign.len() * 2))
        };
        let look = |c: char| match c {
            '*' => Style {
                bold: true,
                ..style
            },
            '_' => Style {
                italic: true,
                ..style
            },
            '`' | '+' => Style {
                code: true,
                ..style
            },
            _ => Style {
                mark: true,
                ..style
            },
        };
        match first {
            // Quotes as they were written before.
            '`' if rest.starts_with("``")
                && let Some(end) = rest[2..].find("''").filter(|e| *e > 0)
                && !rest[2..2 + end].contains('`') =>
            {
                let mut runs = vec![Run::styled("“", style)];
                runs.extend(self.line(&rest[2..2 + end], style));
                runs.push(Run::styled("”", style));
                Some((end + 4, runs))
            }
            '*' | '_' | '`' | '#' => {
                let sign = &rest[..1];
                let (inside, len) = twice(&sign.repeat(2)).or_else(|| around(rest, sign, last))?;
                if first == '`' {
                    let inside = inside
                        .strip_prefix('+')
                        .and_then(|i| i.strip_suffix('+'))
                        .unwrap_or(inside);
                    let inside = entities(&inside.replace('\n', " "));
                    return Some((len, vec![Run::styled(inside, look(first))]));
                }
                Some((len, self.line(inside, look(first))))
            }
            '^' | '~' => {
                let inside = rest[1..].split(first).next()?;
                let ends = rest.len() > inside.len() + 1
                    && !inside.is_empty()
                    && !inside.contains(char::is_whitespace);
                let look = match first {
                    '^' => Style { sup: true, ..style },
                    _ => Style { sub: true, ..style },
                };
                ends.then(|| (inside.len() + 2, self.line(inside, look)))
            }
            // A line's end that stays, and text that is only itself.
            ' ' if rest.starts_with(" +\n") => Some((3, vec![broken(style)])),
            '+' => {
                let found = twice("+++")
                    .or_else(|| twice("++"))
                    .or_else(|| around(rest, "+", last))?;
                Some((found.1, vec![Run::styled(found.0, style)]))
            }
            '"' | '\'' if rest[1..].starts_with('`') => {
                let end = rest[2..].find(&format!("`{first}"))?;
                let (open, close) = if first == '"' {
                    ("“", "”")
                } else {
                    ("‘", "’")
                };
                let mut runs = vec![Run::styled(open, style)];
                runs.extend(self.line(&rest[2..2 + end], style));
                runs.push(Run::styled(close, style));
                Some((end + 4, runs))
            }
            '[' => {
                if let Some(end) = rest.strip_prefix("[[").and_then(|r| r.find("]]")) {
                    return Some((end + 4, Vec::new()));
                }
                // `[.role]#words#`
                let end = rest.find(']')?;
                let after = &rest[end + 1..];
                let role = &rest[1..end];
                if !after.starts_with('#') || role.contains(' ') {
                    return None;
                }
                let sign = if after.starts_with("##") { "##" } else { "#" };
                let to = after[sign.len()..].find(sign)?;
                let look = match role.trim_start_matches('.') {
                    "line-through" | "strike" => Style {
                        strike: true,
                        ..style
                    },
                    "underline" => Style {
                        under: true,
                        ..style
                    },
                    "small" => Style {
                        small: true,
                        ..style
                    },
                    _ => style,
                };
                let inside = &after[sign.len()..sign.len() + to];
                Some((end + 1 + to + sign.len() * 2, self.line(inside, look)))
            }
            '<' => {
                if let Some(inside) = rest.strip_prefix("<<") {
                    let end = inside.find(">>").filter(|e| *e > 0)?;
                    let (to, said) = inside[..end]
                        .split_once(',')
                        .unwrap_or((&inside[..end], ""));
                    let to = to.trim();
                    let to = if to.contains('#') {
                        leads(to)
                    } else {
                        format!("#{to}")
                    };
                    let said = match said.trim() {
                        "" => to.trim_start_matches(['#', '_']).replace('_', " "),
                        said => said.to_owned(),
                    };
                    return Some((
                        end + 4,
                        linked(self.line(&said, style), to.trim_end_matches('#')),
                    ));
                }
                let inside = rest[1..].split('>').next()?;
                (is_address(inside) && rest.len() > inside.len() + 1).then(|| {
                    (
                        inside.len() + 2,
                        linked(vec![Run::styled(inside, style)], inside),
                    )
                })
            }
            '(' => {
                // Words for an index: with two brackets they show too.
                if let Some(end) = rest.strip_prefix("(((").and_then(|r| r.find(")))")) {
                    return Some((end + 6, Vec::new()));
                }
                let end = rest.strip_prefix("((")?.find("))")?;
                Some((end + 4, self.line(&rest[2..end + 2], style)))
            }
            c if c.is_ascii_lowercase() && !in_word => self.named(rest, style),
            _ => None,
        }
    }

    /// `name:to[words]`, or an address, which can have words too.
    fn named(&mut self, rest: &str, style: Style) -> Option<(usize, Vec<Run>)> {
        let shown = |reader: &mut Self, words: &str, to: &str| {
            let words = parts(words)
                .into_iter()
                .find(|p| !p.contains('='))
                .unwrap_or("");
            let words = words.trim().trim_matches('"').trim_end_matches('^');
            match words.is_empty() {
                true => vec![Run::styled(to, style)],
                false => reader.line(words, style),
            }
        };
        if is_address(rest) && !rest.starts_with("mailto:") {
            let end = rest.find(|c: char| c.is_whitespace() || "[<>\"".contains(c));
            let end = end.unwrap_or(rest.len());
            if rest[end..].starts_with('[') {
                let len = closed(&rest[end..])?;
                let to = &rest[..end];
                let runs = shown(self, &rest[end + 1..end + len - 1], to);
                return Some((end + len, linked(runs, to)));
            }
            let to = address(rest)?;
            return Some((to.len(), linked(vec![Run::styled(to, style)], to)));
        }
        let end = rest.find(|c: char| !c.is_ascii_lowercase())?;
        let name = &rest[..end];
        let after = rest[end..].strip_prefix(':')?;
        let known = [
            "link",
            "xref",
            "image",
            "footnote",
            "footnoteref",
            "kbd",
            "btn",
            "menu",
            "mailto",
            "stem",
            "latexmath",
            "asciimath",
            "pass",
            "icon",
            "anchor",
        ];
        let open = after.find('[').filter(|_| known.contains(&name))?;
        let to = &after[..open];
        if to.contains(char::is_whitespace) && name != "menu" {
            return None;
        }
        let len = closed(&after[open..])?;
        let inside = &after[open + 1..open + len - 1];
        let whole = end + 1 + open + len;
        let runs = match name {
            "link" => {
                let runs = shown(self, inside, to);
                linked(runs, &leads(to))
            }
            "mailto" => {
                let runs = shown(self, inside, to);
                linked(runs, &format!("mailto:{to}"))
            }
            "xref" => {
                let to = if to.contains(['#', '.']) {
                    leads(to)
                } else {
                    format!("#{to}")
                };
                let runs = shown(self, inside, to.trim_start_matches(['#', '_']));
                linked(runs, &to)
            }
            "image" => vec![self.picture(to, inside)],
            "footnote" | "footnoteref" => {
                let (id, text) = match name {
                    "footnote" => (to, inside),
                    _ => inside.split_once(',').unwrap_or((inside, "")),
                };
                let known = self
                    .notes
                    .numbers
                    .get(id)
                    .copied()
                    .filter(|_| !id.is_empty());
                let number = match known {
                    Some(number) => number,
                    None => {
                        self.notes.all.push(Vec::new());
                        let number = self.notes.all.len();
                        self.notes.numbers.insert(id.to_owned(), number);
                        let runs = self.line(text, Style::default());
                        self.notes.all[number - 1] = paragraph(runs).into_iter().collect();
                        number
                    }
                };
                vec![noted(number)]
            }
            "kbd" | "stem" | "latexmath" | "asciimath" => {
                vec![Run::styled(
                    inside,
                    Style {
                        code: true,
                        ..style
                    },
                )]
            }
            "btn" => vec![Run::styled(
                inside,
                Style {
                    bold: true,
                    ..style
                },
            )],
            "menu" => {
                let words = [to, inside].into_iter().filter(|w| !w.is_empty());
                let words = words.collect::<Vec<_>>().join(" › ").replace(" > ", " › ");
                vec![Run::styled(
                    words,
                    Style {
                        bold: true,
                        ..style
                    },
                )]
            }
            "pass" => vec![Run::styled(inside, style)],
            _ => Vec::new(),
        };
        Some((whole, runs))
    }

    fn picture(&mut self, to: &str, inside: &str) -> Run {
        let mut about = About::default();
        for part in parts(inside) {
            let part = part.trim();
            match part.split_once('=') {
                Some((name, value)) if !name.contains(' ') => {
                    let value = value.trim_matches('"').to_owned();
                    about.named.push((name.to_owned(), value));
                }
                _ => about.plain.push(part.trim_matches('"').to_owned()),
            }
        }
        let folder = self
            .said
            .get("imagesdir")
            .filter(|_| !is_address(to) && !to.starts_with('/'));
        let to = match folder.map(|f| f.trim_end_matches('/')) {
            Some(folder) if !folder.is_empty() => format!("{folder}/{to}"),
            _ => to.to_owned(),
        };
        let alt = about.get("alt").unwrap_or(about.first());
        let width = about.get("width").or(about.plain.get(1).map(|w| &**w));
        let width = width.and_then(|w| w.trim_end_matches("px").parse().ok());
        let run = picture(&to, alt, width);
        match about.get("link") {
            Some(link) => linked(vec![run], link).remove(0),
            None => run,
        }
    }
}

fn admonition(name: &str) -> Option<Callout> {
    let known = ["NOTE", "TIP", "IMPORTANT", "WARNING", "CAUTION"];
    known.contains(&name).then(|| callout(name))?
}

/// `[…]` on a line of its own, which is about the next block.
fn block_line(line: &str) -> bool {
    let inside = line.strip_prefix('[').and_then(|l| l.strip_suffix(']'));
    inside.is_some_and(|i| !i.contains([']']) && !i.starts_with(' ') && i.trim() == i)
        || line.starts_with("[[") && line.ends_with("]]")
}

/// Where what a `+` attaches to an item ends.
fn attached(lines: &[&str], from: usize) -> usize {
    let mut i = from;
    while lines.get(i).is_some_and(|l| {
        block_line(l.trim_end())
            || l.starts_with('.') && !l.starts_with("..") && bullet(l).is_none()
    }) {
        i += 1;
    }
    let Some(line) = lines.get(i) else {
        return i;
    };
    let table = line.starts_with("|===");
    if fence(line).is_some() || table {
        let end = lines[i + 1..].iter().position(|l| {
            l.trim_end() == line.trim_end() || line.starts_with("```") && l.trim_end() == "```"
        });
        return end.map_or(lines.len(), |e| i + e + 2);
    }
    let ends = |l: &&str| is_blank(l) || l.trim_end() == "+" || item(l).is_some();
    lines[i..]
        .iter()
        .skip(1)
        .position(ends)
        .map_or(lines.len(), |e| i + e + 1)
}

/// How long `[…]` at the start of a text is.
fn closed(text: &str) -> Option<usize> {
    let mut depth = 0;
    let mut last = ' ';
    for (i, c) in text.char_indices() {
        depth += (c == '[') as i32 - (c == ']' && last != '\\') as i32;
        if depth == 0 {
            return Some(i + 1);
        }
        last = c;
    }
    None
}

/// The next bar in a line that isn't only itself.
fn bar(text: &str) -> Option<usize> {
    let found = text.match_indices('|').map(|(i, _)| i);
    found.into_iter().find(|i| !text[..*i].ends_with('\\'))
}

/// Text before a bar, parted from what it says about the cell after it.
fn looked(text: &str, start: bool) -> (&str, &str) {
    let at = text.rfind(char::is_whitespace).map_or(0, |i| i + 1);
    let look = &text[at..];
    let fine = !look.is_empty()
        && (at > 0 || start)
        && look
            .chars()
            .all(|c| c.is_ascii_digit() || ".+*<^>adehlmsv".contains(c))
        && look
            .trim_end_matches(|c: char| c.is_ascii_lowercase())
            .len()
            + 1
            >= look.len()
        && (look.contains(['+', '*', '<', '^', '>'])
            || look.chars().all(|c| c.is_ascii_lowercase()));
    if fine {
        (&text[..at], look)
    } else {
        (text, "")
    }
}

/// Over how many columns a cell goes: `2+` or `2.3+`.
fn spans(look: &str) -> usize {
    let count = look
        .split_once('+')
        .map(|(n, _)| n.split('.').next().unwrap_or(n));
    count
        .and_then(|n| n.parse().ok())
        .unwrap_or(1)
        .clamp(1, 100)
}

/// A line of code with `<1>` as `(1)`, and without the sign that hides it from the language.
fn marked(line: &str) -> String {
    let mut line = line.trim_end().to_owned();
    let mut tail = String::new();
    while line.ends_with('>')
        && let Some(at) = line.rfind('<')
        && !line[at + 1..line.len() - 1].is_empty()
        && line[at + 1..line.len() - 1]
            .bytes()
            .all(|b| b.is_ascii_digit())
    {
        tail = format!(" ({}){tail}", &line[at + 1..line.len() - 1]);
        line.truncate(at);
        line.truncate(line.trim_end().len());
    }
    line + &tail
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adoc_becomes_markdown() {
        let text = "= The Guide\nAnn Lee <ann@a.b>\nv1.0, 2026-01-02\n:toc:\n:product: annie\n:imagesdir: pics\n\n\
Some *bold*, _it_, `code`, #mark#, un**believ**able, x^2^, H~2~O and {product}.\nA https://a.b/c[link *here*], <<two>>, xref:other.adoc[it]. Note.footnote:[Said _once_.] +\nNext \"`quoted`\" a_b_c 2*3*4 {unknown}.\n\n\
[[two]]\n== Part two\n\n* one\nmore\n** in it\n+\n----\ncode\n----\n* [x] two\n\n//-\n. first\n. second\n\n//-\n\
term:: What it means.\nother::\n  Further in.\n\n[source,rust]\n.Main\n----\nfn main() {} // <1>\n----\n<1> It starts.\n\n\
NOTE: Mind this.\n\n[WARNING]\n.Hot\n====\nDon't touch.\n====\n\n[quote, Ann, Book]\n____\nq\n____\n\n\
[cols=\"1,>2\", options=\"header\"]\n|===\n|A |B\n\n|1\n|two\nlines\n2+|both\n|===\n\n|===\n|H |I\n\n|x |y\n|===\n\n\
// gone\n////\ngone too\n////\nimage::a.png[A lake,200]\n\n'''\n\n literal\n";
        let doc = read(text);
        let made = crate::convert::to_md(&doc, &|p| p.url.clone());
        let wanted = "# The Guide\n\nSome **bold**, *it*, `code`, <mark>mark</mark>, un**believ**able, x<sup>2</sup>, H<sub>2</sub>O and annie. A [link **here**](https://a.b/c), [two](#part-two), [it](other.md). Note.[^1]\\\nNext “quoted” a_b_c 2\\*3\\*4 {unknown}.\n\n## Part two\n";
        assert!(made.starts_with(wanted), "{made}");
        for part in [
            "- one more\n",
            "- in it\n\n    ```\n    code\n    ```\n",
            "- [x] two\n",
            "1. first\n",
            "- **term**: What it means.\n",
            "- **other**: Further in.\n",
            "*Main*\n\n```rust\nfn main() {} // (1)\n```\n\n1. It starts.\n",
            "> [!NOTE]\n> Mind this.\n",
            "> [!WARNING] Hot\n> Don't touch.\n",
            "> q\n>\n> — Ann, Book\n",
            "| A | B |\n",
            "| 1 | two lines |\n",
            "| both | |\n",
            "| H | I |\n",
            "| x | y |\n",
            "![A lake|200](pics/a.png)\n\n---\n\n```\nliteral\n```\n",
            "[^1]: Said *once*.\n",
        ] {
            assert!(
                squeezed(&made).contains(&squeezed(part)),
                "{part:?} in {made}"
            );
        }
        assert!(!made.contains("gone"), "{made}");
        assert_eq!(doc.fields[1], ("date".into(), "2026-01-02".into()));
    }
}
