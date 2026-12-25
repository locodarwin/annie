//! What Vim's keys mean, and where its motions lead in a text. What is done with them is
//! the editor's part.

use std::ops::Range;

use crate::unicode;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Delete,
    Change,
    Yank,
    Right,
    Left,
    Upper,
    Lower,
    Swap,
}

/// A key, whether `g` came before it, and the letter it needs after it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub key: char,
    pub g: bool,
    pub to: Option<char>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Motion(Key),
    /// A word, a paragraph or what is between marks, and maybe those too.
    Object(char, bool),
    /// The operator twice: whole lines.
    Lines,
    /// What is selected.
    Chosen,
    Act(Key),
    /// A whole line that begins with `:`, `/` or `?`, with that sign.
    Line(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Keys {
    pub register: Option<char>,
    pub count: Option<usize>,
    pub op: Option<Op>,
    pub what: What,
}

#[derive(Debug, PartialEq)]
pub enum Read {
    /// More has to come.
    More,
    /// It means nothing.
    Nothing,
    Do(Keys),
}

const MOTIONS: &str = "hjkl0^$wWbBeEG{}()%;,nN*#+-_\r";
const MOTIONS_TO: &str = "fFtT'`";
const ACTS: &str = "xXsSDCYiaIAoOpPJu.vV~&";
const ACTS_TO: &str = "rmzZ";

/// Reads what was pressed so far.
pub fn read(pressed: &str, selecting: bool) -> Read {
    let mut rest = pressed.chars().peekable();
    let mut keys = Keys {
        register: None,
        count: None,
        op: None,
        what: What::Chosen,
    };
    loop {
        // Counts and the register come in any order, also after the operator.
        let mut count = None;
        while let Some(digit) = rest.peek().and_then(|c| c.to_digit(10)) {
            if digit == 0 && count.is_none() {
                break;
            }
            count = Some((count.unwrap_or(0) * 10 + digit as usize).min(100_000));
            rest.next();
        }
        if let Some(count) = count {
            keys.count = Some((keys.count.unwrap_or(1) * count).min(100_000));
        }
        let Some(key) = rest.next() else {
            return Read::More;
        };
        if key == '"' && keys.op.is_none() {
            match rest.next() {
                None => return Read::More,
                Some(name) => keys.register = Some(name),
            }
            continue;
        }
        if matches!(key, ':' | '/' | '?') {
            let line: String = std::iter::once(key).chain(rest).collect();
            return match line.strip_suffix('\r') {
                Some(line) => {
                    keys.what = What::Line(line.to_owned());
                    Read::Do(keys)
                }
                None => Read::More,
            };
        }
        let g = key == 'g';
        let key = match g {
            true => match rest.next() {
                None => return Read::More,
                Some(key) => key,
            },
            false => key,
        };
        let op = match (g, key) {
            (false, 'd') => Some(Op::Delete),
            (false, 'c') => Some(Op::Change),
            (false, 'y') => Some(Op::Yank),
            (false, '>') => Some(Op::Right),
            (false, '<') => Some(Op::Left),
            (true, 'U') => Some(Op::Upper),
            (true, 'u') => Some(Op::Lower),
            (true, '~') => Some(Op::Swap),
            (false, 'x' | 's') if selecting => match key {
                'x' => Some(Op::Delete),
                _ => Some(Op::Change),
            },
            (false, 'U') if selecting => Some(Op::Upper),
            (false, 'u') if selecting => Some(Op::Lower),
            (false, '~') if selecting => Some(Op::Swap),
            _ => None,
        };
        // `guu` and `g~~` are lines too, like `gugu`.
        let twice = match keys.op {
            Some(Op::Upper) => !g && key == 'U',
            Some(Op::Lower) => !g && key == 'u',
            Some(Op::Swap) => !g && key == '~',
            _ => false,
        };
        if twice || op.is_some() && op == keys.op {
            keys.what = What::Lines;
            return Read::Do(keys);
        }
        if let Some(op) = op {
            if keys.op.is_some() {
                return Read::Nothing;
            }
            keys.op = Some(op);
            if selecting {
                return Read::Do(keys);
            }
            continue;
        }
        if matches!(key, 'i' | 'a') && !g && (selecting || keys.op.is_some()) {
            return match rest.next() {
                None => Read::More,
                Some(kind) if "wWsp\"'`*_~|()b[]{}B<>".contains(kind) => {
                    keys.what = What::Object(kind, key == 'a');
                    Read::Do(keys)
                }
                Some(_) => Read::Nothing,
            };
        }
        let known = |plain: &str, after_g: &str| match g {
            true => after_g.contains(key),
            false => plain.contains(key),
        };
        let motion = known(MOTIONS, "geEjk_");
        let act = known(ACTS, "Jvxfidt T") && keys.op.is_none();
        let to = match g {
            true => false,
            false => MOTIONS_TO.contains(key) || ACTS_TO.contains(key) && keys.op.is_none(),
        };
        let to = match to {
            true => match rest.next() {
                None => return Read::More,
                to => to,
            },
            false => None,
        };
        let key = Key { key, g, to };
        keys.what = if motion || to.is_some() && MOTIONS_TO.contains(key.key) {
            What::Motion(key)
        } else if act || to.is_some() {
            What::Act(key)
        } else {
            return Read::Nothing;
        };
        return Read::Do(keys);
    }
}

// ---- places in a text

pub fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |i| i + 1)
}

