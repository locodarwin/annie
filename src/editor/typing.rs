//! What typing does by itself: brackets and quotes that close, signs in place of straight
//! ones, and the numbers of a list that stay in order.

use std::ops::Range;

use gpui::{Context, Window};

use super::{Editor, Mode, carried};
use crate::buffer::Selection;
use crate::commands::Command;
use crate::md::{Block, Kind, Markdown};
use crate::settings::Settings;

/// What closes what was typed, in text or in code.
fn closer(open: char, code: bool) -> Option<char> {
    Some(match open {
        '(' => ')',
        '[' => ']',
        '"' => '"',
        '`' if !code => '`',
        '{' if code => '}',
        '\'' if code => '\'',
        _ => return None,
    })
}

/// What goes at both ends of a selection.
fn around(sign: char, code: bool, smart: bool) -> Option<(&'static str, &'static str)> {
    Some(match sign {
        '(' => ("(", ")"),
        '[' => ("[", "]"),
        '{' => ("{", "}"),
        '"' if smart => ("“", "”"),
        '\'' if smart => ("‘", "’"),
        '"' => ("\"", "\""),
        '\'' => ("'", "'"),
        '*' if !code => ("*", "*"),
        '_' if !code => ("_", "_"),
        '~' if !code => ("~", "~"),
        '`' if !code => ("`", "`"),
        _ => return None,
    })
}

/// Whether a closing sign that is typed is the one that is there already.
fn over(sign: char, line: &str, at: usize) -> bool {
    let (before, after) = line.split_at(at);
    if !after.starts_with(sign) {
        return false;
    }
    let count = |c: char| line.matches(c).count();
    match sign {
        ')' => count('(') <= count(')'),
        ']' => count('[') <= count(']'),
        '}' => count('{') <= count('}'),
        '"' | '\'' | '`' => before.matches(sign).count() % 2 == 1,
        _ => false,
    }
}

/// Whether something that opens gets its other half.
fn opens(sign: char, line: &str, at: usize) -> bool {
    let (before, after) = line.split_at(at);
    let last = before.chars().next_back();
    let free = after.chars().next().is_none_or(|c| {
        c.is_whitespace()
            || matches!(
                c,
                ')' | ']' | '}' | '"' | '\'' | '`' | '.' | ',' | ';' | ':'
            )
    });
    let quote = matches!(sign, '"' | '\'' | '`');
    let word = |c: char| c.is_alphanumeric() || c == sign;
    free && last != Some('\\') && !(quote && last.is_some_and(word))
}

/// The sign for what was just typed at the end of `before`, and how much of it that takes
/// the place of.
fn sign(before: &str) -> Option<(usize, &'static str)> {
    let typed = before.chars().next_back()?;
    let rest = &before[..before.len() - typed.len_utf8()];
    // Rules, front matter and what is under a table's header.
    let bare = before
        .chars()
        .all(|c| matches!(c, '-' | '|' | ':' | ' ' | '\t' | '>'));
    match typed {
        '.' if before.ends_with("...") && !before.ends_with("....") => Some((3, "…")),
        '-' if bare || rest.ends_with("<!-") || rest.ends_with("<!") => None,
        '-' if rest.ends_with('–') => Some(("–-".len(), "—")),
        '-' if rest.ends_with('-') && !rest.ends_with("--") => Some((2, "–")),
        '"' | '\'' => {
            // An address, or a tag's own quotes.
            let link = rest.rfind("](").is_some_and(|i| !rest[i..].contains(')'));
            let tag = rest.rfind('<').is_some_and(|i| {
                let tag = &rest[i + 1..];
                !tag.contains('>') && tag.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/')
            });
            if link || tag || rest.ends_with('\\') {
                return None;
            }
            // Marks for bold and the like don't count: what is before them does.
            let word = rest.trim_end_matches(['*', '_', '~']);
            let begins = word.is_empty()
                || word.ends_with(|c: char| {
                    c.is_whitespace()
                        || matches!(c, '(' | '[' | '{' | '—' | '–' | '“' | '‘' | '/' | '=')
                });
            Some((
                1,
                match (typed, begins) {
                    ('"', true) => "“",
                    ('"', false) => "”",
                    (_, true) => "‘",
                    _ => "’",
                },
            ))
        }
        _ => None,
    }
}

/// An ordered list, as far as its numbers go.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Numbers {
    start: usize,
    first: u64,
    /// It counts up, one by one. Some only say `1.` all the way down, and stay so.
    counts: bool,
}

/// What made the lines change.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Lines {
    /// Only an edit that makes or takes lines can put numbers out of order.
    Any,
    /// Items went into others or out of them. A list that this makes begins at 1.
    Nested,
}

