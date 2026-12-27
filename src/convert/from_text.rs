//! From text without marks: what it says by how it is laid out, and tables by their commas.

use super::{Block, Doc, Entry, Run, Style, Table, What, nested};
use crate::md::Align;

/// The item of a list that a line begins, how deep it is, and its number.
fn item(line: &str) -> Option<(usize, Option<u64>, &str)> {
    let words = line.trim_start();
    let level = (line.len() - words.len()) / 2;
    for sign in ["• ", "◦ ", "▪ ", "‣ ", "- ", "* ", "– ", "•\t"] {
        if let Some(rest) = words.strip_prefix(sign) {
            return Some((level, None, rest.trim_start()));
        }
    }
    let digits = words.bytes().take_while(u8::is_ascii_digit).count();
    let rest = words[digits..].strip_prefix(['.', ')'])?;
    let number = words[..digits].parse().ok().filter(|_| digits < 4)?;
    let rest = rest.strip_prefix([' ', '\t'])?;
    Some((level, Some(number), rest.trim_start()))
}

pub fn plain(text: &str) -> Doc {
    let text = text.replace("\r\n", "\n").replace('\t', "    ");
    let mut out = Vec::new();
    // Lines that were broken at the same width are one paragraph; short ones stand alone.
    let lines = || text.lines().filter(|l| !l.trim().is_empty());
    let mut widths: Vec<usize> = lines().map(|l| l.chars().count()).collect();
    widths.sort_unstable();
    let wide = widths.get(widths.len() * 9 / 10).copied().unwrap_or(0);
    let wrapped = (50..=100).contains(&wide);
    let mut entries: Vec<Entry> = Vec::new();
    let all: Vec<&str> = text.lines().map(str::trim_end).collect();
    for group in all.split(|l| l.is_empty()) {
        if group.is_empty() {
            continue;
        }
        let first = item(group[0]);
        if first.is_none() && !entries.is_empty() {
            out.extend(nested(std::mem::take(&mut entries)));
        }
        if first.is_none() && group.iter().all(|l| l.starts_with("    ")) {
            let code = group.iter().map(|l| &l[4..]).collect::<Vec<_>>().join("\n");
            match out.last_mut() {
                Some(Block::Code(_, text)) => *text += &format!("\n\n{code}"),
                _ => out.push(Block::Code(String::new(), code)),
            }
            continue;
        }
        let mut group = group;
        // A line with a line of signs under it is a heading.
        if let [title, under, rest @ ..] = group {
            let sign = under.trim();
            let only = |c: char| sign.len() > 2 && sign.chars().all(|s| s == c);
            let level = if only('=') { 1 } else { 2 };
            if first.is_none() && (only('=') || only('-') || only('~')) {
                out.push(Block::Heading(level, vec![Run::text(title.trim())]));
                group = rest;
            }
        }
        let mut runs: Vec<Run> = Vec::new();
        for (i, line) in group.iter().enumerate() {
            if let Some((level, start, words)) = item(line) {
                if !runs.is_empty() {
                    out.push(Block::Paragraph(std::mem::take(&mut runs)));
                }
                entries.push(Entry {
                    level,
                    start,
                    task: None,
                    blocks: vec![Block::Paragraph(vec![Run::text(words)])],
                });
                continue;
            }
            // Under an item, a line goes on with it.
            if let Some(entry) = entries.last_mut()
                && let Some(Block::Paragraph(runs)) = entry.blocks.last_mut()
                && line.starts_with(' ')
            {
                runs.push(Run::text(format!(" {}", line.trim())));
                continue;
            }
            if !entries.is_empty() {
                out.extend(nested(std::mem::take(&mut entries)));
            }
            if i > 0 && !runs.is_empty() {
                let next = line.split(' ').next().unwrap_or("").chars().count();
                let full = group[i - 1].chars().count() + 1 + next > wide;
                match wrapped && full {
                    true => runs.push(Run::text(" ")),
                    false => runs.push(Run {
                        what: What::Break,
                        style: Style::default(),
                        link: None,
                    }),
                }
            }
            runs.push(Run::text(line.trim()));
        }
        if !runs.is_empty() {
            out.push(Block::Paragraph(super::tidy(runs)));
        }
    }
    out.extend(nested(entries));
    Doc {
        blocks: out.into_iter().map(merged).collect(),
        ..Doc::default()
    }
}