/// Where a line's words end, before what ends the line.
pub fn line_end(text: &str, at: usize) -> usize {
    let start = line_start(text, at);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    match text[start..end].ends_with('\r') {
        true => end - 1,
        false => end,
    }
}

/// Where the next line starts, or the text ends.
pub fn next_line(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |i| at + i + 1)
}

/// The first letter in a line that is no space.
pub fn first_letter(text: &str, at: usize) -> usize {
    let line = line_start(text, at)..line_end(text, at);
    let words = text[line.clone()].trim_start_matches([' ', '\t']);
    line.end - words.len()
}

/// The cursor stands on a letter, and not after the last one.
pub fn on_letter(text: &str, at: usize) -> usize {
    let (start, end) = (line_start(text, at), line_end(text, at));
    match at >= end && end > start {
        true => unicode::prev(text, end),
        false => at.min(end),
    }
}

fn is_empty(text: &str, at: usize) -> bool {
    line_start(text, at) == line_end(text, at)
}

/// A letter's kind: a space, one of a word, or a sign. For big words there are only two.
fn kind(c: char, big: bool) -> u8 {
    match c {
        c if c.is_whitespace() => 0,
        c if big || c.is_alphanumeric() || c == '_' => 1,
        _ => 2,
    }
}

fn kind_at(text: &str, at: usize, big: bool) -> u8 {
    text[at..].chars().next().map_or(0, |c| kind(c, big))
}

fn after(text: &str, at: usize) -> usize {
    text[at..].chars().next().map_or(at, |c| at + c.len_utf8())
}

fn before(text: &str, at: usize) -> usize {
    let c = text[..at].chars().next_back();
    c.map_or(at, |c| at - c.len_utf8())
}

/// The start of the next word. An empty line is one too.
fn word(text: &str, mut at: usize, big: bool) -> usize {
    let first = kind_at(text, at, big);
    while at < text.len() && first != 0 && kind_at(text, at, big) == first {
        at = after(text, at);
    }
    let mut moved = first != 0;
    while at < text.len() && kind_at(text, at, big) == 0 {
        if moved && at == line_start(text, at) && is_empty(text, at) {
            break;
        }
        at = after(text, at);
        moved = true;
    }
    at
}

fn word_back(text: &str, mut at: usize, big: bool) -> usize {
    loop {
        at = before(text, at);
        if at == 0 || at == line_start(text, at) && is_empty(text, at) {
            return at;
        }
        if kind_at(text, at, big) != 0 {
            break;
        }
    }
    let this = kind_at(text, at, big);
    while at > 0 && kind_at(text, before(text, at), big) == this {
        at = before(text, at);
    }
    at
}

/// The last letter of a word, from the letter after this one on.
fn word_last(text: &str, at: usize, big: bool) -> usize {
    let mut to = after(text, at);
    while to < text.len() && kind_at(text, to, big) == 0 {
        to = after(text, to);
    }
    if to >= text.len() {
        return on_letter(text, text.len());
    }
    let this = kind_at(text, to, big);
    while after(text, to) < text.len() && kind_at(text, after(text, to), big) == this {
        to = after(text, to);
    }
    to
}

