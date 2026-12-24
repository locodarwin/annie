//! A table's source: its cells, and how it is written so that its columns line up.

use std::ops::Range;

use crate::md::{Align, cells};
use crate::unicode;

/// A cell wider than this doesn't make the others as wide.
const WIDEST: usize = 72;

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    /// The first is the header. Each has at least as many cells as there are columns.
    pub rows: Vec<Vec<String>>,
    pub aligns: Vec<Align>,
}

/// A table's lines, and where the text of each cell is in them.
pub struct Written {
    pub lines: Vec<String>,
    pub cells: Vec<Vec<Range<usize>>>,
}

/// Which line a row is on, with the one under the header in between.
pub fn line_of(row: usize) -> usize {
    row + (row > 0) as usize
}

impl Table {
    /// From the lines, of which the second is the one under the header.
    pub fn read(lines: &[&str], aligns: &[Align]) -> Self {
        let rows = lines.iter().enumerate().filter(|(i, _)| *i != 1);
        let rows = rows.map(|(_, line)| {
            let mut row: Vec<_> = cells(line).into_iter().map(|c| line[c].into()).collect();
            row.resize(row.len().max(aligns.len()), String::new());
            row
        });
        Table {
            rows: rows.collect(),
            aligns: aligns.to_vec(),
        }
    }

    pub fn written(&self) -> Written {
        let columns = self.rows.iter().map(Vec::len).max().unwrap_or(0);
        let width = |column: usize| {
            let cells = self.rows.iter().filter_map(|row| row.get(column));
            let wide = cells.map(|c| unicode::width(c)).filter(|w| *w <= WIDEST);
            wide.max().unwrap_or(0).max(3)
        };
        let widths: Vec<_> = (0..columns).map(width).collect();
        let mut written = Written {
            lines: Vec::new(),
            cells: Vec::new(),
        };
        for (i, row) in self.rows.iter().enumerate() {
            let mut line = String::from("|");
            let mut places = Vec::new();
            for (column, cell) in row.iter().enumerate() {
                let spare = widths[column].saturating_sub(unicode::width(cell));
                let before = match self.aligns.get(column) {
                    Some(Align::Right) => spare,
                    Some(Align::Center) => spare / 2,
                    _ => 0,
                };
                line.push_str(&" ".repeat(before + 1));
                places.push(line.len()..line.len() + cell.len());
                line.push_str(cell);
                line.push_str(&" ".repeat(spare - before + 1));
                line.push('|');
            }
            written.lines.push(line);
            written.cells.push(places);
            if i == 0 {
                let under = self.aligns.iter().zip(&widths).map(|(align, width)| {
                    let dashes = |less: usize| "-".repeat(width - less);
                    match align {
                        Align::None => format!(" {} |", dashes(0)),
                        Align::Left => format!(" :{} |", dashes(1)),
                        Align::Center => format!(" :{}: |", dashes(2)),
                        Align::Right => format!(" {}: |", dashes(1)),
                    }
                });
                written
                    .lines
                    .push(format!("|{}", under.collect::<String>()));
            }
        }
        written
    }
}

/// Whether the columns of these lines line up, leaving out one that was just written in.
pub fn lines_up(lines: &[&str], except: usize) -> bool {
    let bars = |line: &str| {
        let (mut at, mut column, mut escaped) = (0, 0, false);
        let mut bars = Vec::new();
        while at < line.len() {
            let next = unicode::next(line, at);
            if &line[at..next] == "|" && !escaped {
                bars.push(column);
            }
            escaped = &line[at..next] == "\\" && !escaped;
            column += unicode::width(&line[at..next]);
            at = next;
        }
        bars
    };
    let mut others = lines.iter().enumerate().filter(|(i, _)| *i != except);
    let Some((_, first)) = others.next() else {
        return false;
    };
    let first = bars(first.trim_end());
    others.all(|(_, line)| bars(line.trim_end()) == first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_line_up_and_nothing_is_lost() {
        let lines = [
            "a|b \\| c|",
            ":-:|--:",
            "| 日本 | x | over |",
            "|  long enough ",
        ];
        let table = Table::read(&lines, &[Align::Center, Align::Right]);
        let written = table.written();
        assert_eq!(
            written.lines,
            [
                "|      a      | b \\| c |",
                "| :---------: | -----: |",
                "|    日本     |      x | over |",
                "| long enough |        |",
            ]
        );
        for (row, places) in table.rows.iter().zip(&written.cells).enumerate() {
            let line = &written.lines[line_of(row)];
            for (cell, at) in places.0.iter().zip(places.1) {
                assert_eq!(&line[at.clone()], cell);
            }
        }
        let lines: Vec<_> = written.lines.iter().map(String::as_str).collect();
        assert_eq!(Table::read(&lines, &table.aligns), table);
        assert!(lines_up(&lines, 2) && !lines_up(&lines, 0));
    }
}