/// An item's number, and what of the document the item is.
type Item = (Range<usize>, u64, Range<usize>);

/// The ordered lists of the blocks that a stretch touches, with their items.
fn lists(text: &str, markdown: &Markdown, range: Range<usize>) -> Vec<(usize, Vec<Item>)> {
    fn walk(text: &str, block: &Block, base: usize, out: &mut Vec<(usize, Vec<Item>)>) {
        if let Kind::List { start: Some(_), .. } = block.kind {
            let items = block.children.iter().filter_map(|item| {
                let Kind::Item { mark, .. } = &item.kind else {
                    return None;
                };
                let at = base + mark.start;
                let len = text[at..].bytes().take_while(u8::is_ascii_digit).count();
                let number = text[at..at + len].parse().ok()?;
                let whole = base + item.src.start..base + item.src.end;
                Some((at..at + len, number, whole))
            });
            let items: Vec<Item> = items.collect();
            if let Some(first) = items.first() {
                out.push((first.0.start, items));
            }
        }
        for child in &block.children {
            walk(text, child, base, out);
        }
    }
    let mut out = Vec::new();
    if markdown.tops.is_empty() {
        return out;
    }
    let (first, last) = (markdown.top_at(range.start), markdown.top_at(range.end));
    // One before it can have become one with it, or have been.
    for top in &markdown.tops[first.saturating_sub(1)..=last.min(markdown.tops.len() - 1)] {
        walk(text, &top.block, top.start, &mut out);
    }
    out
}

pub(super) fn numbers(text: &str, markdown: &Markdown, range: Range<usize>) -> Vec<Numbers> {
    let lists = lists(text, markdown, range).into_iter();
    let numbers = lists.map(|(start, items)| {
        let first = items[0].1;
        Numbers {
            start,
            first,
            counts: (first..).zip(&items).all(|(n, item)| n == item.1),
        }
    });
    numbers.collect()
}

/// What puts the numbers in order again. `old` is how the lists were, with their places as
/// they are now.
pub(super) fn renumbered(
    text: &str,
    markdown: &Markdown,
    range: Range<usize>,
    old: &[Numbers],
    how: Lines,
) -> Vec<(Range<usize>, String)> {
    /// More than anyone numbers by hand.
    const MOST: usize = 2000;
    let mut changes: Vec<(Range<usize>, String)> = Vec::new();
    let line_start = |at: usize| text[..at].rfind('\n').map_or(0, |i| i + 1);
    for (start, items) in lists(text, markdown, range) {
        let was = old
            .iter()
            .find(|o| line_start(o.start.min(text.len())) == line_start(start));
        let first = match was {
            Some(was) if !was.counts => continue,
            Some(was) => was.first,
            None if old.iter().any(|o| !o.counts) => continue,
            None if how == Lines::Nested => 1,
            None => items[0].1,
        };
        if items.len() > MOST {
            continue;
        }
        for (number, (place, now, whole)) in (first..).zip(items) {
            if number == now {
                continue;
            }
            let new = number.to_string();
            let (more, less) = (
                new.len().saturating_sub(place.len()),
                place.len().saturating_sub(new.len()),
            );
            // What else is in the item stands under its text, which moves.
            let column = place.start - line_start(place.start);
            let mut at = whole.start;
            while (more > 0 || less > 0)
                && let Some(next) = text[at..whole.end].find('\n').map(|i| at + i + 1)
            {
                at = next;
                let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
                let Some(rest) = text[at..end].get(column..) else {
                    continue;
                };
                let space = rest.len() - rest.trim_start_matches(' ').len();
                if space > less && space < rest.trim_end().len() {
                    let at = at + column;
                    changes.push((at..at + less, " ".repeat(more)));
                }
            }
            changes.push((place, new));
        }
    }
    changes.sort_by_key(|(range, _)| (range.start, range.end));
    changes
}

