//! To markdown, as one would type it: what is imported and pasted ends up as this.

use super::{Block, Doc, Item, List, Picture, Run, Style, Table, What};

/// `place` gives the address of a picture.
pub fn write(doc: &Doc, place: &dyn Fn(&Picture) -> String) -> String {
    let writer = Writer { place };
    let mut out = writer.blocks(&doc.blocks, false);
    for (i, note) in doc.notes.iter().enumerate() {
        let sign = format!("[^{}]: ", i + 1);
        let text = writer.blocks(note, false);
        separate(&mut out);
        out += &indented(&text, &sign, "    ");
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

struct Writer<'a> {
    place: &'a dyn Fn(&Picture) -> String,
}

#[derive(Clone, Copy, PartialEq)]
enum Place {
    Lines,
    Heading,
    Cell,
}

fn separate(out: &mut String) {
    if !out.is_empty() {
        out.push_str("\n\n");
    }
}

/// Puts one thing before the first line, and another before the others that aren't empty.
fn indented(text: &str, first: &str, others: &str) -> String {
    let mut out = String::from(first);
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
            if !line.is_empty() {
                out.push_str(others);
            }
        }
        out.push_str(line);
    }
    out.truncate(out.trim_end().len());
    out
}

fn quoted(text: &str) -> String {
    let lines = text.split('\n').map(|line| match line {
        "" => ">".to_owned(),
        line => format!("> {line}"),
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// As many of a letter as are more than there are of it in a row in some text.
fn fence(text: &str, letter: char, least: usize) -> String {
    let (mut most, mut now) = (0, 0);
    for c in text.chars() {
        now = if c == letter { now + 1 } else { 0 };
        most = most.max(now);
    }
    letter.to_string().repeat(least.max(most + 1))
}

impl Writer<'_> {
    fn blocks(&self, blocks: &[Block], tight: bool) -> String {
        let mut out = String::new();
        // Two lists on end would be one, but for another sign.
        let mut other = false;
        for (i, block) in blocks.iter().enumerate() {
            let listed = matches!(block, Block::List(_));
            let same = match (block, i.checked_sub(1).map(|i| &blocks[i])) {
                (Block::List(a), Some(Block::List(b))) => a.start.is_some() == b.start.is_some(),
                _ => false,
            };
            other = same && !other;
            let text = match block {
                Block::List(list) => self.list(list, other),
                block => self.block(block),
            };
            if text.is_empty() {
                continue;
            }
            match tight && listed && !out.is_empty() {
                true => out.push('\n'),
                false => separate(&mut out),
            }
            out += &text;
        }
        out
    }

    fn block(&self, block: &Block) -> String {
        match block {
            Block::Paragraph(runs) => {
                let text = self.line(runs, Place::Lines);
                let lines = text.trim_matches(['\n', ' ']).split('\n').map(as_text);
                lines.collect::<Vec<_>>().join("\n")
            }
            Block::Heading(level, runs) => {
                let text = self.line(runs, Place::Heading);
                let text = text.trim();
                // A number sign at the end would be taken for a mark.
                let text = match text.strip_suffix('#') {
                    Some(before) if !before.ends_with('\\') => format!("{before}\\#"),
                    _ => text.to_owned(),
                };
                match text.is_empty() {
                    true => String::new(),
                    false => format!("{} {text}", "#".repeat((*level).clamp(1, 6) as usize)),
                }
            }
            Block::Rule => "---".into(),
            Block::Code(language, text) => fenced(language, text),
            Block::Diagram(_, source) => fenced("mermaid", source),
            Block::Quote(inside) => match self.blocks(inside, false) {
                text if text.is_empty() => text,
                text => quoted(&text),
            },
            Block::Callout(callout, title, inside) => {
                let name = callout.name();
                let said = super::words(title).trim().to_lowercase();
                let own = crate::page::named(name).to_lowercase();
                let title = match said == name || said == own {
                    true => String::new(),
                    false => format!(" {}", self.line(title, Place::Heading).trim()),
                };
                let head = format!("> [!{}]{}", name.to_uppercase(), title.trim_end());
                match self.blocks(inside, false) {
                    text if text.is_empty() => head,
                    text => format!("{head}\n{}", quoted(&text)),
                }
            }
            Block::List(list) => self.list(list, false),
            Block::Table(table) => self.table(table),
            Block::Middle(inside) => match self.blocks(inside, false) {
                text if text.is_empty() => text,
                text => format!("<div align=\"center\">\n\n{text}\n\n</div>"),
            },
        }
    }

    fn list(&self, list: &List, other: bool) -> String {
        let mut out = String::new();
        for (i, Item { task, blocks }) in list.items.iter().enumerate() {
            let sign = match list.start {
                Some(n) => format!("{}{} ", n + i as u64, if other { ')' } else { '.' }),
                None => format!("{} ", if other { '*' } else { '-' }),
            };
            let others = " ".repeat(sign.len());
            let sign = match task {
                Some(true) => sign + "[x] ",
                Some(false) => sign + "[ ] ",
                None => sign,
            };
            let mut text = self.blocks(blocks, list.tight);
            if task.is_none() && ["[ ] ", "[x] ", "[X] "].iter().any(|t| text.starts_with(t)) {
                text.insert(0, '\\');
            }
            match list.tight {
                true if !out.is_empty() => out.push('\n'),
                _ => separate(&mut out),
            }
            out += &indented(&text, &sign, &others);
        }
        out
    }

    fn table(&self, table: &Table) -> String {
        let cell = |runs: &Vec<Run>| self.line(runs, Place::Cell).trim().to_owned();
        let rows = table.rows.iter().map(|row| row.iter().map(cell).collect());
        let table = crate::table::Table {
            rows: rows.collect(),
            aligns: table.aligns.clone(),
        };
        match table.aligns.is_empty() {
            true => String::new(),
            false => table.written().lines.join("\n"),
        }
    }

    /// A line's text with its marks.
    fn line(&self, runs: &[Run], place: Place) -> String {
        // What is only space has no look, but for lines under and through it.
        let mut runs: Vec<Run> = runs.to_vec();
        for run in &mut runs {
            if matches!(&run.what, What::Text(t) if t.trim().is_empty()) || run.what == What::Break
            {
                run.style = Style::default();
            }
        }
        // Between two of the same look it has that look, so that the marks go on over it.
        for i in 1..runs.len().max(1) - 1 {
            let (before, after) = (&runs[i - 1], &runs[i + 1]);
            let empty = matches!(&runs[i].what, What::Text(t) if t.trim().is_empty());
            if empty && before.style == after.style && !before.style.code {
                runs[i].style = before.style;
            }
        }
        while runs.last().is_some_and(|r| r.what == What::Break) {
            runs.pop();
        }
        let mut out = String::new();
        self.marked(&runs, 0, place, None, &mut out);
        out
    }

    /// Writes runs with the marks from the `depth`th on. `next` is the letter after them.
    fn marked(
        &self,
        runs: &[Run],
        depth: usize,
        place: Place,
        next: Option<char>,
        out: &mut String,
    ) {
        type Has = fn(&Style) -> bool;
        const MARKS: [(Has, &str, &str); 8] = [
            (|s| s.bold, "**", "strong"),
            (|s| s.italic, "*", "em"),
            (|s| s.strike, "~~", "del"),
            (|s| s.mark, "", "mark"),
            (|s| s.under, "", "u"),
            (|s| s.small, "", "small"),
            (|s| s.sup, "", "sup"),
            (|s| s.sub, "", "sub"),
        ];
        if depth > MARKS.len() {
            for (i, run) in runs.iter().enumerate() {
                self.run(run, place, runs.get(i + 1), out);
            }
            return;
        }
        let mut at = 0;
        while at < runs.len() {
            let key = |run: &Run| match depth {
                0 => (run.link.clone(), false),
                _ => (None, MARKS[depth - 1].0(&run.style)),
            };
            let now = key(&runs[at]);
            let end = runs[at..].iter().position(|r| key(r) != now);
            let end = end.map_or(runs.len(), |i| at + i);
            let group = &runs[at..end];
            let after = runs[end..].iter().find_map(|r| match &r.what {
                What::Text(text) => text.chars().next(),
                _ => Some(' '),
            });
            let after = after.or(next);
            at = end;
            if now == (None, false) {
                self.marked(group, depth + 1, place, after, out);
                continue;
            }
            let mut inner = String::new();
            // What comes after what is inside is a mark or a bracket.
            let ends = if now.0.is_some() { Some(']') } else { after };
            self.marked(group, depth + 1, place, ends, &mut inner);
            let words = inner.trim();
            let lead = inner.len() - inner.trim_start().len();
            out.push_str(&inner[..lead]);
            if words.is_empty() {
                continue;
            }
            match &now.0 {
                Some(link) => linked(words, link, group, out),
                None => {
                    let (_, mark, tag) = MARKS[depth - 1];
                    // Marks between a letter and a sign don't count as marks.
                    let bare = words.trim_matches(['*', '~']);
                    let sign = |c: Option<char>| c.is_some_and(|c| !c.is_alphanumeric());
                    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
                    let trails = inner.trim_end().len() < inner.len();
                    let broken = sign(bare.chars().next()) && word(out.chars().last())
                        || sign(bare.chars().last()) && !trails && word(after);
                    match mark.is_empty() || broken {
                        true => *out += &format!("<{tag}>{words}</{tag}>"),
                        false => *out += &format!("{mark}{words}{mark}"),
                    }
                }
            }
            out.push_str(&inner[lead + words.len()..]);
        }
    }

    fn run(&self, run: &Run, place: Place, next: Option<&Run>, out: &mut String) {
        match &run.what {
            What::Text(text) if run.style.code && !text.trim().is_empty() => {
                let text = text.replace('\n', " ");
                let text = match place {
                    Place::Cell => text.replace('|', "\\|"),
                    _ => text,
                };
                let marks = fence(&text, '`', 1);
                let room = text.starts_with('`') || text.ends_with('`');
                let room = if room { " " } else { "" };
                *out += &format!("{marks}{room}{text}{room}{marks}");
            }
            What::Text(text) => {
                let next = next.map(|r| matches!(r.what, What::Text(_)));
                escape(text, place, run.link.is_some(), next == Some(false), out)
            }
            What::Break => match place {
                Place::Lines => {
                    out.truncate(out.trim_end_matches(' ').len());
                    out.push_str("\\\n");
                }
                Place::Heading => out.push(' '),
                Place::Cell => out.push_str("<br>"),
            },
            What::Note(n) => *out += &format!("[^{n}]"),
            What::Picture(picture) => {
                let mut alt = String::new();
                escape(
                    &picture.alt.replace('\n', " "),
                    place,
                    true,
                    false,
                    &mut alt,
                );
                let natural = picture.media.as_ref().map(|m| m.wide);
                let own = |w: &f32| natural.is_none_or(|n| (n - w).abs() > n * 0.03);
                let width = picture.width.filter(own).map(|w| w.round());
                let width = width.map_or(String::new(), |w| match place {
                    Place::Cell => format!("\\|{w}"),
                    _ => format!("|{w}"),
                });
                *out += &format!("![{alt}{width}]({})", (self.place)(picture));
            }
        }
    }
}

fn fenced(language: &str, text: &str) -> String {
    let marks = fence(text, '`', 3);
    format!(
        "{marks}{}\n{text}\n{marks}",
        language.replace(['`', '\n'], "")
    )
}

fn linked(words: &str, link: &str, group: &[Run], out: &mut String) {
    let link = link.trim();
    let said = super::words(group);
    let plain = group.iter().all(|r| r.style == Style::default());
    let bare = link.strip_prefix("mailto:").unwrap_or(link);
    let whole = link.contains("://") || link.starts_with("mailto:");
    if plain && whole && said.trim() == bare && !bare.contains([' ', '<', '>']) {
        return *out += &format!("<{bare}>");
    }
    if link.is_empty() {
        return *out += words;
    }
    // With an exclamation mark before it, this would be a picture.
    if out.ends_with('!') {
        out.pop();
        out.push_str("\\!");
    }
    let whole = link.contains(':') || link.starts_with('#');
    let link = match whole {
        true => link
            .replace(' ', "%20")
            .replace('(', "%28")
            .replace(')', "%29")
            .replace('<', "%3C")
            .replace('>', "%3E")
            .replace('\\', "%5C"),
        false => link
            .replace(' ', "%20")
            .replace('(', "%28")
            .replace(')', "%29"),
    };
    *out += &format!("[{words}]({link})");
}

/// Puts a stroke before what would be a mark.
fn escape(text: &str, place: Place, linked: bool, before_other: bool, out: &mut String) {
    let all: Vec<char> = text.chars().collect();
    for (i, c) in all.iter().enumerate() {
        let next = all.get(i + 1).copied();
        let last = if i > 0 {
            Some(all[i - 1])
        } else {
            out.chars().last()
        };
        let rest = &all[i + 1..];
        let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let stroke = match c {
            '\\' => next.is_none_or(|n| n.is_ascii_punctuation() || n == '\n'),
            '`' | '*' => true,
            '_' => !(word(last) && word(next)),
            '~' => next == Some('~') || last == Some('~'),
            '|' => place == Place::Cell,
            '[' => {
                let end = rest.iter().position(|c| *c == ']');
                let after = end.map(|e| rest.get(e + 1).copied());
                linked
                    || matches!(next, Some('^' | '[' | '!'))
                    || match after {
                        None => true,
                        Some(after) => {
                            matches!(after, Some('(' | '[' | ':'))
                                || after.is_none() && before_other
                        }
                    }
            }
            ']' => linked,
            '<' => next.is_none_or(|n| n.is_ascii_alphabetic() || matches!(n, '/' | '!' | '?')),
            '&' => {
                let end = rest.iter().take(32).position(|c| *c == ';');
                end.is_some_and(|e| {
                    let named = |c: &char| c.is_ascii_alphanumeric() || *c == '#';
                    e > 0 && rest[..e].iter().all(named)
                })
            }
            '$' => {
                let shut = |i: usize| rest[i] == '$' && (i == 0 || !rest[i - 1].is_whitespace());
                next.is_some_and(|n| !n.is_whitespace()) && (0..rest.len()).any(shut)
            }
            '!' => next.is_none() && before_other,
            _ => false,
        };
        if stroke {
            out.push('\\');
        }
        out.push(match c {
            '\n' if place != Place::Lines => ' ',
            c => *c,
        });
    }
}

/// A line of a paragraph that would begin something else, so that it doesn't.
fn as_text(line: &str) -> String {
    let line = line.trim_start();
    let after = |n: usize| matches!(line.as_bytes().get(n), None | Some(b' ' | b'\t'));
    let signs = line.len() - line.trim_start_matches('#').len();
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let only = |c: char| !line.is_empty() && line.trim_end().chars().all(|l| l == c);
    let at = match line.bytes().next() {
        Some(b'#') if signs <= 6 && after(signs) => 0,
        Some(b'-' | b'+') if after(1) => 0,
        Some(b'>') => 0,
        _ if only('=') || only('-') => 0,
        _ if (1..10).contains(&digits)
            && matches!(line.as_bytes().get(digits), Some(b'.' | b')'))
            && after(digits + 1) =>
        {
            digits
        }
        _ => return line.to_owned(),
    };
    format!("{}\\{}", &line[..at], &line[at..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::{Around, from_md};
    use std::path::Path;

    fn read(text: &str) -> Doc {
        let measure = |text: &str, size: f32, _: bool| text.len() as f32 * size;
        from_md(text, &Around::new(None, Path::new(""), &measure))
    }

    fn again(text: &str) -> String {
        write(&read(text), &|p| p.url.clone())
    }

    #[test]
    fn markdown_stays_what_it_is() {
        for text in [
            "# One *two* `three`\n\nWords **bold *both* bold** ~~gone~~ and [a link](b.md#c).\n",
            "- a\n- b\n  - c\n\n    more\n- d\n",
            "- [ ] a\n- [x] b\n\n---\n\n3. c\n4. d\n",
            "- a\n\n* b\n",
            "> [!NOTE] Title\n> Text\n>\n> - a\n\n> Quote\n",
            "```rust\nfn a() {}\n```\n\n````\n```\n````\n",
            "| a   |   b |\n| --- | --: |\n| c\\|d | `e`<br>f |\n",
            "One[^1] two\\\nthree H<sub>2</sub>O.\n\n[^1]: A note.\n\n    More of it.\n",
            "![alt|40](a%20b.png) and <https://example.com/a_b>\n",
        ] {
            let doc = read(text);
            assert_eq!(
                read(&again(text)).blocks,
                doc.blocks,
                "{text}\n{}",
                again(text)
            );
        }
        let text = "# One\n\nWords **bold** and *more*.\n\n- a\n- b\n\n1. c\n\n   d\n\n2. e\n";
        assert_eq!(again(text), text);
    }

    /// Text that looks like marks comes back as the same text.
    #[test]
    fn text_stays_text() {
        for text in [
            "a * b * c",
            "*a*",
            "snake_case and _this_",
            "# no",
            "1. no",
            "- no",
            "+",
            "> no",
            "[a](b)",
            "[a]: b",
            "[^1]",
            "<b>",
            "&amp; & a",
            "`a`",
            "~~a~~",
            "$a$",
            "a\\*b",
            "---",
            "===",
            "| a |",
            "![a](b)",
            "2023) x",
            "a < b > c",
            "C:\\new\\[x]",
            "Hi! [there]",
        ] {
            let block = Block::Paragraph(vec![Run::text(text)]);
            let doc = Doc {
                blocks: vec![block.clone()],
                ..Doc::default()
            };
            let md = write(&doc, &|p| p.url.clone());
            assert_eq!(read(&md).blocks, [block], "{md}");
            let bold = Style {
                bold: true,
                ..Style::default()
            };
            let runs = vec![Run::text("x"), Run::styled(text, bold), Run::text("y")];
            let doc = Doc {
                blocks: vec![Block::Paragraph(runs.clone())],
                ..Doc::default()
            };
            let md = write(&doc, &|p| p.url.clone());
            assert_eq!(read(&md).blocks, [Block::Paragraph(runs)], "{md}");
        }
    }
}