/// The last letter of the word before.
fn word_last_back(text: &str, mut at: usize, big: bool) -> usize {
    let this = kind_at(text, at, big);
    while at > 0 && this != 0 && kind_at(text, at, big) == this {
        at = before(text, at);
    }
    while at > 0 && kind_at(text, at, big) == 0 {
        at = before(text, at);
    }
    at
}

fn is_blank(text: &str, at: usize) -> bool {
    text[line_start(text, at)..line_end(text, at)]
        .trim()
        .is_empty()
}

fn paragraph(text: &str, at: usize, down: bool) -> usize {
    let mut at = line_start(text, at);
    let mut words = false;
    loop {
        match is_blank(text, at) {
            true if words => return at,
            blank => words |= !blank,
        }
        let next = match down {
            true => next_line(text, at),
            false => line_start(text, at.saturating_sub(1)),
        };
        if next == at || next == text.len() && !text.ends_with('\n') {
            return if down { text.len() } else { 0 };
        }
        at = next;
    }
}

/// Where the sentences around a place start: the one it is in, and the next.
fn sentence(text: &str, at: usize) -> Range<usize> {
    let ends = |i: usize| {
        let rest = &text[i..];
        let mut marks = rest.trim_start_matches(['.', '!', '?']);
        let any = marks.len() < rest.len();
        marks = marks.trim_start_matches([')', ']', '"', '\'', '”', '’', '*', '_']);
        let space = marks.is_empty() || marks.starts_with(char::is_whitespace);
        (any && space).then(|| text.len() - marks.trim_start().len())
    };
    // A paragraph is as far as one can go.
    let block = |from: usize| {
        let mut start = line_start(text, from);
        while start > 0 && !is_blank(text, before(text, start)) {
            start = line_start(text, before(text, start));
        }
        start
    };
    let end = paragraph(text, at, true).max(at);
    let mut start = if is_blank(text, at) {
        line_start(text, at)
    } else {
        block(at)
    };
    let mut i = start;
    while i < end {
        match ends(i) {
            Some(next) if next > at => return start..next.min(end.max(at)),
            Some(next) => (start, i) = (next, next),
            None => i = after(text, i),
        }
    }
    let rest = &text[end..];
    start..text.len() - rest.trim_start().len()
}

const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];

/// The bracket that belongs to the one at or after a place in its line.
fn partner(text: &str, at: usize) -> Option<usize> {
    let end = line_end(text, at);
    let is = |c: char| PAIRS.iter().find(|(a, b)| c == *a || c == *b);
    let (from, c) = text[at..end]
        .char_indices()
        .find(|(_, c)| is(*c).is_some())?;
    let ((open, close), from) = (*is(c)?, at + from);
    let mut deep = 0i32;
    let step = |c: char, deep: &mut i32| {
        *deep += (c == open) as i32 - (c == close) as i32;
        *deep == 0 && (c == open || c == close)
    };
    if c == open {
        let mut all = text[from..].char_indices();
        return all
            .find(|(_, c)| step(*c, &mut deep))
            .map(|(i, _)| from + i);
    }
    let mut all = text[..from + 1].char_indices().rev();
    all.find(|(_, c)| step(*c, &mut deep)).map(|(i, _)| i)
}

/// Where a motion leads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    pub to: usize,
    /// An operator takes all of the lines.
    pub lines: bool,
    /// An operator takes the last letter too.
    pub last: bool,
}

