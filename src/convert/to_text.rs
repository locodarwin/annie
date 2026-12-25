//! To plain text, for places that know no markup.

use super::{Block, Doc, Item, Run, What, words};

pub fn write(doc: &Doc) -> String {
    let mut out = blocks(&doc.blocks);
    if !doc.notes.is_empty() {
        out.push(String::new());
        for (i, note) in doc.notes.iter().enumerate() {
            let sign = format!("[{}] ", i + 1);
            out.extend(under(blocks(note), &sign));
        }
    }
    let mut text = out.join("\n");
    text.push('\n');
    text
}

/// Lines after a sign, with the rest as far in as the first.
fn under(lines: Vec<String>, sign: &str) -> Vec<String> {
    let room = " ".repeat(sign.chars().count());
    let line = |(i, line): (usize, String)| match i {
        0 => format!("{sign}{line}"),
        _ if line.is_empty() => line,
        _ => format!("{room}{line}"),
    };
    lines.into_iter().enumerate().map(line).collect()
}

/// Lines a little further in.
fn inward(lines: Vec<String>) -> impl Iterator<Item = String> {
    let line = |line: String| match line.is_empty() {
        true => line,
        false => format!("  {line}"),
    };
    lines.into_iter().map(line)
}

fn blocks(blocks: &[Block]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for block in blocks {
        if !out.is_empty() {
            out.push(String::new());
        }
        out.extend(one(block));
    }
    out
}

fn said(runs: &[Run]) -> String {
    let mut out = String::new();
    for (i, run) in runs.iter().enumerate() {
        match &run.what {
            What::Text(text) => out.push_str(text),
            What::Break => out.push('\n'),
            What::Note(number) => out.push_str(&format!("[{number}]")),
            What::Picture(picture) if !picture.alt.is_empty() => {
                out.push_str(&format!("[{}]", picture.alt));
            }
            What::Picture(_) => {}
        }
        // Where a link leads is said after its last piece.
        let ends = runs.get(i + 1).is_none_or(|next| next.link != run.link);
        if let Some(link) = run.link.as_ref().filter(|_| ends)
            && link.contains("://")
            && !out.ends_with(&**link)
        {
            out.push_str(&format!(" ({link})"));
        }
    }
    out
}

fn item(item: &Item, sign: String) -> Vec<String> {
    let sign = match item.task {
        Some(true) => "[x] ".into(),
        Some(false) => "[ ] ".into(),
        None => sign,
    };
    let mut lines: Vec<String> = Vec::new();
    for block in &item.blocks {
        // A list right after the item's words belongs to them.
        if !lines.is_empty() && !matches!(block, Block::List(_)) {
            lines.push(String::new());
        }
        lines.extend(one(block));
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    under(lines, &sign)
}

fn one(block: &Block) -> Vec<String> {
    let split = |text: String| text.split('\n').map(str::to_owned).collect::<Vec<_>>();
    match block {
        Block::Paragraph(runs) => split(said(runs)),
        Block::Heading(level, runs) => {
            let mut lines = split(said(runs));
            if *level < 3 {
                let wide = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
                lines.push(if *level == 1 { "=" } else { "-" }.repeat(wide));
            }
            lines
        }
        Block::Rule => vec!["-".repeat(40)],
        Block::Code(_, text) | Block::Diagram(_, text) => {
            text.lines().map(|l| format!("    {l}")).collect()
        }
        Block::Quote(inside) => inward(blocks(inside)).collect(),
        Block::Callout(_, title, inside) => {
            let mut lines = vec![format!("{}:", words(title))];
            lines.extend(inward(blocks(inside)));
            lines
        }
        Block::Middle(inside) => blocks(inside),
        Block::List(list) => {
            let mut lines = Vec::new();
            for (i, one) in list.items.iter().enumerate() {
                if i > 0 && !list.tight {
                    lines.push(String::new());
                }
                let sign = match list.start {
                    Some(start) => format!("{}. ", start + i as u64),
                    None => "- ".into(),
                };
                lines.extend(item(one, sign));
            }
            lines
        }
        Block::Table(table) => {
            let cell = |runs: &Vec<Run>| said(runs).replace('\n', " ");
            let rows: Vec<Vec<String>> = table
                .rows
                .iter()
                .map(|r| r.iter().map(cell).collect())
                .collect();
            let wide = |s: &str| s.chars().count();
            let widths: Vec<usize> = (0..table.aligns.len())
                .map(|i| {
                    rows.iter()
                        .filter_map(|r| r.get(i))
                        .map(|c| wide(c))
                        .max()
                        .unwrap_or(0)
                })
                .collect();
            let mut lines = Vec::new();
            for (i, row) in rows.iter().enumerate() {
                let cells = row.iter().zip(&widths).zip(&table.aligns);
                let cells = cells.map(|((c, w), align)| {
                    let left = w - wide(c);
                    let before = match align {
                        crate::md::Align::Right => left,
                        crate::md::Align::Center => left / 2,
                        _ => 0,
                    };
                    format!("{}{c}{}", " ".repeat(before), " ".repeat(left - before))
                });
                let line = cells.collect::<Vec<_>>().join("   ");
                lines.push(line.trim_end().to_owned());
                if i == 0 {
                    let rules: Vec<String> = widths.iter().map(|w| "-".repeat(*w)).collect();
                    lines.push(rules.join("   "));
                }
            }
            lines
        }
    }
}
