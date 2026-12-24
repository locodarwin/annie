//! Where one character as people see it ends and the next begins, and where words do.

use crate::unicode_data::JOINS;

fn joins(c: char) -> bool {
    let c = c as u32;
    if c < 0x300 {
        return false;
    }
    JOINS
        .binary_search_by(|&(a, b)| match c {
            _ if c < a => std::cmp::Ordering::Greater,
            _ if c > b => std::cmp::Ordering::Less,
            _ => std::cmp::Ordering::Equal,
        })
        .is_ok()
}

fn flag(c: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
}

/// Whether nothing comes between `a` and the `b` after it. `flags` is how many halves of
/// flags end at `a`, when it is one.
fn together(a: char, b: char, flags: usize) -> bool {
    match (a, b) {
        ('\r', '\n') => true,
        _ if a.is_control() || b.is_control() => false,
        ('\u{200D}', b) => b as u32 >= 0x2190,
        _ if flag(a) && flag(b) => flags % 2 == 1,
        _ => joins(b),
    }
}

/// The end of the character that starts at `at`.
pub fn next(text: &str, at: usize) -> usize {
    let mut chars = text[at..].char_indices();
    let Some((_, mut a)) = chars.next() else {
        return text.len();
    };
    let mut flags = flag(a) as usize;
    for (i, b) in chars {
        if !together(a, b, flags) {
            return at + i;
        }
        flags = if flag(b) { flags + 1 } else { 0 };
        a = b;
    }
    text.len()
}

/// The start of the character that ends at `at`.
pub fn prev(text: &str, at: usize) -> usize {
    let mut chars = text[..at].char_indices().rev();
    let Some((mut start, mut b)) = chars.next() else {
        return 0;
    };
    for (i, a) in chars {
        let flags = match flag(a) {
            true => text[..start].chars().rev().take_while(|c| flag(*c)).count(),
            false => 0,
        };
        if !together(a, b, flags) {
            break;
        }
        (start, b) = (i, a);
    }
    start
}

/// How many columns of a terminal, or of a source editor, a text takes up.
pub fn width(text: &str) -> usize {
    if text.is_ascii() {
        return text.len();
    }
    let wide = |c: char| {
        matches!(c as u32,
            0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0xA4CF | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF | 0xFE30..=0xFE6F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1F64F | 0x1F680..=0x1F6FF | 0x1F900..=0x1F9FF
            | 0x1FA70..=0x1FAFF | 0x20000..=0x3FFFD)
    };
    let (mut at, mut width) = (0, 0);
    while at < text.len() {
        let first = text[at..].chars().next().unwrap_or(' ');
        width += 1 + (wide(first) || flag(first)) as usize;
        at = next(text, at);
    }
    width
}

#[derive(PartialEq, Clone, Copy)]
enum Class {
    Space,
    Word,
    Other,
}

fn class(c: char) -> Class {
    match c {
        c if c.is_whitespace() => Class::Space,
        c if c.is_alphanumeric() || c == '_' || c == '\'' || c == '’' || joins(c) => Class::Word,
        _ => Class::Other,
    }
}

/// Where Ctrl-Right goes: past any space, to the end of the word.
pub fn word_end(text: &str, at: usize) -> usize {
    let rest = text[at..].trim_start();
    let start = text.len() - rest.len();
    let Some(kind) = rest.chars().next().map(class) else {
        return text.len();
    };
    rest.find(|c| class(c) != kind)
        .map_or(text.len(), |i| start + i)
}

/// Where Ctrl-Left goes: back past any space, to the start of the word.
pub fn word_start(text: &str, at: usize) -> usize {
    let rest = text[..at].trim_end();
    let Some(kind) = rest.chars().next_back().map(class) else {
        return 0;
    };
    let word = rest.trim_end_matches(|c| class(c) == kind);
    word.len()
}

/// The word, space or punctuation around `at`, in a line: what a double-click takes.
pub fn word_at(line: &str, at: usize) -> std::ops::Range<usize> {
    let after = line[at..].chars().next().map(class);
    let before = line[..at].chars().next_back().map(class);
    let kind = match (before, after) {
        (Some(Class::Word), _) | (_, None) => before,
        _ => after,
    };
    let Some(kind) = kind else {
        return at..at;
    };
    let start = line[..at].trim_end_matches(|c| class(c) == kind).len();
    let rest = line[at..].trim_start_matches(|c| class(c) == kind).len();
    start..line.len() - rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_is_what_people_see() {
        for whole in ["e\u{301}", "👩‍👩‍👧", "👍🏽", "🇳🇴", "\r\n", "각"] {
            let text = format!("a{whole}b");
            assert_eq!(next(&text, 1), 1 + whole.len(), "{whole:?}");
            assert_eq!(prev(&text, 1 + whole.len()), 1, "{whole:?}");
        }
        assert_eq!(prev("🇳🇴🇸🇪", 16), 8);
        assert_eq!(word_at("one two", 3), 0..3);
    }
}