/// Where a motion from a place leads. Those that need the page or what was looked for are
/// the editor's.
pub fn reach(
    text: &str,
    at: usize,
    key: Key,
    count: Option<usize>,
    op: Option<Op>,
) -> Option<Reach> {
    // Between the two letters of a Windows line's end is no place.
    let at = at.min(line_end(text, at));
    let times = count.unwrap_or(1);
    let again = |step: &dyn Fn(usize) -> usize| {
        let mut to = at;
        for _ in 0..times {
            let next = step(to);
            if next == to {
                break;
            }
            to = next;
        }
        to
    };
    let place = |to: usize| Reach {
        to,
        lines: false,
        last: false,
    };
    let last = |to: usize| Reach {
        to,
        lines: false,
        last: true,
    };
    let lines = |to: usize| Reach {
        to,
        lines: true,
        last: false,
    };
    let down = |times: usize| {
        (0..times).fold(at, |to, _| {
            let next = next_line(text, to);
            // A text that ends with a line's end has no line after it.
            if next == text.len() && !(text.ends_with('\n') && op.is_none()) {
                to
            } else {
                next
            }
        })
    };
    let up = |times: usize| {
        (0..times).fold(at, |to, _| {
            line_start(text, line_start(text, to).saturating_sub(1))
        })
    };
    // At the same distance from its line's start.
    let along = |line: usize| {
        let wide = text[line_start(text, at)..at].chars().count();
        let line = line_start(text, line)..line_end(text, line);
        let end = text[line.clone()].char_indices().nth(wide);
        end.map_or(line.end, |(i, _)| line.start + i)
    };
    if key.g {
        return Some(match key.key {
            'g' => lines(first_letter(text, line_number(text, times))),
            'e' | 'E' => last(again(&|a| word_last_back(text, a, key.key == 'E'))),
            'j' => lines(along(down(times))),
            'k' => lines(along(up(times))),
            '_' => {
                let line = down(times - 1);
                let line = line_start(text, line)..line_end(text, line);
                let words = text[line.clone()].trim_end().len();
                last(before(text, line.start + words).max(line.start))
            }
            _ => return None,
        });
    }
    let big = key.key.is_uppercase();
    Some(match key.key {
        'h' => {
            let start = line_start(text, at);
            place(again(&|a| {
                if a > start { unicode::prev(text, a) } else { a }
            }))
        }
        'l' => {
            let end = line_end(text, at);
            place(again(&|a| {
                if a < end {
                    unicode::next(text, a).min(end)
                } else {
                    a
                }
            }))
        }
        '0' => place(line_start(text, at)),
        '^' => place(first_letter(text, at)),
        '$' => {
            let end = line_end(text, down(times - 1));
            match op {
                Some(_) => place(end),
                None => last(on_letter(text, end)),
            }
        }
        'w' | 'W' if op == Some(Op::Change) && kind_at(text, at, big) != 0 => {
            // It leaves the space after the word.
            let mut to = at;
            let this = kind_at(text, at, big);
            while to < text.len() && kind_at(text, to, big) == this {
                to = after(text, to);
            }
            for _ in 1..times {
                to = after(text, word_last(text, before(text, to), big));
            }
            place(to)
        }
        'w' | 'W' => {
            let to = again(&|a| word(text, a, big));
            // It doesn't take a line's end with its last word.
            let crossed = op.is_some() && text[at..to].contains('\n');
            let words = text[at..to].trim_end().len();
            match crossed && words > 0 {
                true => place(line_end(text, at + words)),
                false if crossed && times == 1 => place(line_end(text, at)),
                false => place(to),
            }
        }
        'b' | 'B' => place(again(&|a| word_back(text, a, big))),
        'e' | 'E' => last(again(&|a| word_last(text, a, big))),
        'G' => match count {
            Some(line) => lines(first_letter(text, line_number(text, line))),
            None => {
                let end = match text.ends_with('\n') {
                    true => text.len() - 1,
                    false => text.len(),
                };
                lines(first_letter(text, end))
            }
        },
        '{' => place(again(&|a| paragraph(text, a, false))),
        '}' => place(again(&|a| paragraph(text, a, true))),
        ')' => place(again(&|a| sentence(text, a).end)),
        '(' => place(again(&|a| match sentence(text, a).start {
            start if start == a && a > 0 => {
                let back = text[..a].trim_end().len();
                sentence(text, before(text, back)).start
            }
            start => start,
        })),
        '%' => last(partner(text, at)?),
        'j' => lines(along(down(times))),
        'k' => lines(along(up(times))),
        '+' | '\r' => lines(first_letter(text, down(times))),
        '-' => lines(first_letter(text, up(times))),
        '_' => lines(first_letter(text, down(times - 1))),
        'f' | 't' => {
            let line = after(text, at).min(line_end(text, at))..line_end(text, at);
            let found = text[line.clone()].match_indices(key.to?).nth(times - 1)?;
            let to = line.start + found.0;
            last(if key.key == 't' { before(text, to) } else { to })
        }
        'F' | 'T' => {
            let start = line_start(text, at);
            let (to, _) = text[start..at].rmatch_indices(key.to?).nth(times - 1)?;
            place(match key.key {
                'T' => after(text, start + to),
                _ => start + to,
            })
        }
        _ => return None,
    })
}