impl Editor {
    /// Closes what was typed, puts it around what is selected, or goes over it if it is
    /// there. False if it is only a letter like any other.
    pub(super) fn type_pair(
        &mut self,
        new: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let settings = cx.global::<Settings>();
        let mut letters = new.chars();
        let (Some(sign), None) = (letters.next(), letters.next()) else {
            return false;
        };
        // Most letters are none of these, and what is around them needn't be looked up.
        let pairs = "()[]{}\"'`*_~".contains(sign);
        if !pairs || !settings.close_pairs || self.has_vim(cx) {
            return false;
        }
        let smart = settings.smart_punctuation;
        let range = self.selection.range();
        let code = self.is_code(range.start, cx);
        let smart = smart && !code;
        let buffer = &self.document.read(cx).buffer;
        if !range.is_empty() {
            let Some((open, close)) = around(sign, code, smart) else {
                return false;
            };
            let chosen = &buffer.text()[range.clone()];
            let mark = matches!(sign, '*' | '_' | '~' | '`');
            if chosen.trim().is_empty() || mark && chosen.contains('\n') {
                return false;
            }
            let start = range.start + chosen.len() - chosen.trim_start().len();
            let end = start + chosen.trim().len();
            let changes = vec![
                (start..start, open.to_owned()),
                (end..end, close.to_owned()),
            ];
            let inside = |at: usize| at.clamp(start, end) + open.len();
            let after = Selection {
                anchor: inside(self.selection.anchor),
                head: inside(self.selection.head),
            };
            self.edit(changes, after, false, window, cx);
            return true;
        }
        let line = buffer.line(buffer.line_of(range.start));
        let at = range.start - line.start;
        let line = &buffer.text()[line];
        if over(sign, line, at) {
            let after = Selection::at(range.start + sign.len_utf8());
            self.select(after, window, cx);
            return true;
        }
        let Some(close) = closer(sign, code).filter(|_| opens(sign, line, at)) else {
            return false;
        };
        if smart && sign == '"' {
            return false;
        }
        let after = Selection::at(range.start + new.len());
        self.edit(
            vec![(range, format!("{sign}{close}"))],
            after,
            false,
            window,
            cx,
        );
        true
    }

    /// Both halves of a pair with nothing in it, if the cursor is between them.
    pub(super) fn empty_pair(&self, cx: &gpui::App) -> Option<Range<usize>> {
        if !cx.global::<Settings>().close_pairs || self.has_vim(cx) {
            return None;
        }
        let at = self.selection.head;
        let text = self.document.read(cx).buffer.text();
        let (before, after) = (text[..at].chars().next_back()?, text[at..].chars().next()?);
        if !matches!((before, after), ('(', ')') | ('[', ']') | ('{', '}'))
            && !(before == after && matches!(before, '"' | '\'' | '`'))
        {
            return None;
        }
        let pair = closer(before, self.is_code(at, cx)) == Some(after);
        // `[](address)` is a link whose words are gone, and `""` may be two of a kind.
        let link = text[at..].starts_with("](");
        (pair && !link).then(|| at - before.len_utf8()..at + after.len_utf8())
    }

    /// Curly quotes, dashes and the like for what was just typed. Undo brings it back.
    pub(super) fn smarten(&mut self, new: &str, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = cx.global::<Settings>().smart_punctuation;
        if !wanted || !matches!(new, "\"" | "'" | "-" | ".") {
            return;
        }
        let head = self.selection.head;
        if self.is_code(head, cx) || self.mode == Mode::Reading {
            return;
        }
        let buffer = &self.document.read(cx).buffer;
        let line = buffer.line(buffer.line_of(head));
        let before = &buffer.text()[line.start..head];
        // An odd number of ticks before it: this is inside code.
        if before.matches('`').count() % 2 == 1 {
            return;
        }
        if let Some((len, sign)) = sign(before) {
            self.replace(head - len..head, sign, false, window, cx);
        }
    }

    /// Whether a place is in code, or in something else that isn't prose.
    fn is_code(&self, at: usize, cx: &gpui::App) -> bool {
        self.document.read(cx).language().is_some()
            || matches!(
                self.kind(at, cx),
                Some(Kind::Code { .. } | Kind::Html | Kind::FrontMatter)
            )
            || self.here(cx).on.contains(&Command::Code)
    }

    /// The lists that an edit can put out of order, as they are before it.
    pub(super) fn numbers_before(
        &self,
        changes: &[(Range<usize>, String)],
        how: Lines,
        cx: &gpui::App,
    ) -> Option<Vec<Numbers>> {
        let document = self.document.read(cx);
        let text = document.buffer.text();
        let lines = |(range, new): &(Range<usize>, String)| {
            new.contains('\n') || text[range.clone()].contains('\n')
        };
        if document.language().is_some() || how == Lines::Any && !changes.iter().any(lines) {
            return None;
        }
        let range = changes.first()?.0.start..changes.last()?.0.end;
        Some(numbers(text, &document.markdown, range))
    }