fn merged(block: Block) -> Block {
    match block {
        Block::List(mut list) => {
            for item in &mut list.items {
                let blocks = std::mem::take(&mut item.blocks);
                item.blocks = blocks.into_iter().map(merged).collect();
            }
            Block::List(list)
        }
        Block::Paragraph(runs) => Block::Paragraph(super::tidy(runs)),
        block => block,
    }
}

/// The rows of a file whose cells are parted by a letter, which can be in quotes.
pub(super) fn rows(text: &str, sign: char) -> Vec<Vec<String>> {
    let mut out = vec![vec![String::new()]];
    let mut quoted = false;
    let mut letters = text.chars().peekable();
    while let Some(c) = letters.next() {
        let row = out.last_mut().expect("there is always one");
        let cell = row.last_mut().expect("a row has a cell");
        match c {
            '"' if quoted => match letters.next_if_eq(&'"') {
                Some(_) => cell.push('"'),
                None => quoted = false,
            },
            '"' if cell.is_empty() => quoted = true,
            c if quoted => cell.push(c),
            c if c == sign => row.push(String::new()),
            '\r' if letters.peek() == Some(&'\n') => {}
            '\n' | '\r' => out.push(vec![String::new()]),
            c => cell.push(c),
        }
    }
    out.retain(|row| row.iter().any(|c| !c.trim().is_empty()));
    out
}

/// A table from its file, whatever its cells are parted by.
pub fn csv(text: &str) -> Doc {
    let count = |sign: &char| {
        // The one that parts the most rows into as many cells.
        let rows = rows(text.get(..text.len().min(20_000)).unwrap_or(text), *sign);
        let first = rows.first().map_or(0, Vec::len);
        let same = rows.iter().filter(|r| r.len() == first).count();
        if first < 2 { 0 } else { same * 100 + first }
    };
    let sign = ['\t', ',', ';', '|'].into_iter().rev().max_by_key(count);
    let block = table(rows(text, sign.unwrap_or(','))).map(Block::Table);
    Doc {
        blocks: block.into_iter().collect(),
        ..Doc::default()
    }
}

/// What was copied from a spreadsheet, if a text looks like that.
pub fn sheet(text: &str) -> Option<Block> {
    let text = text.trim_end_matches(['\r', '\n']);
    if !text.contains('\t')
        || text
            .lines()
            .any(|l| l.starts_with('\t') && l.trim().is_empty())
    {
        return None;
    }
    let rows = rows(text, '\t');
    let columns = rows.first()?.len();
    let same = rows.len() > 1 && columns > 1 && rows.iter().all(|r| r.len() == columns);
    let code = text.lines().all(|l| l.starts_with('\t'));
    (same && !code).then(|| table(rows).map(Block::Table))?
}

fn table(rows: Vec<Vec<String>>) -> Option<Table> {
    let columns = rows.iter().map(Vec::len).max()?;
    let number = |cell: &str| {
        let cell = cell.trim().trim_matches(['%', '$', '€', '£', ' ']);
        !cell.is_empty()
            && cell.contains(|c: char| c.is_ascii_digit())
            && cell
                .chars()
                .all(|c| c.is_ascii_digit() || ".,-+ ()\u{A0}".contains(c))
    };
    let align = |i: usize| {
        let mut cells = rows.iter().skip(1).filter_map(|r| r.get(i));
        let some = rows.len() > 1
            && rows
                .iter()
                .skip(1)
                .any(|r| r.get(i).is_some_and(|c| number(c)));
        match some && cells.all(|c| c.trim().is_empty() || number(c)) {
            true => Align::Right,
            false => Align::None,
        }
    };
    let aligns = (0..columns).map(align).collect();
    let cell = |text: &String| {
        let mut runs = Vec::new();
        for (i, line) in text.trim().lines().enumerate() {
            if i > 0 {
                runs.push(Run {
                    what: What::Break,
                    style: Style::default(),
                    link: None,
                });
            }
            if !line.is_empty() {
                runs.push(Run::text(line));
            }
        }
        runs
    };
    let rows = rows.iter().map(|row| {
        let mut row: Vec<_> = row.iter().map(cell).collect();
        row.resize(columns, Vec::new());
        row
    });
    let rows = rows.collect();
    Some(Table { aligns, rows })
}