/// What an operator takes up to where a motion led. One that ends at the start of a line
/// leaves that line alone, and takes whole lines if it began with one.
pub fn taken(text: &str, at: usize, reach: Reach) -> (Range<usize>, bool) {
    let mut range = at.min(reach.to)..at.max(reach.to);
    if reach.last {
        let end = line_end(text, range.end).max(range.end);
        range.end = unicode::next(text, range.end).min(end);
    }
    let crosses = text[range.clone()].contains('\n');
    if reach.lines || reach.last || !crosses || range.end != line_start(text, range.end) {
        return (range, reach.lines);
    }
    let whole = range.start <= first_letter(text, range.start);
    range.end = line_end(text, range.end - 1);
    (range, whole)
}

/// Where a line starts, by its number from 1. The last one, if there are fewer.
pub fn line_number(text: &str, number: usize) -> usize {
    let mut ends = text.match_indices('\n').map(|(i, _)| i + 1);
    match number {
        0 | 1 => 0,
        n => ends
            .nth(n - 2)
            .unwrap_or_else(|| line_start(text, text.len())),
    }
}

/// The stretch that an object takes, and whether it is lines.
pub fn object(
    text: &str,
    at: usize,
    what: char,
    around: bool,
    times: usize,
) -> Option<(Range<usize>, bool)> {
    let line = line_start(text, at)..line_end(text, at);
    let at = at.min(line.end);
    match what {
        'w' | 'W' => {
            let big = what == 'W';
            let this = kind_at(text, at, big);
            let end_of = |mut to: usize| {
                let this = kind_at(text, to, big);
                while to < line.end && kind_at(text, to, big) == this {
                    to = after(text, to);
                }
                to
            };
            let mut start = at;
            while start > line.start && kind_at(text, before(text, start), big) == this {
                start = before(text, start);
            }
            let mut end = end_of(at);
            for _ in 1..times {
                end = end_of(end);
            }
            if around {
                let next = end_of(end);
                if this == 0 || end < line.end && kind_at(text, end, big) == 0 {
                    end = next;
                } else {
                    let space = text[line.start..start].trim_end_matches([' ', '\t']);
                    start = line.start + space.len();
                }
            }
            Some((start..end, false))
        }
        's' => {
            let Range { start, end } = sentence(text, at);
            let inner = start + text[start..end].trim_end().len();
            Some((start..if around { end } else { inner }, false))
        }
        'p' => {
            let blank = is_blank(text, at);
            let mut start = line.start;
            while start > 0 && is_blank(text, start - 1) == blank {
                start = line_start(text, start - 1);
            }
            let run = |mut to: usize, blank: bool| {
                while to < text.len() && is_blank(text, to) == blank {
                    to = next_line(text, to);
                }
                to
            };
            let mut end = run(at, blank);
            if around {
                let more = run(end, !blank);
                if more == end && !blank {
                    while start > 0 && is_blank(text, start - 1) {
                        start = line_start(text, start - 1);
                    }
                }
                end = more;
            }
            Some((start..end, true))
        }
        '"' | '\'' | '`' | '*' | '_' | '~' | '|' => {
            // Runs of the sign are pairs, in order: `**bold**`.
            let mut runs: Vec<Range<usize>> = Vec::new();
            for (i, _) in text[line.clone()].match_indices(what) {
                let i = line.start + i;
                match runs.last_mut() {
                    Some(run) if run.end == i => run.end = i + 1,
                    _ => runs.push(i..i + 1),
                }
            }
            let cells = what == '|';
            let step = if cells { 1 } else { 2 };
            let pairs = runs.windows(2).step_by(step);
            let mut fits = pairs.filter(|p| p[1].end > at);
            let pair = fits.find(|p| p[0].start <= at || !cells)?;
            Some(match around {
                true => (pair[0].start..pair[1].end, false),
                false => (pair[0].end..pair[1].start, false),
            })
        }
        _ => {
            let (open, close) = match what {
                '(' | ')' | 'b' => ('(', ')'),
                '[' | ']' => ('[', ']'),
                '{' | '}' | 'B' => ('{', '}'),
                '<' | '>' => ('<', '>'),
                _ => return None,
            };
            let mut deep = 0;
            let on_close = text[at..].starts_with(close);
            let mut back = text[..at].char_indices().rev();
            let start = match text[at..].starts_with(open) {
                true => at,
                false => {
                    let around = back.find(|(_, c)| {
                        deep += (*c == close) as i32 - (*c == open) as i32;
                        deep < 0
                    });
                    // Outside of any, the next one in the line.
                    let next = || Some(at + text[at..line.end].find(open)?);
                    around.map(|(i, _)| i).or_else(next)?
                }
            };
            deep = 0;
            let mut rest = text[start..].char_indices();
            let end = match on_close {
                true => at,
                false => {
                    start
                        + rest
                            .find(|(_, c)| {
                                deep += (*c == open) as i32 - (*c == close) as i32;
                                deep == 0
                            })?
                            .0
                }
            };
            Some(match around {
                true => (start..end + 1, false),
                false => (start + 1..end, false),
            })
        }
    }
}