    /// Puts the numbers in order after an edit, as a part of it, and says where the
    /// selection is then.
    pub(super) fn renumber(
        &mut self,
        mut old: Vec<Numbers>,
        changes: &[(Range<usize>, usize)],
        after: Selection,
        how: Lines,
        cx: &mut Context<Self>,
    ) -> Selection {
        let carry = |at: usize| {
            let mut to = at;
            for (range, new) in changes.iter().filter(|(range, _)| range.start <= at) {
                // Lines put in before an item leave it where it was if they are its own.
                if range.is_empty() && range.start == at {
                    continue;
                }
                to = to - (range.end.min(at) - range.start) + new;
            }
            to
        };
        old.iter_mut()
            .for_each(|list| list.start = carry(list.start));
        let (Some(first), Some(last)) = (changes.first(), changes.last()) else {
            return after;
        };
        let range = first.0.start..carry(last.0.end).max(first.0.start + first.1);
        let document = self.document.read(cx);
        let text = document.buffer.text();
        let range = range.start.min(text.len())..range.end.min(text.len());
        let fixes = renumbered(text, &document.markdown, range, &old, how);
        if fixes.is_empty() {
            return after;
        }
        let then = carried(&fixes, after);
        self.document.update(cx, |document, cx| {
            let since = document.buffer.steps().saturating_sub(1);
            document.edit(fixes, after, then, false);
            document.buffer.join_steps(since);
            cx.notify();
        });
        self.sync(cx);
        then
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_close_where_they_help() {
        assert!(opens('(', "f", 1) && opens('(', "a b", 1) && !opens('(', "ab", 1));
        assert!(!opens('"', "say5", 4) && opens('"', "say ", 4) && !opens('[', "\\", 1));
        // Three ticks begin a block, and stay three.
        assert!(opens('`', "", 0) && over('`', "``", 1) && !opens('`', "``", 2));
        assert!(over(')', "f(a)", 3) && !over(')', "f((a)", 4) && !over(')', "a", 1));
    }

    #[test]
    fn signs_for_what_is_typed() {
        let typed =
            |text: &str| sign(text).map(|(len, sign)| text[..text.len() - len].to_owned() + sign);
        let is = |text: &str, to: &str| assert_eq!(typed(text).as_deref(), Some(to), "{text}");
        is("say \"", "say “");
        is("say “so\"", "say “so”");
        is("**\"", "**“");
        is("a **b**\"", "a **b**”");
        is("don'", "don’");
        is("wait...", "wait…");
        is("1914--", "1914–");
        is("so –-", "so —");
        for text in ["--", "| --", "<!--", "[a](b \"", "<a href=\"", "a.", "\\\""] {
            assert_eq!(typed(text), None, "{text}");
        }
    }

    #[test]
    fn numbers_stay_in_order() {
        let check = |old: &str, change: (Range<usize>, &str), how: Lines, new: &str| {
            let markdown = Markdown::new(old);
            let (range, put) = change;
            let was = numbers(old, &markdown, range.clone());
            let mut text = old.to_owned();
            text.replace_range(range.clone(), put);
            let was: Vec<Numbers> = was
                .into_iter()
                .map(|mut list| {
                    if list.start >= range.end && !(range.is_empty() && list.start == range.start) {
                        list.start = list.start - range.len() + put.len();
                    } else if list.start > range.start {
                        list.start = range.start + put.len();
                    }
                    list
                })
                .collect();
            let markdown = Markdown::new(&text);
            let near = range.start..range.start + put.len();
            let mut fixes = renumbered(&text, &markdown, near, &was, how);
            while let Some((range, new)) = fixes.pop() {
                text.replace_range(range, &new);
            }
            assert_eq!(text, new);
        };
        // An item put in, and one taken out at the top.
        check(
            "1. a\n2. b\n3. c\n",
            (4..4, "\n2. x"),
            Lines::Any,
            "1. a\n2. x\n3. b\n4. c\n",
        );
        check("4. a\n5. b\n6. c\n", (0..5, ""), Lines::Any, "4. b\n5. c\n");
        // The same number all the way down, or none in particular, is how it was meant.
        check(
            "1. a\n1. b\n",
            (4..4, "\n2. x"),
            Lines::Any,
            "1. a\n2. x\n1. b\n",
        );
        check(
            "1. a\n7. b\n",
            (4..4, "\n2. x"),
            Lines::Any,
            "1. a\n2. x\n7. b\n",
        );
        // An item that goes into the one above it.
        check(
            "1. a\n2. b\n3. c\n",
            (5..6, "   1"),
            Lines::Nested,
            "1. a\n   1. b\n2. c\n",
        );
        // What is in an item moves along when its number gets longer.
        let (old, new) = (
            "8. a\n9. b\n   - in\n\n   more\n",
            "8. a\n9. x\n10. b\n    - in\n\n    more\n",
        );
        check(old, (4..4, "\n9. x"), Lines::Any, new);
    }
}
