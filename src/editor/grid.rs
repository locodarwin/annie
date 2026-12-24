//! Tables, edited in place: from cell to cell, and by rows and columns.

use std::ops::Range;

use gpui::{App, Context, Window};

use super::Editor;
use crate::buffer::Selection;
use crate::commands::Command;
use crate::md::{self, Align, Kind};
use crate::page::Mode;
use crate::table::{self, Table};

/// The table that the cursor is in, and which of its cells.
struct Grid {
    table: Table,
    /// The place of each line, without the marks of a list or a quote before it.
    lines: Vec<Range<usize>>,
    /// What comes before a line that is put in.
    before: String,
    row: usize,
    column: usize,
    /// How far into the cell the cursor is.
    into: usize,
}

impl Grid {
    fn cells(&self, text: &str, row: usize) -> Vec<Range<usize>> {
        let line = self.lines[table::line_of(row)].clone();
        let cells = md::cells(&text[line.clone()]).into_iter();
        let at = |c: Range<usize>| line.start + c.start..line.start + c.end;
        cells.map(at).collect()
    }
}

impl Editor {
    pub fn in_table(&self, cx: &App) -> bool {
        self.grid(cx).is_some()
    }

    fn grid(&self, cx: &App) -> Option<Grid> {
        let head = self.selection.head;
        let document = self.document.read(cx);
        let text = document.buffer.text();
        let (base, block) = document.markdown.leaf_at(head)?;
        let Kind::Table { aligns } = &block.kind else {
            return None;
        };
        let lines = block
            .lines
            .iter()
            .map(|l| base + l.src.start..base + l.src.end);
        let lines: Vec<_> = lines.collect();
        let on = lines.iter().rposition(|l| l.start <= head)?;
        let sources: Vec<_> = lines.iter().map(|l| &text[l.clone()]).collect();
        let under = lines.get(1)?.start;
        let start = document.buffer.line(document.buffer.line_of(under)).start;
        let mut grid = Grid {
            table: Table::read(&sources, aligns),
            before: text[start..under].to_owned(),
            lines,
            row: on - (on > 0) as usize,
            column: 0,
            into: 0,
        };
        let cells = grid.cells(text, grid.row);
        grid.column = cells.iter().rposition(|c| c.start <= head).unwrap_or(0);
        if let Some(cell) = cells.get(grid.column) {
            grid.into = head.clamp(cell.start, cell.end) - cell.start;
        }
        Some(grid)
    }

    /// Writes the table anew, with its columns in line, and goes to a cell: to all of what
    /// is in it, or to a place in it.
    fn write_grid(
        &mut self,
        grid: &Grid,
        (row, column): (usize, usize),
        into: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let buffer = &self.document.read(cx).buffer;
        let whole = grid.lines[0].start..grid.lines.last().map_or(0, |l| l.end);
        let written = grid.table.written();
        let between = format!("{}{}", buffer.eol, grid.before);
        let new = written.lines.join(&between);
        let line = table::line_of(row);
        let above = written.lines[..line]
            .iter()
            .map(|l| l.len() + between.len());
        let start = whole.start + above.sum::<usize>();
        let cell = written.cells[row][column].clone();
        let cell = start + cell.start..start + cell.end;
        let after = match into {
            Some(into) => Selection::at((cell.start + into).min(cell.end)),
            None => Selection {
                anchor: cell.start,
                head: cell.end,
            },
        };
        match new == buffer.text()[whole.clone()] {
            true => self.select(after, window, cx),
            false => self.edit(vec![(whole, new)], after, false, window, cx),
        }
        self.tooling = None;
    }