/// A text with its letters large, small, or the other way round.
pub fn recased(text: &str, op: Op) -> String {
    match op {
        Op::Upper => text.to_uppercase(),
        Op::Lower => text.to_lowercase(),
        _ => text
            .chars()
            .flat_map(|c| match c.is_uppercase() {
                true => c.to_lowercase().collect::<Vec<_>>(),
                false => c.to_uppercase().collect(),
            })
            .collect(),
    }
}

/// `/this/that/g` after an `s`: what to find, what to put there, and the letters after.
pub fn substitution(line: &str) -> Option<(String, String, String)> {
    let sign = line
        .chars()
        .next()
        .filter(|c| !c.is_alphanumeric() && *c != ' ')?;
    let mut parts = vec![String::new()];
    let mut rest = line[sign.len_utf8()..].chars().peekable();
    while let Some(c) = rest.next() {
        let last = parts.last_mut()?;
        match c {
            '\\' if rest.peek() == Some(&sign) => last.extend(rest.next()),
            '\\' => {
                last.push(c);
                last.extend(rest.next());
            }
            c if c == sign => parts.push(String::new()),
            c => last.push(c),
        }
    }
    parts.resize(3, String::new());
    let [find, put, how] = parts.try_into().ok()?;
    (!find.is_empty()).then_some((find, put, how))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(pressed: &str) -> Keys {
        match read(pressed, false) {
            Read::Do(keys) => keys,
            other => panic!("{pressed}: {other:?}"),
        }
    }

    #[test]
    fn keys_are_read() {
        for more in [
            "2", "d", "2d3", "f", "\"", "\"a", "g", "di", "z", ":w", "dg", "\"a2d",
        ] {
            assert_eq!(read(more, false), Read::More, "{more}");
        }
        for nothing in ["Q", "dQ", "gz", "dx", "cd", "diz"] {
            assert_eq!(read(nothing, false), Read::Nothing, "{nothing}");
        }
        let all = keys("\"a2d3w");
        assert_eq!(
            (all.register, all.count, all.op),
            (Some('a'), Some(6), Some(Op::Delete))
        );
        assert_eq!(keys("dd").what, What::Lines);
        assert_eq!(keys("guu").what, What::Lines);
        assert_eq!(keys("g~~").what, What::Lines);
        assert_eq!(keys("ci*").what, What::Object('*', false));
        assert_eq!(keys(":w a\r").what, What::Line(":w a".into()));
        assert_eq!(keys("d/x\r").op, Some(Op::Delete));
        assert_eq!(keys("0").count, None);
        assert!(matches!(read("d", true), Read::Do(_)));
        assert!(matches!(
            keys("rx").what,
            What::Act(Key {
                key: 'r',
                to: Some('x'),
                ..
            })
        ));
    }

    /// What is left of a text when `d` goes with a motion or an object. `|` is the cursor.
    fn cut(text: &str, pressed: &str) -> String {
        let at = text.find('|').unwrap();
        let text = text.replacen('|', "", 1);
        let keys = keys(pressed);
        let times = keys.count.unwrap_or(1);
        let range = match keys.what {
            What::Motion(key) => {
                let to = reach(&text, at, key, keys.count, keys.op).expect("a place");
                let (range, lines) = taken(&text, at, to);
                match lines {
                    true => line_start(&text, range.start)..next_line(&text, range.end),
                    false => range,
                }
            }
            What::Object(kind, around) => object(&text, at, kind, around, times).expect("one").0,
            _ => panic!("{pressed}"),
        };
        format!("{}|{}", &text[..range.start], &text[range.end..])
    }

    #[test]
    fn motions_and_objects_take_what_they_should() {
        let all = [
            ("one |two three", "dw", "one |three"),
            ("one |two\nthree", "dw", "one |\nthree"),
            ("one |two three", "cw", "one | three"),
            ("|one two three", "d2w", "|three"),
            ("|one, two", "dw", "|, two"),
            ("|one, two", "dW", "|two"),
            ("one two| three", "db", "one | three"),
            ("|one two", "de", "| two"),
            ("one t|wo\r\nx", "d$", "one t|\r\nx"),
            ("one t|wo", "d0", "|wo"),
            ("  one t|wo", "d^", "  |wo"),
            ("a\nb|b\nc\nd\n", "dj", "a\n|d\n"),
            ("a\nbb\nc|c\nd\n", "dk", "a\n|d\n"),
            ("a\nb|b\nc\n", "dG", "a\n|"),
            ("a\nb|b\nc\n", "dgg", "|c\n"),
            ("|a(b, c)d", "df)", "|d"),
            ("|a(b, c)d", "dt,", "|, c)d"),
            ("a(b, c)|d", "dF(", "a|d"),
            ("a|(b(c)d)e", "d%", "a|e"),
            ("a(b(c)d|)e", "d%", "a|e"),
            ("a\nb|b\n\nc", "d}", "a\nb|\n\nc"),
            ("a\n|bb\n\nc", "d}", "a\n|\nc"),
            ("a |b (c d) e", "di(", "a b (|) e"),
            ("|One is. Two is! Three", "d)", "|Two is! Three"),
            ("One is. Two |is! Three", "d(", "One is. |is! Three"),
            ("one t|wo three", "diw", "one | three"),
            ("one t|wo three", "daw", "one |three"),
            ("one tw|o", "daw", "one|"),
            ("One is. T|wo is! Three", "dis", "One is. | Three"),
            ("One is. T|wo is! Three", "das", "One is. |Three"),
            ("a\n\nb\n|c\n\nd\n", "dip", "a\n\n|\nd\n"),
            ("a\n\nb\n|c\n\nd\n", "dap", "a\n\n|d\n"),
            ("say \"h|i\" to", "di\"", "say \"|\" to"),
            ("s|ay \"hi\" to", "di\"", "say \"|\" to"),
            ("say **h|i** to", "di*", "say **|** to"),
            ("say **h|i** to", "da*", "say | to"),
            ("a (b (c) |d) e", "dib", "a (|) e"),
            ("a (b (|c) d) e", "da(", "a (b | d) e"),
            ("| a | b|b | c |", "di|", "|| b | c |"),
            ("één |twée drie", "dw", "één |drie"),
        ];
        for (text, pressed, left) in all {
            if pressed == "di|" {
                continue;
            }
            assert_eq!(cut(text, pressed), left, "{pressed} in {text:?}");
        }
        assert_eq!(
            object("| a | bb | c |", 7, '|', false, 1),
            Some((5..9, false))
        );
    }

    #[test]
    fn nothing_leads_out_of_a_text() {
        let text = "Één twee.\r\n\r\n  (dríe) \"x\" **b** \n\n\ttab 漢字. Yes!\n";
        let mut all: Vec<String> = MOTIONS.chars().map(String::from).collect();
        all.extend(
            [
                "gg", "ge", "gE", "gj", "gk", "g_", "fe", "Te", "3w", "5G", "2$",
            ]
            .map(String::from),
        );
        for text in [text, "", "\n", "x", &text[..text.len() - 1]] {
            for (at, _) in text.char_indices().chain([(text.len(), ' ')]) {
                for pressed in &all {
                    for op in [None, Some(Op::Delete), Some(Op::Change)] {
                        let What::Motion(key) = keys(pressed).what else {
                            panic!()
                        };
                        if let Some(reach) = reach(text, at, key, keys(pressed).count, op) {
                            assert!(text.is_char_boundary(reach.to), "{pressed} at {at}");
                        }
                    }
                }
                for what in "wWsp\"*b[".chars() {
                    for around in [false, true] {
                        if let Some((range, _)) = object(text, at, what, around, 2) {
                            assert!(range.start <= range.end, "{what} at {at} in {text:?}");
                            let _ = &text[range];
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn substitutions_are_read() {
        let read = substitution("/a\\/b/c\\n/g").unwrap();
        assert_eq!(read, ("a/b".into(), "c\\n".into(), "g".into()));
        assert_eq!(substitution("#x#y").unwrap().1, "y");
        assert!(substitution("pell").is_none() && substitution("//x").is_none());
    }
}
