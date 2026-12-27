//! Regular expressions for find and replace. All ways through a pattern are followed side
//! by side, one letter at a time, so that no pattern takes longer than its length times
//! that of the text.

use crate::lang::say;
use std::ops::Range;

/// What a pattern becomes: steps, run by many threads at once.
#[derive(Clone, Debug)]
enum Step {
    Letter(char),
    /// Anything but the end of a line.
    Any,
    Set(Set),
    /// Goes on in both places; what the first of them finds is preferred.
    Fork(usize, usize),
    Jump(usize),
    /// Keeps the place, as the start or the end of a group.
    Keep(usize),
    At(Place),
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    LineStart,
    LineEnd,
    WordEdge,
    NoWordEdge,
}

#[derive(Clone, Debug, Default)]
struct Set {
    not: bool,
    ranges: Vec<(char, char)>,
    kinds: Vec<(Kind, bool)>,
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Digit,
    Word,
    Space,
}

impl Kind {
    fn has(self, c: char) -> bool {
        match self {
            Kind::Digit => c.is_ascii_digit(),
            Kind::Word => c.is_alphanumeric() || c == '_',
            Kind::Space => c.is_whitespace(),
        }
    }
}

impl Set {
    fn has(&self, c: char, fold: bool) -> bool {
        let within = |c: char| {
            self.ranges
                .iter()
                .any(|(from, to)| (*from..=*to).contains(&c))
        };
        let found = within(c)
            || fold && (within(lower(c)) || within(upper(c)))
            || self.kinds.iter().any(|(kind, is)| kind.has(c) == *is);
        found != self.not
    }
}