    /// Goes to a cell. A table whose columns were in line gets them in line again.
    fn go_to_cell(
        &mut self,
        grid: &Grid,
        to: (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.document.read(cx).buffer.text();
        let sources: Vec<_> = grid.lines.iter().map(|l| &text[l.clone()]).collect();
        let cell = grid.cells(text, to.0).get(to.1).cloned();
        match cell.filter(|_| !table::lines_up(&sources, table::line_of(grid.row))) {
            Some(cell) => {
                let cell = Selection {
                    anchor: cell.start,
                    head: cell.end,
                };
                self.select(cell, window, cx);
                self.tooling = None;
            }
            None => self.write_grid(grid, to, None, window, cx),
        }
    }

    /// Tab: to the next cell or the one before, and into a new row after the last.
    pub(super) fn next_cell(
        &mut self,
        back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(mut grid) = self.grid(cx) else {
            return false;
        };
        let columns = grid.table.aligns.len();
        let at = grid.row * columns + grid.column.min(columns - 1);
        let to = match back {
            true => at.saturating_sub(1),
            false => at + 1,
        };
        if to == grid.table.rows.len() * columns {
            grid.table.rows.push(vec![String::new(); columns]);
            self.write_grid(&grid, (to / columns, 0), None, window, cx);
        } else {
            self.go_to_cell(&grid, (to / columns, to % columns), window, cx);
        }
        true
    }

    /// Enter: to the cell below, in a new row after the last. In a last row with nothing in
    /// it, it ends the table.
    pub(super) fn cell_below(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.mode != Mode::Live {
            return false;
        }
        let Some(mut grid) = self.grid(cx) else {
            return self.begin_table(window, cx);
        };
        let (row, column) = (grid.row, grid.column.min(grid.table.aligns.len() - 1));
        if row + 1 < grid.table.rows.len() {
            self.go_to_cell(&grid, (row + 1, column), window, cx);
        } else if row > 0 && grid.table.rows[row].iter().all(String::is_empty) {
            let lines = &grid.lines[table::line_of(row) - 1..];
            let range = lines[0].end..lines[1].end;
            let eol = self.document.read(cx).buffer.eol;
            let blank = grid.before.trim_end();
            let new = format!("{eol}{blank}{eol}{}", grid.before);
            self.replace(range, &new, false, window, cx);
        } else {
            let columns = grid.table.aligns.len();
            grid.table.rows.push(vec![String::new(); columns]);
            self.write_grid(&grid, (row + 1, column), None, window, cx);
        }
        true
    }

    /// Enter after `| one | two |` makes that a table's header.
    fn begin_table(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let head = self.selection.head;
        let document = self.document.read(cx);
        let text = document.buffer.text();
        let Some((base, block)) = document.markdown.leaf_at(head) else {
            return false;
        };
        let [line] = &block.lines[..] else {
            return false;
        };
        let line = base + line.src.start..base + line.src.end;
        let source = text[line.clone()].trim();
        let cells = md::cells(source);
        if block.kind != Kind::Paragraph
            || !self.selection.is_empty()
            || head < line.end
            || !(source.starts_with('|') && source.ends_with('|') && cells.len() > 1)
            || cells.iter().all(|c| c.is_empty())
        {
            return false;
        }
        let start = document.buffer.line(document.buffer.line_of(head)).start;
        let columns = cells.len();
        let mut table = Table::read(&[source], &vec![Align::None; columns]);
        table.rows.push(vec![String::new(); columns]);
        let grid = Grid {
            table,
            before: md::marks(&text[start..line.end]).goes_on,
            lines: vec![line],
            row: 0,
            column: 0,
            into: 0,
        };
        self.write_grid(&grid, (1, 0), None, window, cx);
        true
    }

    /// Does something to a row or a column, if the cursor is in a table.
    pub(super) fn change_grid(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use Command::*;
        let Some(mut grid) = self.grid(cx) else {
            return;
        };
        let table = &mut grid.table;
        let columns = table.aligns.len();
        let (mut row, mut column) = (grid.row, grid.column.min(columns - 1));
        let mut into = Some(grid.into);
        match command {
            RowAbove | RowBelow => {
                row += (command == RowBelow) as usize;
                table.rows.insert(row, vec![String::new(); columns]);
                into = None;
            }
            ColumnLeft | ColumnRight => {
                column += (command == ColumnRight) as usize;
                let rows = table.rows.iter_mut();
                rows.for_each(|r| r.insert(column, String::new()));
                table.aligns.insert(column, Align::None);
                into = None;
            }
            MoveRowUp if row > 0 => {
                table.rows.swap(row, row - 1);
                row -= 1;
            }
            MoveRowDown if row + 1 < table.rows.len() => {
                table.rows.swap(row, row + 1);
                row += 1;
            }
            MoveColumnLeft | MoveColumnRight => {
                let to = match command {
                    MoveColumnLeft => column.wrapping_sub(1),
                    _ => column + 1,
                };
                if to >= columns {
                    return;
                }
                table.rows.iter_mut().for_each(|r| r.swap(column, to));
                table.aligns.swap(column, to);
                column = to;
            }
            AlignLeft | AlignCenter | AlignRight => {
                let to = match command {
                    AlignLeft => Align::Left,
                    AlignCenter => Align::Center,
                    _ => Align::Right,
                };
                let align = &mut table.aligns[column];
                *align = if *align == to { Align::None } else { to };
            }
            RemoveRow | RemoveColumn => {
                let last = match command {
                    RemoveRow => table.rows.len() == 1,
                    _ => columns == 1,
                };
                if last {
                    let whole = grid.lines[0].start..grid.lines.last().map_or(0, |l| l.end);
                    return self.replace(whole, "", false, window, cx);
                }
                if command == RemoveRow {
                    table.rows.remove(row);
                    row = row.min(table.rows.len() - 1);
                } else {
                    table.rows.iter_mut().for_each(|r| drop(r.remove(column)));
                    table.aligns.remove(column);
                    column = column.min(columns - 2);
                }
                into = Some(0);
            }
            TidyTable => {}
            _ => return,
        }
        self.write_grid(&grid, (row, column), into, window, cx);
    }

    /// Deleting on a page leaves a table's lines as they are: it empties the cells that are
    /// selected, and stops at the start and the end of the one the cursor is in. True if
    /// there is nothing more to delete.
    pub(super) fn keep_grid(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.mode != Mode::Live {
            return false;
        }
        let Some(grid) = self.grid(cx) else {
            return false;
        };
        let range = self.selection.range();
        let text = self.document.read(cx).buffer.text();
        if range.is_empty() {
            let cells = grid.cells(text, grid.row);
            let Some(cell) = cells.get(grid.column) else {
                return true;
            };
            return match command {
                Command::Backspace | Command::BackspaceWord => range.start <= cell.start,
                _ => range.start >= cell.end,
            };
        }
        let whole = grid.lines[0].start..grid.lines.last().map_or(0, |l| l.end);
        if range.start < whole.start || range.end > whole.end {
            return false;
        }
        let rows = 0..grid.table.rows.len();
        let cells = rows.flat_map(|row| grid.cells(text, row));
        let within = cells.filter(|c| c.start <= range.end && c.end >= range.start);
        let within: Vec<_> = within.collect();
        if within.len() < 2 {
            return false;
        }
        let cut = |c: &Range<usize>| c.start.max(range.start)..c.end.min(range.end);
        let after = Selection::at(cut(&within[0]).start);
        let changes = within.iter().map(cut).filter(|c| !c.is_empty());
        let changes: Vec<_> = changes.map(|c| (c, String::new())).collect();
        if !changes.is_empty() {
            self.edit(changes, after, false, window, cx);
        }
        true
    }

    /// What is pasted into a cell stays in it.
    pub(super) fn for_cell(&self, text: &str, cx: &App) -> Option<String> {
        if self.mode != Mode::Live || !self.in_table(cx) {
            return None;
        }
        let words: Vec<_> = text.trim().lines().map(str::trim).collect();
        let mut cell = String::new();
        for c in words.join(" ").chars() {
            if c == '|' && !cell.ends_with('\\') {
                cell.push('\\');
            }
            cell.push(c);
        }
        Some(cell)
    }
}