/// The small letter, where it is one letter too.
fn lower(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    let mut small = c.to_lowercase();
    match (small.next(), small.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

fn upper(c: char) -> char {
    let mut large = c.to_uppercase();
    match (large.next(), large.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

/// A part of a pattern, before it is made into steps.
#[derive(Clone, Debug)]
enum Part {
    Nothing,
    One(Step),
    Row(Vec<Part>),
    Either(Vec<Part>),
    Group(usize, Box<Part>),
    Times {
        part: Box<Part>,
        least: usize,
        most: Option<usize>,
        lazy: bool,
    },
}

struct Reader<'a> {
    rest: std::iter::Peekable<std::str::Chars<'a>>,
    groups: usize,
    depth: usize,
}

const MOST_STEPS: usize = 20_000;

impl Reader<'_> {
    fn either(&mut self) -> Result<Part, String> {
        self.depth += 1;
        if self.depth > 100 {
            return Err(say!("There are too many groups in groups").into());
        }
        let mut ways = vec![self.row()?];
        while self.rest.next_if_eq(&'|').is_some() {
            ways.push(self.row()?);
        }
        self.depth -= 1;
        Ok(match ways.len() {
            1 => ways.remove(0),
            _ => Part::Either(ways),
        })
    }

    fn row(&mut self) -> Result<Part, String> {
        let mut row = Vec::new();
        while let Some(c) = self.rest.next_if(|c| !['|', ')'].contains(c)) {
            let part = match c {
                '(' => self.group()?,
                '[' => Part::One(Step::Set(self.set()?)),
                '.' => Part::One(Step::Any),
                '^' => Part::One(Step::At(Place::LineStart)),
                '$' => Part::One(Step::At(Place::LineEnd)),
                '*' | '+' | '?' => return Err(say!("There is nothing before the {c}", c)),
                // However the file ends its lines.
                '\\' if self.rest.next_if_eq(&'n').is_some() => Part::Row(vec![
                    Part::Times {
                        part: Box::new(Part::One(Step::Letter('\r'))),
                        least: 0,
                        most: Some(1),
                        lazy: false,
                    },
                    Part::One(Step::Letter('\n')),
                ]),
                '\\' => Part::One(self.escape()?),
                c => Part::One(Step::Letter(c)),
            };
            row.push(self.times(part)?);
        }
        Ok(match row.len() {
            0 => Part::Nothing,
            1 => row.remove(0),
            _ => Part::Row(row),
        })
    }

    fn group(&mut self) -> Result<Part, String> {
        let mut number = None;
        if self.rest.next_if_eq(&'?').is_some() {
            match self.rest.next() {
                Some(':') => {}
                _ => return Err(say!("Of the groups with a ? only (?: is known").into()),
            }
        } else {
            self.groups += 1;
            number = Some(self.groups);
        }
        let inner = self.either()?;
        if self.rest.next().is_none() {
            return Err(say!("A ) is missing").into());
        }
        Ok(match number {
            Some(number) => Part::Group(number, Box::new(inner)),
            None => inner,
        })
    }

    /// The `*` and such after a part.
    fn times(&mut self, part: Part) -> Result<Part, String> {
        let (least, most) = match self.rest.peek() {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            Some('{') => {
                // Only a letter, if no numbers follow it.
                let ahead: String = self
                    .rest
                    .clone()
                    .skip(1)
                    .take_while(|c| *c != '}')
                    .collect();
                let number = |s: &str| s.parse::<usize>().ok();
                let (least, most) = match ahead.split_once(',') {
                    None => (number(&ahead), number(&ahead)),
                    Some((least, "")) => (number(least), None),
                    Some((least, most)) => match number(most) {
                        Some(most) => (number(least), Some(most)),
                        None => return Ok(part),
                    },
                };
                let Some(least) = least else { return Ok(part) };
                if most.is_some_and(|most| most < least) || least.max(most.unwrap_or(0)) > 1000 {
                    return Err(say!("{{ahead}} is no number of times", ahead));
                }
                self.rest.nth(ahead.chars().count());
                (least, most)
            }
            _ => return Ok(part),
        };
        self.rest.next();
        let lazy = self.rest.next_if_eq(&'?').is_some();
        if matches!(self.rest.peek(), Some('*' | '+' | '?')) {
            return Err(say!("It is said twice how many times").into());
        }
        Ok(Part::Times {
            part: Box::new(part),
            least,
            most,
            lazy,
        })
    }

    fn escape(&mut self) -> Result<Step, String> {
        let kind = |kind, is| {
            Step::Set(Set {
                not: false,
                ranges: Vec::new(),
                kinds: vec![(kind, is)],
            })
        };
        let c = self
            .rest
            .next()
            .ok_or(say!("There is nothing after the \\"))?;
        Ok(match c {
            'd' => kind(Kind::Digit, true),
            'D' => kind(Kind::Digit, false),
            'w' => kind(Kind::Word, true),
            'W' => kind(Kind::Word, false),
            's' => kind(Kind::Space, true),
            'S' => kind(Kind::Space, false),
            'b' => Step::At(Place::WordEdge),
            'B' => Step::At(Place::NoWordEdge),
            'n' => Step::Letter('\n'),
            't' => Step::Letter('\t'),
            'r' => Step::Letter('\r'),
            'u' | 'x' => {
                let digits = if c == 'u' { 4 } else { 2 };
                let code: String = self.rest.by_ref().take(digits).collect();
                let letter = u32::from_str_radix(&code, 16).ok().and_then(char::from_u32);
                Step::Letter(letter.ok_or(say!("\\{c}{code} is no letter", c, code))?)
            }
            c if c.is_ascii_alphanumeric() => return Err(say!("There is no \\{c}", c)),
            c => Step::Letter(c),
        })
    }

    fn set(&mut self) -> Result<Set, String> {
        let mut set = Set {
            not: self.rest.next_if_eq(&'^').is_some(),
            ..Set::default()
        };
        let mut first = true;
        loop {
            let missing = say!("A ] is missing");
            let from = match self.rest.next().ok_or(missing)? {
                ']' if !first => return Ok(set),
                '\\' => match self.escape()? {
                    Step::Letter(c) => c,
                    Step::Set(inner) => {
                        set.kinds.extend(inner.kinds);
                        first = false;
                        continue;
                    }
                    _ => return Err(say!("\\b means nothing between [ and ]").into()),
                },
                c => c,
            };
            first = false;
            let mut ahead = self.rest.clone();
            let mut to = from;
            if ahead.next() == Some('-') && ahead.next().is_some_and(|c| c != ']') {
                self.rest.next();
                to = match self.rest.next().ok_or(missing)? {
                    '\\' => match self.escape()? {
                        Step::Letter(c) => c,
                        _ => return Err(say!("A range goes from a letter to a letter").into()),
                    },
                    c => c,
                };
            }
            if to < from {
                return Err(say!("{from}-{to} goes backwards", from, to));
            }
            set.ranges.push((from, to));
        }
    }
}

#[derive(Clone, Debug)]
pub struct Regex {
    steps: Vec<Step>,
    /// Large and small letters are the same.
    fold: bool,
    /// Two for each group, and for all of it.
    places: usize,
    /// The bytes a match can start with, unless it can start with any.
    first: Option<Box<[bool; 256]>>,
}

/// Places in the text: where all of it is, and each group.
pub type Found = Vec<Option<Range<usize>>>;

#[derive(Default)]
struct Threads {
    list: Vec<(usize, Vec<usize>)>,
    /// For each step, the round it was last reached in.
    reached: Vec<usize>,
}

impl Regex {
    pub fn new(pattern: &str, fold: bool) -> Result<Regex, String> {
        let mut reader = Reader {
            rest: pattern.chars().peekable(),
            groups: 0,
            depth: 0,
        };
        let part = reader.either()?;
        if reader.rest.next().is_some() {
            return Err(say!("There is a ) too many").into());
        }
        Regex::made(&part, reader.groups, fold)
    }

    /// Finds the text as it is.
    pub fn plain(text: &str, fold: bool) -> Regex {
        let letters = text.chars().map(|c| Part::One(Step::Letter(c)));
        let row = Part::Row(letters.collect());
        Regex::made(&row, 0, fold).expect("a text has no mistakes")
    }

    fn made(part: &Part, groups: usize, fold: bool) -> Result<Regex, String> {
        let mut regex = Regex {
            steps: vec![Step::Keep(0)],
            fold,
            places: groups * 2 + 2,
            first: None,
        };
        // A text to be found as it is can be as long as it likes.
        let most = MOST_STEPS.max(match part {
            Part::Row(row) => row.len() + 3,
            _ => 0,
        });
        regex.add(part, most)?;
        regex.steps.push(Step::Keep(1));
        regex.steps.push(Step::Done);
        regex.first = regex.first_bytes();
        Ok(regex)
    }

    fn add(&mut self, part: &Part, most_steps: usize) -> Result<(), String> {
        if self.steps.len() > most_steps {
            return Err(say!("This is too much to look for at once").into());
        }
        match part {
            Part::Nothing => {}
            Part::One(Step::Letter(c)) if self.fold => self.steps.push(Step::Letter(lower(*c))),
            Part::One(step) => self.steps.push(step.clone()),
            Part::Row(row) => row.iter().try_for_each(|p| self.add(p, most_steps))?,
            Part::Group(number, inner) => {
                self.steps.push(Step::Keep(number * 2));
                self.add(inner, most_steps)?;
                self.steps.push(Step::Keep(number * 2 + 1));
            }
            Part::Either(ways) => {
                let mut ends = Vec::new();
                for (i, way) in ways.iter().enumerate() {
                    let fork = self.steps.len();
                    if i + 1 < ways.len() {
                        self.steps.push(Step::Done);
                    }
                    self.add(way, most_steps)?;
                    if i + 1 < ways.len() {
                        ends.push(self.steps.len());
                        self.steps.push(Step::Done);
                        self.steps[fork] = Step::Fork(fork + 1, self.steps.len());
                    }
                }
                let end = self.steps.len();
                ends.iter().for_each(|at| self.steps[*at] = Step::Jump(end));
            }
            Part::Times {
                part,
                least,
                most,
                lazy,
            } => {
                let fork = |on: usize, past: usize| match lazy {
                    true => Step::Fork(past, on),
                    false => Step::Fork(on, past),
                };
                for _ in 0..*least {
                    self.add(part, most_steps)?;
                }
                match most {
                    None => {
                        let start = self.steps.len();
                        self.steps.push(Step::Done);
                        self.add(part, most_steps)?;
                        self.steps.push(Step::Jump(start));
                        self.steps[start] = fork(start + 1, self.steps.len());
                    }
                    Some(most) => {
                        let mut forks = Vec::new();
                        for _ in *least..*most {
                            forks.push(self.steps.len());
                            self.steps.push(Step::Done);
                            self.add(part, most_steps)?;
                        }
                        let end = self.steps.len();
                        forks
                            .iter()
                            .for_each(|at| self.steps[*at] = fork(at + 1, end));
                    }
                }
            }
        }
        Ok(())
    }

    fn first_bytes(&self) -> Option<Box<[bool; 256]>> {
        let mut bytes = Box::new([false; 256]);
        let mut seen = vec![false; self.steps.len()];
        let mut next = vec![0];
        while let Some(at) = next.pop() {
            if std::mem::replace(&mut seen[at], true) {
                continue;
            }
            match &self.steps[at] {
                Step::Letter(c) => {
                    let mut add = |c: char| {
                        let mut room = [0; 4];
                        bytes[c.encode_utf8(&mut room).as_bytes()[0] as usize] = true;
                    };
                    add(*c);
                    if self.fold {
                        add(upper(*c));
                        // Some letters beyond ASCII have an ASCII one as their small one.
                        if c.is_ascii_alphabetic() {
                            bytes[0xC0..].fill(true);
                        }
                    }
                    if !c.is_ascii() {
                        bytes[0x80..].fill(true);
                    }
                }
                Step::Any | Step::Set(_) | Step::Done => return None,
                Step::Fork(a, b) => next.extend([*a, *b]),
                Step::Jump(to) => next.push(*to),
                Step::Keep(_) | Step::At(_) => next.push(at + 1),
            }
        }
        Some(bytes)
    }

    /// The first match from a place on.
    pub fn find(&self, text: &str, from: usize) -> Option<Found> {
        self.find_in(text, from, &mut Default::default())
    }

    fn find_in(&self, text: &str, from: usize, room: &mut Room) -> Option<Found> {
        let bytes = text.as_bytes();
        room.now.reached.resize(self.steps.len(), 0);
        room.next.reached.resize(self.steps.len(), 0);
        room.now.list.clear();
        let mut best: Option<Vec<usize>> = None;
        let mut at = from;
        loop {
            if room.now.list.is_empty() {
                if best.is_some() {
                    break;
                }
                // Nothing has begun here, so go to where something can.
                if let Some(first) = &self.first {
                    at += bytes[at..].iter().position(|b| first[*b as usize])?;
                }
            }
            let c = text[at..].chars().next();
            if best.is_none() {
                if room.now.list.is_empty() {
                    room.round += 1;
                }
                let places = vec![usize::MAX; self.places];
                self.reach(
                    text,
                    at,
                    0,
                    places,
                    &mut room.now,
                    room.round,
                    &mut room.jobs,
                );
            }
            room.round += 1;
            room.next.list.clear();
            let after = at + c.map_or(0, char::len_utf8);
            let folded = c.map(|c| if self.fold { lower(c) } else { c });
            for (step, places) in room.now.list.drain(..) {
                let on = match &self.steps[step] {
                    Step::Letter(letter) => folded == Some(*letter),
                    Step::Any => c.is_some_and(|c| !['\n', '\r'].contains(&c)),
                    Step::Set(set) => c.is_some_and(|c| set.has(c, self.fold)),
                    _ => {
                        // Done: whatever comes after this one in the list is worth less.
                        best = Some(places);
                        break;
                    }
                };
                if on {
                    let (next, jobs) = (&mut room.next, &mut room.jobs);
                    self.reach(text, after, step + 1, places, next, room.round, jobs);
                }
            }
            room.now.list.clear();
            std::mem::swap(&mut room.now, &mut room.next);
            if c.is_none() {
                break;
            }
            at = after;
        }
        let best = best?;
        let group = |p: &[usize]| (p[0] != usize::MAX && p[1] != usize::MAX).then(|| p[0]..p[1]);
        Some(best.chunks(2).map(group).collect())
    }

    /// Adds a thread at a step, or at all the steps that follow without a letter.
    #[allow(clippy::too_many_arguments)]
    fn reach(
        &self,
        text: &str,
        at: usize,
        step: usize,
        mut places: Vec<usize>,
        threads: &mut Threads,
        round: usize,
        jobs: &mut Vec<Job>,
    ) {
        jobs.push(Job::Go(step));
        while let Some(job) = jobs.pop() {
            let step = match job {
                Job::Go(step) => step,
                Job::Put(place, back) => {
                    places[place] = back;
                    continue;
                }
            };
            if std::mem::replace(&mut threads.reached[step], round) == round {
                continue;
            }
            match &self.steps[step] {
                Step::Jump(to) => jobs.push(Job::Go(*to)),
                Step::Fork(first, second) => {
                    jobs.push(Job::Go(*second));
                    jobs.push(Job::Go(*first));
                }
                Step::Keep(place) => {
                    jobs.push(Job::Put(*place, places[*place]));
                    places[*place] = at;
                    jobs.push(Job::Go(step + 1));
                }
                Step::At(place) => {
                    if is_at(text, at, *place) {
                        jobs.push(Job::Go(step + 1));
                    }
                }
                _ => threads.list.push((step, places.clone())),
            }
        }
    }

    /// Every match, one after the other, but no more than some.
    pub fn all(&self, text: &str, most: usize) -> Vec<Found> {
        let mut room = Room::default();
        let mut found = Vec::new();
        let mut from = 0;
        while found.len() < most && from <= text.len() {
            let Some(next) = self.find_in(text, from, &mut room) else {
                break;
            };
            let whole = next[0].clone().expect("a match is somewhere");
            from = whole.end;
            if whole.is_empty() {
                from += text[from..].chars().next().map_or(1, char::len_utf8);
            }
            found.push(next);
        }
        found
    }
}

enum Job {
    Go(usize),
    Put(usize, usize),
}

/// What a search works with, kept from one match to the next.
#[derive(Default)]
struct Room {
    now: Threads,
    next: Threads,
    jobs: Vec<Job>,
    round: usize,
}

fn is_at(text: &str, at: usize, place: Place) -> bool {
    let before = text[..at].chars().next_back();
    let after = text[at..].chars().next();
    let word = |c: Option<char>| c.is_some_and(|c| Kind::Word.has(c));
    match place {
        Place::LineStart => before.is_none_or(|c| c == '\n'),
        Place::LineEnd => text[at..].starts_with("\r\n") || after.is_none_or(|c| c == '\n'),
        Place::WordEdge => word(before) != word(after),
        Place::NoWordEdge => word(before) == word(after),
    }
}

/// All of what was found.
pub fn whole(found: &Found) -> Range<usize> {
    found[0].clone().unwrap_or_default()
}

/// What a match is replaced with, where `$1` is its first group and `$0` all of it.
pub fn filled(with: &str, text: &str, found: &Found, eol: &str) -> String {
    let mut out = String::new();
    let mut rest = with.chars().peekable();
    while let Some(c) = rest.next() {
        match c {
            '$' if rest.next_if_eq(&'$').is_some() => out.push('$'),
            '$' if rest.peek().is_some_and(char::is_ascii_digit) => {
                let number = rest.next().and_then(|c| c.to_digit(10)).unwrap_or(0);
                if let Some(Some(group)) = found.get(number as usize) {
                    out += &text[group.clone()];
                }
            }
            '\\' => match rest.next() {
                Some('n') => out += eol,
                Some('t') => out.push('\t'),
                Some('\\') | None => out.push('\\'),
                Some(c) => out.extend(['\\', c]),
            },
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(pattern: &str, text: &str) -> Vec<String> {
        let regex = Regex::new(pattern, false).unwrap();
        let found = regex.all(text, 100);
        found
            .iter()
            .map(|f| text[f[0].clone().unwrap()].to_owned())
            .collect()
    }

    #[test]
    fn patterns_find_what_they_say() {
        assert_eq!(all("a+", "baaa a"), ["aaa", "a"]);
        assert_eq!(all("a+?", "aaa"), ["a", "a", "a"]);
        assert_eq!(
            all("colou?r|gr[ae]y", "color grey colour"),
            ["color", "grey", "colour"]
        );
        assert_eq!(all("ab|abc", "abc"), ["ab"]);
        assert_eq!(all("(?:ab|abc)$", "abc"), ["abc"]);
        assert_eq!(all(r"\b\w{3}\b", "one three two"), ["one", "two"]);
        assert_eq!(all(r"\d{2,3}", "1 12 1234"), ["12", "123"]);
        assert_eq!(all("^#+ .*$", "# One\ntext\n## Två"), ["# One", "## Två"]);
        assert_eq!(all("[^a-c]", "abcdé"), ["d", "é"]);
        assert_eq!(all("[]x-]+", "a]x-b"), ["]x-"]);
        assert_eq!(all(r"[\d.]+", "v1.20"), ["1.20"]);
        assert_eq!(all("x*", "axb"), ["", "x", "", ""][..].to_vec());
        assert_eq!(all("(a*)*b", "aaab"), ["aaab"]);
        assert_eq!(all("a{,2}", "a{,2}"), ["a{,2}"]);
        assert_eq!(all(r"\*\*(.+?)\*\*", "**a** and **b**"), ["**a**", "**b**"]);
        assert_eq!(all(r"a$\n.", "a\r\nb"), ["a\r\nb"]);
        // One that takes others until the end of time.
        assert_eq!(all("(a|a)*c", &"a".repeat(3000)), Vec::<String>::new());
        for wrong in [
            "(", "a)", "[a", "*", "a**", "(?=a)", "\\", "\\q", "a{3,1}", "[z-a]",
        ] {
            assert!(Regex::new(wrong, false).is_err(), "{wrong}");
        }
        assert!(Regex::new("((a{999}){999}){999}", false).is_err());
    }

    #[test]
    fn large_letters_are_small_ones_too() {
        let count = |regex: Regex, text| regex.all(text, 100).len();
        assert_eq!(count(Regex::plain("élan", true), "Élan ÉLAN élan elan"), 3);
        assert_eq!(count(Regex::plain("k", true), "kK\u{212a}"), 3);
        assert_eq!(count(Regex::new("[a-z]+", true).unwrap(), "ABC def"), 2);
        assert_eq!(count(Regex::plain("a.b", false), "a.b acb A.b"), 1);
    }

    #[test]
    fn groups_go_into_the_new_text() {
        let regex = Regex::new(r"(\w+) (\w+)?", false).unwrap();
        let text = "to do";
        let found = regex.find(text, 0).unwrap();
        assert_eq!(
            filled("$2-$1$$ $0\\n$7", text, &found, "\n"),
            "do-to$ to do\n"
        );
    }
}
