//! Markdown: CommonMark, GitHub's additions, and what emi understands besides. The parse
//! only ever points into the text. It is a list of top-level blocks, and an edit has only
//! the ones it touches parsed again.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::OnceLock;

use crate::buffer::Edit;
use crate::code::{Tone, Tones};

/// A stretch of one line, after the marks of the blocks it is in.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub src: Range<usize>,
    /// Columns of a tab that are left once the marks before it took some.
    pub pad: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Paragraph,
    Heading {
        level: u8,
        underlined: bool,
    },
    Rule,
    /// `info` is what is after the opening fence; None for code that is only indented.
    Code {
        info: Option<Range<usize>>,
        closed: bool,
    },
    Html,
    Quote,
    List {
        start: Option<u64>,
        mark: u8,
        tight: bool,
    },
    /// `mark` is its bullet or number; `task` its checkbox, and whether it is ticked.
    Item {
        mark: Range<usize>,
        task: Option<(Range<usize>, bool)>,
    },
    /// The lines are its rows: the header, the line under it, and the rest.
    Table {
        aligns: Vec<Align>,
    },
    /// `[label]: address "title"`.
    Definition,
    /// `[^label]: text`; the label with its brackets.
    Footnote {
        label: Range<usize>,
    },
    FrontMatter,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Align {
    #[default]
    None,
    Left,
    Center,
    Right,
}

/// Places are from the start of the top-level block it is in.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub kind: Kind,
    pub src: Range<usize>,
    pub lines: Vec<Line>,
    pub children: Vec<Block>,
    blank_after: bool,
    /// The colors of its lines, if it is code, once they were asked for.
    tones: Colored,
}

#[derive(Clone, Debug, Default)]
struct Colored(OnceCell<Vec<Tones>>);

impl PartialEq for Colored {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Block {
    /// The colors of a line of code, from the line's start. `base` is where the block's
    /// top-level block starts.
    pub fn tones(&self, text: &str, base: usize, line: usize) -> &[(Range<usize>, Tone)] {
        // What is this long is no example but data, and is read again at every key.
        const MOST: usize = 400_000;
        let Kind::Code {
            info: Some(info), ..
        } = &self.kind
        else {
            return &[];
        };
        let all = self.tones.0.get_or_init(|| {
            let info = &text[base + info.start..base + info.end];
            let name = info.split([' ', ',']).next().unwrap_or("");
            let lines = self.code().iter();
            let lines = lines.map(|l| &text[base + l.src.start..base + l.src.end]);
            match self.src.len() < MOST {
                true => crate::code::tones(name, lines),
                false => Vec::new(),
            }
        });
        line.checked_sub(1)
            .and_then(|i| all.get(i))
            .map_or(&[], |t| t)
    }

    /// A code block's lines, without its fences.
    pub fn code(&self) -> &[Line] {
        match self.kind {
            Kind::Code {
                info: Some(_),
                closed,
            } => &self.lines[1..self.lines.len() - closed as usize],
            _ => &self.lines,
        }
    }

    fn shift(&mut self, by: usize) {
        let to = |r: &mut Range<usize>| *r = r.start - by..r.end - by;
        to(&mut self.src);
        for line in &mut self.lines {
            to(&mut line.src);
        }
        match &mut self.kind {
            Kind::Code { info: Some(r), .. } | Kind::Footnote { label: r } => to(r),
            Kind::Item { mark, task } => {
                to(mark);
                if let Some((r, _)) = task {
                    to(r);
                }
            }
            _ => {}
        }
        for child in &mut self.children {
            child.shift(by);
        }
    }
}

pub struct Top {
    pub start: usize,
    pub block: Rc<Block>,
    /// Whether parsing can begin here: nothing before it runs on into it.
    fresh: bool,
    /// The links it defines: the label, the address and the title.
    defines: Rc<Vec<(String, Target)>>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Target {
    pub url: String,
    pub title: Option<String>,
}

/// What links and footnotes can refer to.
#[derive(Default, PartialEq)]
pub struct Refs {
    links: HashMap<String, Target>,
    notes: HashMap<String, ()>,
}

/// A document's footnotes: the number of each, by its label, and where it is first used.
pub type Notes = HashMap<String, (usize, usize)>;

/// Numbers the footnotes as they come up. It only looks for the marks, so it is quick
/// enough for every key.
pub fn notes(text: &str, refs: &Refs) -> Notes {
    let mut notes = Notes::new();
    if refs.notes.is_empty() {
        return notes;
    }
    for (at, _) in text.match_indices("[^") {
        let Some(len) = text[at..].bytes().take(200).position(|b| b == b']') else {
            continue;
        };
        let label = fold(&text[at + 2..at + len]);
        let defines = text[at + len + 1..].starts_with(':')
            && text[..at]
                .rsplit('\n')
                .next()
                .is_some_and(|l| l.trim().is_empty());
        if !defines && refs.notes.contains_key(&label) {
            let number = notes.len() + 1;
            notes.entry(label).or_insert((number, at));
        }
    }
    notes
}

impl Refs {
    pub fn link(&self, label: &str) -> Option<&Target> {
        self.links.get(&fold(label))
    }

    pub fn has_note(&self, label: &str) -> bool {
        self.notes.contains_key(&fold(label))
    }
}

#[derive(Default)]
pub struct Markdown {
    pub tops: Vec<Top>,
    pub refs: Rc<Refs>,
}

impl Markdown {
    pub fn new(text: &str) -> Self {
        let mut markdown = Markdown {
            tops: Parser::new(text, 0).run(|_| false),
            refs: Rc::default(),
        };
        markdown.refs = Rc::new(markdown.collect());
        markdown
    }

    fn collect(&self) -> Refs {
        let mut refs = Refs::default();
        for top in &self.tops {
            for (label, target) in top.defines.iter() {
                match label.strip_prefix('^') {
                    Some(note) => {
                        refs.notes.insert(note.to_owned(), ());
                    }
                    None => {
                        refs.links
                            .entry(label.clone())
                            .or_insert_with(|| target.clone());
                    }
                }
            }
        }
        refs
    }

    /// What stands under the heading or the list item whose line starts here: from the
    /// start of a line to the end of the last that isn't blank. None if there is nothing.
    pub fn under(&self, text: &str, line: usize) -> Option<Range<usize>> {
        let end = line + text[line..].find('\n').unwrap_or(text.len() - line);
        let begins = |at: usize| (line..=end).contains(&at);
        let mut at = self.tops.partition_point(|t| t.start < line);
        let before = at.checked_sub(1).map(|i| &self.tops[i]);
        if before.is_some_and(|t| t.start + t.block.src.end > line) {
            at -= 1;
        }
        let top = self.tops.get(at)?;
        let base = top.start;
        let (first, last) = if let Kind::Heading { level, .. } = top.block.kind {
            if !begins(base + top.block.src.start) {
                return None;
            }
            let next = self.tops[at + 1..].iter().find(
                |t| matches!(t.block.kind, Kind::Heading { level: other, .. } if other <= level),
            );
            let next = next.map_or(text.len(), |t| t.start + t.block.src.start);
            (base + top.block.src.end, next)
        } else {
            let mut block = &*top.block;
            loop {
                let of = |b: &&Block| base + b.src.start <= end && base + b.src.end >= line;
                block = block.children.iter().find(of)?;
                if matches!(block.kind, Kind::Item { .. }) && begins(base + block.src.start) {
                    break;
                }
            }
            let own = block.children.first().filter(|b| b.kind == Kind::Paragraph);
            let own = own.map_or(end, |b| base + b.src.end);
            (own, base + block.src.end)
        };
        let from = first.max(line);
        let from = from + text[from..].find('\n')? + 1;
        let last = from + text.get(from..last)?.trim_end().len();
        (last > from).then_some(from..last)
    }

    /// Whether what is here isn't in a quote or a list.
    pub fn is_top(&self, at: usize) -> bool {
        let top = self.tops.get(self.top_at(at));
        top.is_some_and(|top| top.block.children.is_empty())
    }

    /// The innermost block at a place, and where its top-level block starts.
    pub fn leaf_at(&self, at: usize) -> Option<(usize, &Block)> {
        let top = self.tops.get(self.top_at(at))?;
        let mut block = &*top.block;
        let at = at.checked_sub(top.start)?;
        // Code that never ends goes on past its last line.
        let within = |b: &Block| (b.src.start..=b.src.end).contains(&at);
        if !within(block) && !matches!(block.kind, Kind::Code { closed: false, .. }) {
            return None;
        }
        while let Some(child) = block.children.iter().rfind(|c| within(c)) {
            block = child;
        }
        Some((top.start, block))
    }

    /// What is marked around a place or a piece of text, from the outermost in, by places in
    /// the document and without what is inside it.
    pub fn around(&self, text: &str, range: &Range<usize>) -> Vec<Inline> {
        // What is this long is no text that anyone marks.
        const MOST: usize = 30_000;
        let Some((base, block)) = self.leaf_at(range.start) else {
            return Vec::new();
        };
        let flow = match block.kind {
            _ if block.src.len() > MOST => return Vec::new(),
            Kind::Paragraph | Kind::Heading { .. } => Flow::new(text, base, &block.lines),
            Kind::Table { .. } => {
                let within = |r: &Range<usize>| r.start <= range.start && range.end <= r.end;
                let lines = block.lines.iter();
                let mut lines = lines.map(|l| base + l.src.start..base + l.src.end);
                let cell = lines.find(within).and_then(|line| {
                    let cells = cells(&text[line.clone()]).into_iter();
                    let mut cells = cells.map(|c| line.start + c.start..line.start + c.end);
                    cells.find(within)
                });
                match cell {
                    Some(cell) => Flow::cell(text, cell),
                    None => return Vec::new(),
                }
            }
            _ => return Vec::new(),
        };
        let mut out = Vec::new();
        let mut level = inlines(&flow, &self.refs);
        let around = |i: &Inline| {
            let marked = i.open > i.src.start;
            let inside = i.open <= range.start && range.end <= i.close;
            marked && (inside || i.src == *range && !range.is_empty())
        };
        while let Some(at) = level.iter().position(around) {
            let mut one = level.swap_remove(at);
            level = std::mem::take(&mut one.children);
            out.push(one);
        }
        out
    }

    /// The headings, in order.
    pub fn headings(&self, text: &str) -> Vec<Heading> {
        fn find(block: &Block, base: usize, text: &str, refs: &Refs, out: &mut Vec<Heading>) {
            if let Kind::Heading { level, underlined } = block.kind {
                let lines = &block.lines[..block.lines.len() - underlined as usize];
                let flow = Flow::new(text, base, lines);
                let mut words = String::new();
                crate::html::words(text, &inlines(&flow, refs), &mut words);
                out.push(Heading {
                    level,
                    at: base + lines[0].src.start,
                    text: words,
                });
            }
            block
                .children
                .iter()
                .for_each(|c| find(c, base, text, refs, out));
        }
        let mut out = Vec::new();
        for top in &self.tops {
            find(&top.block, top.start, text, &self.refs, &mut out);
        }
        out
    }

    /// The page as it can be read aloud: where each piece of it is, its level if it is a
    /// heading, and its words.
    pub fn spoken(&self, text: &str) -> Vec<(usize, Option<u8>, String)> {
        type Out = Vec<(usize, Option<u8>, String)>;
        fn words(block: &Block, lines: &[Line], base: usize, text: &str, refs: &Refs) -> String {
            let plain = matches!(block.kind, Kind::Code { .. } | Kind::Html);
            let flow = Flow::new(text, base, lines);
            if plain {
                return flow.text;
            }
            let mut words = String::new();
            crate::html::words(text, &inlines(&flow, refs), &mut words);
            words
        }
        fn piece(block: &Block, before: &str, base: usize, text: &str, refs: &Refs, out: &mut Out) {
            let mut before = before.to_owned();
            let mut heading = None;
            let mut lines = &block.lines[..];
            match &block.kind {
                Kind::FrontMatter | Kind::Definition => return,
                Kind::Heading { level, underlined } => {
                    heading = Some(*level);
                    lines = &lines[..lines.len() - *underlined as usize];
                }
                Kind::Item { mark, task } => {
                    let mark = &text[base + mark.start..base + mark.end];
                    before = match task {
                        Some((_, true)) => "Done: ".into(),
                        Some((_, false)) => "To do: ".into(),
                        None if mark.starts_with(['-', '*', '+']) => "• ".into(),
                        None => format!("{mark} "),
                    };
                }
                Kind::Quote => before = "Quote: ".into(),
                Kind::Code { info, closed } if info.is_some() => {
                    before = "Code: ".into();
                    let end = lines.len() - (*closed && lines.len() > 1) as usize;
                    lines = &lines[1.min(end)..end];
                }
                Kind::Table { .. } => {
                    let rows = lines.iter().enumerate().filter(|(i, _)| *i != 1);
                    for (_, line) in rows {
                        let row = &text[base + line.src.start..base + line.src.end];
                        let cells = row.trim().trim_matches('|').split('|').map(str::trim);
                        let row = cells.collect::<Vec<_>>().join(", ");
                        out.push((base + line.src.start, None, row));
                    }
                    return;
                }
                _ => {}
            }
            if !lines.is_empty() {
                let words = words(block, lines, base, text, refs);
                if !words.trim().is_empty() {
                    let at = base + lines[0].src.start;
                    out.push((at, heading, format!("{before}{}", words.trim_end())));
                }
            }
            for (i, child) in block.children.iter().enumerate() {
                // What a list or a quote says of itself is said with its first piece.
                let before = if i == 0 { &before[..] } else { "" };
                piece(child, before, base, text, refs, out);
            }
        }
        let mut out = Vec::new();
        for top in &self.tops {
            piece(&top.block, "", top.start, text, &self.refs, &mut out);
        }
        out
    }

    /// The addresses of the links and the pictures, wherever the text gives them.
    pub fn addresses(&self, text: &str) -> Vec<Address> {
        fn defined(block: &Block, base: usize, text: &str, out: &mut Vec<Address>) {
            if block.kind == Kind::Definition {
                let flow = Flow::new(text, base, &block.lines);
                let found = link_label(&flow.text).and_then(|label| {
                    let at = spaces(&flow.text, label + 1);
                    let (len, url) = destination(&flow.text[at..])?;
                    Some((flow.src(at)..flow.src(at) + len, url))
                });
                out.extend(found.map(|(src, url)| Address {
                    src,
                    url,
                    wiki: false,
                }));
            }
            let children = block.children.iter();
            children.for_each(|c| defined(c, base, text, out));
        }
        let mut out = Vec::new();
        for top in &self.tops {
            defined(&top.block, top.start, text, &mut out);
        }
        for Link { src, url, .. } in self.links(text) {
            let link = &text[src.clone()];
            let inner = link.strip_prefix('!').unwrap_or(link);
            let wiki = inner.starts_with("[[") && inner.ends_with("]]");
            let found = if wiki {
                let from = link.len() - inner.len() + 2;
                let end = inner.find(['|']).unwrap_or(inner.len() - 2);
                let raw = &link[from..link.len() - inner.len() + end];
                let from = from + raw.len() - raw.trim_start().len();
                Some((from, raw.trim().len()))
            } else if link.starts_with('<') {
                let tag = crate::markup::Tag::read(link).map_or(0, |tag| tag.len);
                let tag = &link[..tag];
                // As a value, and not in the words of another.
                let mut places = tag.match_indices(&*url).map(|(at, _)| at);
                let value = |at: &usize| tag[..*at].trim_end_matches(['"', '\'']).ends_with('=');
                places.find(value).map(|at| (at, url.len()))
            } else {
                let ends = link.rmatch_indices("](");
                ends.into_iter().find_map(|(at, _)| {
                    let (len, target) = link_target(&link[at + 2..])?;
                    let from = spaces(link, at + 2);
                    let whole = at + 2 + len == link.len() && target.url == url;
                    whole.then_some((from, destination(&link[from..])?.0))
                })
            };
            out.extend(found.filter(|f| f.1 > 0).map(|(at, len)| Address {
                src: src.start + at..src.start + at + len,
                url,
                wiki,
            }));
        }
        out
    }

    /// The links and the pictures, in order.
    pub fn links(&self, text: &str) -> Vec<Link> {
        /// What an HTML tag leads to or shows.
        fn shown<'t>(
            name: &str,
            get: &dyn Fn(&str) -> Option<&'t str>,
        ) -> Option<(String, String, bool)> {
            let owned = |name| get(name).map(str::to_owned);
            match name {
                "img" => Some((owned("src")?, owned("alt").unwrap_or_default(), true)),
                "a" => Some((owned("href")?, String::new(), false)),
                _ => None,
            }
        }
        fn tags(nodes: &[crate::markup::Node], flow: &Flow, out: &mut Vec<Link>) {
            for element in crate::markup::elements(nodes) {
                let found = shown(&element.name, &|n| element.get(n));
                out.extend(found.map(|(url, words, picture)| Link {
                    src: flow.src(element.src.start)..flow.src(element.src.end),
                    text: words,
                    url,
                    picture,
                }));
                tags(&element.children, flow, out);
            }
        }
        fn take(nodes: &[Inline], text: &str, out: &mut Vec<Link>) {
            for node in nodes {
                let (url, picture) = match &node.span {
                    Span::Link(target) => (&target.url, false),
                    Span::Image(target) => (&target.url, true),
                    Span::Auto(url) => (url, false),
                    Span::Wiki { target, embed } => (target, *embed),
                    Span::Html => {
                        let tag = crate::markup::Tag::read(&text[node.src.clone()]);
                        let found = tag.as_ref().and_then(|t| shown(&t.name, &|n| t.get(n)));
                        out.extend(found.map(|(url, words, picture)| Link {
                            src: node.src.clone(),
                            text: words,
                            url,
                            picture,
                        }));
                        continue;
                    }
                    _ => {
                        take(&node.children, text, out);
                        continue;
                    }
                };
                let mut words = String::new();
                crate::html::words(text, std::slice::from_ref(node), &mut words);
                out.push(Link {
                    src: node.src.clone(),
                    text: words,
                    url: url.clone(),
                    picture,
                });
                take(&node.children, text, out);
            }
        }
        fn find(block: &Block, base: usize, text: &str, refs: &Refs, out: &mut Vec<Link>) {
            match &block.kind {
                Kind::Paragraph | Kind::Heading { .. } => {
                    let flow = Flow::new(text, base, &block.lines);
                    take(&inlines(&flow, refs), text, out);
                }
                Kind::Html => {
                    let flow = Flow::new(text, base, &block.lines);
                    tags(&crate::markup::html(&flow.text), &flow, out);
                }
                Kind::Table { .. } => {
                    for (_, line) in block.lines.iter().enumerate().filter(|(i, _)| *i != 1) {
                        let from = base + line.src.start;
                        for cell in cells(&text[from..base + line.src.end]) {
                            let flow = Flow::cell(text, from + cell.start..from + cell.end);
                            take(&inlines(&flow, refs), text, out);
                        }
                    }
                }
                _ => {}
            }
            let children = block.children.iter();
            children.for_each(|c| find(c, base, text, refs, out));
        }
        let mut out = Vec::new();
        for top in &self.tops {
            find(&top.block, top.start, text, &self.refs, &mut out);
        }
        out
    }

    /// Where the heading is that a link after `#` means.
    pub fn heading(&self, text: &str, name: &str) -> Option<usize> {
        let (name, headings) = (anchor(name), self.headings(text));
        headings
            .iter()
            .find(|h| anchor(&h.text) == name)
            .map(|h| h.at)
    }

    /// The checkbox of the item at a place, and whether it is ticked.
    pub fn task_at(&self, at: usize) -> Option<(Range<usize>, bool)> {
        fn find(block: &Block, at: usize) -> Option<(Range<usize>, bool)> {
            if !(block.src.start..=block.src.end).contains(&at) {
                return None;
            }
            let inner = block.children.iter().find_map(|c| find(c, at));
            inner.or(match &block.kind {
                Kind::Item { task, .. } => task.clone(),
                _ => None,
            })
        }
        let top = self.tops.get(self.top_at(at))?;
        let (src, ticked) = find(&top.block, at.checked_sub(top.start)?)?;
        Some((top.start + src.start..top.start + src.end, ticked))
    }

    /// The footnote with a label, and where its top-level block starts.
    pub fn note(&self, text: &str, label: &str) -> Option<(usize, &Block)> {
        fn find<'a>(block: &'a Block, is: &dyn Fn(&Range<usize>) -> bool) -> Option<&'a Block> {
            match &block.kind {
                Kind::Footnote { label } if is(label) => Some(block),
                _ => block.children.iter().find_map(|c| find(c, is)),
            }
        }
        self.tops
            .iter()
            .filter(|t| !t.defines.is_empty())
            .find_map(|top| {
                let is = |l: &Range<usize>| {
                    fold(&text[top.start + l.start + 2..top.start + l.end - 1]) == label
                };
                Some((top.start, find(&top.block, &is)?))
            })
    }

    /// The top-level block a place is in, or the one before it.
    pub fn top_at(&self, offset: usize) -> usize {
        self.tops
            .partition_point(|t| t.start <= offset)
            .saturating_sub(1)
    }

    /// Catches up with an edit already made to `text`. Gives the stretch that was parsed
    /// again, as an edit of its own, and whether what links refer to has changed, which
    /// can change any block.
    pub fn update(&mut self, text: &str, edit: Edit) -> (Edit, bool) {
        // The block before may take in what this one no longer keeps.
        let mut first = self.top_at(edit.at).saturating_sub(1);
        while first > 0 && !self.tops[first].fresh {
            first -= 1;
        }
        // Front matter is only that if it ends, which can be a good way down.
        if text.starts_with("---") {
            let reach: usize = text.split_inclusive('\n').take(402).map(str::len).sum();
            if edit.at <= reach {
                first = 0;
            }
        }
        let from = match first {
            0 => 0,
            // With the space before it, which matters.
            _ => text[..self.tops[first].start]
                .rfind('\n')
                .map_or(0, |i| i + 1),
        };
        let end = edit.at + edit.new;
        let old = |new: usize| new - edit.new + edit.old;
        let mut resume = None;
        let tops = &self.tops[first..];
        let new = Parser::new(text, from).run(|start| {
            // Right after the edit it may be the edit that begins the line.
            if start <= end {
                return false;
            }
            let known = tops.binary_search_by_key(&old(start), |t| t.start).ok();
            resume = known.filter(|i| tops[*i].fresh).map(|i| first + i);
            resume.is_some()
        });
        let last = resume.unwrap_or(self.tops.len());
        for top in &mut self.tops[last..] {
            top.start = top.start - edit.old + edit.new;
        }
        let to = self.tops.get(last).map_or(text.len(), |t| t.start);
        let mut defines = new.iter().any(|t| !t.defines.is_empty());
        let count = new.len();
        let gone: Vec<Top> = self.tops.splice(first..last, new).collect();
        defines |= gone.iter().any(|t| !t.defines.is_empty());
        // What the block after the new ones comes after is new to it.
        let last = first + count;
        if last > 0 && last < self.tops.len() {
            let start = self.tops[last].start;
            self.tops[last].fresh = fresh(text, Some(&self.tops[last - 1]), start);
        }
        let mut moved = false;
        if defines {
            let refs = self.collect();
            moved = refs != *self.refs;
            if moved {
                self.refs = Rc::new(refs);
            }
        }
        let region = Edit {
            at: from,
            old: old(to) - from,
            new: to - from,
        };
        (region, moved)
    }
}

/// Where the text says what a link leads to, or a picture shows.
pub struct Address {
    /// Just the address, with the angle brackets it may stand in.
    pub src: Range<usize>,
    pub url: String,
    /// It is one like `[[this]]`.
    pub wiki: bool,
}

pub struct Link {
    pub src: Range<usize>,
    pub text: String,
    /// As the page follows it.
    pub url: String,
    pub picture: bool,
}

pub struct Heading {
    pub level: u8,
    /// Where its text starts.
    pub at: usize,
    pub text: String,
}

/// A heading's name in links to it.
pub fn anchor(heading: &str) -> String {
    let kept = |c: &char| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_');
    let name: String = heading.trim().chars().filter(kept).collect();
    name.to_lowercase().replace(' ', "-")
}

/// A label as it is compared: case and the space in it don't matter.
pub fn fold(label: &str) -> String {
    let words: Vec<&str> = label.split_whitespace().collect();
    words.join(" ").to_lowercase().replace('ß', "ss")
}

// ---- blocks

/// A place in a line, by column too, since a tab may be only partly used.
#[derive(Clone, Copy)]
struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
    end: usize,
    column: usize,
    /// Columns left of a tab already begun.
    pad: usize,
}

impl Cursor<'_> {
    /// Columns of space from here, and the place after them.
    fn indent(&self) -> (usize, usize) {
        let (mut at, mut column) = (self.at, self.column + self.pad);
        while at < self.end {
            match self.bytes[at] {
                b' ' => column += 1,
                b'\t' => column += 4 - column % 4,
                _ => break,
            }
            at += 1;
        }
        (column - self.column, at)
    }

    fn blank(&self) -> bool {
        self.indent().1 == self.end
    }

    fn skip_space(&mut self) {
        let (columns, at) = self.indent();
        (self.at, self.column, self.pad) = (at, self.column + columns, 0);
    }

    /// Takes up to `n` columns of space.
    fn take(&mut self, mut n: usize) {
        let part = self.pad.min(n);
        self.pad -= part;
        self.column += part;
        n -= part;
        while n > 0 && self.at < self.end {
            let width = match self.bytes[self.at] {
                b' ' => 1,
                b'\t' => 4 - self.column % 4,
                _ => return,
            };
            self.at += 1;
            let part = width.min(n);
            self.column += part;
            self.pad = width - part;
            n -= part;
        }
    }

    /// Takes bytes that aren't space.
    fn skip(&mut self, n: usize) {
        self.at += n;
        self.column += n;
    }

    fn line(&self) -> Line {
        Line {
            src: self.at..self.end,
            pad: self.pad,
        }
    }

    fn rest(&self) -> &[u8] {
        &self.bytes[self.at..self.end]
    }
}

/// How a block goes on from line to line, while it is open.
#[derive(Clone, PartialEq)]
enum How {
    Root,
    Quote,
    List,
    Item { indent: usize },
    Footnote,
    Paragraph,
    Fence { mark: u8, len: usize, indent: usize },
    Indented,
    Html { until: usize },
    Table,
    FrontMatter,
}

struct Open {
    block: Block,
    how: How,
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
    open: Vec<Open>,
    tops: Vec<Top>,
    /// The last line would have underlined a heading, but only definitions were over it.
    bare: bool,
}

/// Whether a block that starts here has nothing before it that runs on into it.
fn fresh(text: &str, before: Option<&Top>, start: usize) -> bool {
    before.is_none_or(|before| {
        let end = before.start + before.block.src.end;
        !matches!(before.block.kind, Kind::Definition | Kind::Paragraph)
            || text[end.min(start)..start].matches('\n').count() > 1
    })
}

fn block(kind: Kind, start: usize) -> Block {
    Block {
        kind,
        src: start..start,
        lines: Vec::new(),
        children: Vec::new(),
        blank_after: false,
        tones: Colored::default(),
    }
}

impl<'a> Parser<'a> {
    fn new(text: &'a str, at: usize) -> Self {
        Parser {
            text,
            at,
            open: vec![Open {
                block: block(Kind::Paragraph, at),
                how: How::Root,
            }],
            tops: Vec::new(),
            bare: false,
        }
    }

    /// Parses to the end, or until `stop` says that a new top-level block starts where
    /// one is known already.
    fn run(mut self, mut stop: impl FnMut(usize) -> bool) -> Vec<Top> {
        let bytes = self.text.as_bytes();
        while self.at < bytes.len() {
            let start = self.at;
            let newline = self.text[start..].find('\n').map(|i| start + i);
            let end = newline.unwrap_or(bytes.len());
            self.at = newline.map_or(bytes.len(), |i| i + 1);
            let end = end - (end > start && bytes[end - 1] == b'\r') as usize;
            let cursor = Cursor {
                bytes,
                at: start,
                end,
                column: 0,
                pad: 0,
            };
            let before = self.tops.len();
            let held = self.open.len() > 1;
            let top = self.open.get(1).map(|o| o.block.src.start);
            self.bare = false;
            self.line(cursor);
            let began = match self.open.get(1) {
                Some(open) => Some(open.block.src.start).filter(|s| Some(*s) != top || !held),
                None => (self.tops.len() > before).then(|| self.tops[self.tops.len() - 1].start),
            };
            if began == Some(start) && !self.bare && stop(start) {
                // What this line began is known already.
                self.open.truncate(1);
                while self.tops.last().is_some_and(|t| t.start >= start) {
                    self.tops.pop();
                }
                return self.tops;
            }
        }
        self.close(1);
        self.tops
    }

    fn tip(&mut self) -> &mut Open {
        self.open.last_mut().expect("the root is always open")
    }

    fn push(&mut self, kind: Kind, how: How, start: usize) {
        self.open.push(Open {
            block: block(kind, start),
            how,
        });
    }

    /// Closes what is open from `depth` down.
    fn close(&mut self, depth: usize) {
        while self.open.len() > depth {
            let Open { mut block, how } = self.open.pop().expect("there is one");
            match how {
                How::Paragraph => {
                    self.close_paragraph(block);
                    continue;
                }
                How::Indented => {
                    let blank = |l: &Line| self.text[l.src.clone()].trim().is_empty();
                    while block.lines.last().is_some_and(blank) {
                        block.lines.pop();
                    }
                }
                How::List => {
                    let loose = loose(&block);
                    if let Kind::List { tight, .. } = &mut block.kind {
                        *tight = !loose;
                    }
                }
                _ => {}
            }
            self.attach(block);
        }
    }

    /// Puts a finished block in the one it belongs to.
    fn attach(&mut self, mut block: Block) {
        let last = block.lines.last().map(|l| l.src.end);
        let last = last.max(block.children.last().map(|c| c.src.end));
        block.src.end = block.src.end.max(last.unwrap_or(0));
        if self.open.len() > 1 {
            let parent = &mut self.tip().block;
            parent.children.push(block);
            return;
        }
        let start = block.src.start;
        let mut defines = Vec::new();
        self.defines(&block, &mut defines);
        let fresh = fresh(self.text, self.tops.last(), start);
        block.shift(start);
        self.tops.push(Top {
            start,
            fresh,
            block: Rc::new(block),
            defines: Rc::new(defines),
        });
    }

    fn defines(&self, block: &Block, out: &mut Vec<(String, Target)>) {
        match &block.kind {
            Kind::Definition => {
                let flow = Flow::new(self.text, 0, &block.lines);
                if let Some((label, target, _)) = definition(&flow.text) {
                    out.push((fold(&label), target));
                }
            }
            Kind::Footnote { label } => {
                let label = &self.text[label.start + 1..label.end - 1];
                out.push((fold(label), Target::default()));
            }
            _ => {}
        }
        block.children.iter().for_each(|c| self.defines(c, out));
    }

    /// Takes the definitions off a paragraph's start. What is left, if anything, stays a
    /// paragraph.
    fn close_paragraph(&mut self, mut block: Block) {
        while self.text.as_bytes().get(block.src.start) == Some(&b'[') {
            let flow = Flow::new(self.text, 0, &block.lines);
            let Some((_, _, lines)) = definition(&flow.text) else {
                break;
            };
            let rest = block.lines.split_off(lines);
            let mut defines = Block {
                kind: Kind::Definition,
                blank_after: rest.is_empty() && block.blank_after,
                lines: std::mem::replace(&mut block.lines, rest),
                ..self::block(Kind::Definition, block.src.start)
            };
            defines.src.end = defines.lines[lines - 1].src.end;
            self.attach(defines);
            match block.lines.first() {
                None => return,
                Some(line) => {
                    let line = &self.text[line.src.clone()];
                    let first = &mut block.lines[0].src;
                    first.start += line.len() - line.trim_start().len();
                    block.src.start = first.start;
                }
            }
        }
        // A line of its own at the start of a list's item: its checkbox.
        let text = &self.text[block.lines[0].src.clone()];
        let ticked = match text.as_bytes() {
            [b'[', c @ (b' ' | b'x' | b'X'), b']', b' ' | b'\t', ..] => Some(*c != b' '),
            [b'[', c @ (b' ' | b'x' | b'X'), b']'] if block.lines.len() == 1 => Some(*c != b' '),
            _ => None,
        };
        let parent = &mut self.tip().block;
        if let Some(ticked) = ticked
            && parent.children.is_empty()
            && let Kind::Item { task, .. } = &mut parent.kind
        {
            let start = block.lines[0].src.start;
            *task = Some((start..start + 3, ticked));
            let after = text[3..].len() - text[3..].trim_start().len();
            block.lines[0].src.start += 3 + after;
        }
        self.attach(block);
    }

    fn line(&mut self, mut cursor: Cursor) {
        let start = cursor.at;
        if start == 0 && self.text[..cursor.end].trim_end() == "---" && self.front_matter() {
            self.push(Kind::FrontMatter, How::FrontMatter, 0);
            self.tip().block.lines.push(cursor.line());
            return;
        }

        // Which of the open blocks this line is still in.
        let mut depth = 1;
        while depth < self.open.len() {
            let blank = cursor.blank();
            let (indent, after) = cursor.indent();
            let open = &mut self.open[depth];
            let goes_on = match &open.how {
                How::Root | How::List => true,
                How::Quote => {
                    let goes_on = indent < 4 && after < cursor.end && cursor.bytes[after] == b'>';
                    if goes_on {
                        cursor.skip_space();
                        cursor.skip(1);
                        cursor.take(1);
                    }
                    goes_on
                }
                How::Item { indent: of } => {
                    let of = *of;
                    if indent >= of && !blank {
                        cursor.take(of);
                        true
                    } else if blank
                        && (!open.block.children.is_empty() || self.open.len() > depth + 1)
                    {
                        cursor.skip_space();
                        true
                    } else {
                        false
                    }
                }
                How::Footnote => {
                    if blank {
                        cursor.skip_space();
                    } else if indent >= 4 {
                        cursor.take(4);
                    }
                    blank || indent >= 4
                }
                How::Paragraph | How::Table => !blank,
                How::Fence {
                    mark,
                    len,
                    indent: of,
                } => {
                    let rest = &cursor.bytes[after..cursor.end];
                    let marks = rest.iter().take_while(|b| **b == *mark).count();
                    if indent < 4 && marks >= *len && rest[marks..].trim_ascii().is_empty() {
                        open.block.lines.push(cursor.line());
                        if let Kind::Code { closed, .. } = &mut open.block.kind {
                            *closed = true;
                        }
                        return self.close(depth);
                    }
                    cursor.take(*of);
                    true
                }
                How::Indented => {
                    if indent >= 4 || blank {
                        cursor.take(4);
                    }
                    indent >= 4 || blank
                }
                How::Html { until } => !(blank && *until >= 6),
                How::FrontMatter => {
                    open.block.lines.push(cursor.line());
                    if matches!(cursor.rest().trim_ascii_end(), b"---" | b"...") {
                        self.close(depth);
                    }
                    return;
                }
            };
            if !goes_on {
                break;
            }
            depth += 1;
        }
        let whole = depth == self.open.len();

        // What the line begins.
        let in_code =
            |how: &How| matches!(how, How::Fence { .. } | How::Indented | How::Html { .. });
        let mut inside = depth; // how many of the open blocks the line is in
        if !in_code(&self.open[inside - 1].how) {
            loop {
                let (indent, after) = cursor.indent();
                let blank = after == cursor.end;
                let first = cursor.bytes.get(after).copied().unwrap_or(0);
                let paragraph = matches!(self.open[inside - 1].how, How::Paragraph);
                let lazy = matches!(self.tip().how, How::Paragraph);
                if blank {
                    break;
                }
                if indent >= 4 {
                    if !lazy {
                        self.close_text(&mut inside);
                        cursor.take(4);
                        self.push(
                            Kind::Code {
                                info: None,
                                closed: true,
                            },
                            How::Indented,
                            start.max(cursor.at),
                        );
                        inside += 1;
                    }
                    break;
                }
                let rest = &cursor.bytes[after..cursor.end];
                if first == b'>' {
                    self.close_text(&mut inside);
                    cursor.skip_space();
                    self.push(Kind::Quote, How::Quote, cursor.at);
                    inside += 1;
                    cursor.skip(1);
                    self.tip().block.src.end = cursor.at;
                    cursor.take(1);
                    continue;
                }
                if first == b'#'
                    && let marks @ 1..=6 = rest.iter().take_while(|b| **b == b'#').count()
                    && matches!(rest.get(marks), None | Some(b' ' | b'\t'))
                {
                    self.close_text(&mut inside);
                    let mut text = after + marks..cursor.end;
                    while text.start < text.end && cursor.bytes[text.start].is_ascii_whitespace() {
                        text.start += 1;
                    }
                    let body = self.text[text.clone()].trim_end();
                    let bare = body.trim_end_matches('#');
                    let body = match bare.is_empty() || bare.ends_with([' ', '\t']) {
                        true => bare.trim_end(),
                        false => body,
                    };
                    let mut heading = block(
                        Kind::Heading {
                            level: marks as u8,
                            underlined: false,
                        },
                        after,
                    );
                    heading.lines.push(Line {
                        src: text.start..text.start + body.len(),
                        pad: 0,
                    });
                    heading.src.end = after + self.text[after..cursor.end].trim_end().len();
                    self.close(inside);
                    self.attach(heading);
                    return;
                }
                if (first == b'`' || first == b'~')
                    && let marks @ 3.. = rest.iter().take_while(|b| **b == first).count()
                    && (first == b'~' || !rest[marks..].contains(&b'`'))
                {
                    self.close_text(&mut inside);
                    let info = &self.text[after + marks..cursor.end];
                    let from = after + marks + info.len() - info.trim_start().len();
                    let info = from..from + info.trim().len();
                    let how = How::Fence {
                        mark: first,
                        len: marks,
                        indent,
                    };
                    self.push(
                        Kind::Code {
                            info: Some(info),
                            closed: false,
                        },
                        how,
                        after,
                    );
                    self.tip().block.lines.push(Line {
                        src: after..cursor.end,
                        pad: 0,
                    });
                    return;
                }
                if first == b'<'
                    && let Some(until) =
                        html_start(&self.text[after..cursor.end], paragraph || lazy)
                {
                    self.close_text(&mut inside);
                    self.push(Kind::Html, How::Html { until }, cursor.at);
                    inside += 1;
                    break;
                }
                if paragraph && inside == self.open.len() {
                    // An underline makes the paragraph a heading.
                    let marks = self.text[after..cursor.end].trim_end();
                    let level = match first {
                        b'=' if marks.bytes().all(|b| b == b'=') => 1,
                        b'-' if marks.bytes().all(|b| b == b'-') => 2,
                        _ => 0,
                    };
                    if level > 0 && self.underline(level, cursor.line()) {
                        return;
                    }
                    if let Some(aligns) = under_header(&self.text[after..cursor.end])
                        && self.table(aligns, cursor.line())
                    {
                        return;
                    }
                }
                if is_rule(rest) {
                    self.close_text(&mut inside);
                    self.close(inside);
                    let mut rule = block(Kind::Rule, after);
                    rule.src.end = after + self.text[after..cursor.end].trim_end().len();
                    self.attach(rule);
                    return;
                }
                if let Some((len, number, mark)) = list_mark(rest) {
                    let empty = rest[len..].trim_ascii().is_empty();
                    if !(paragraph && (empty || number.is_some_and(|n| n != 1))) {
                        self.close(inside);
                        if matches!(self.tip().how, How::Paragraph | How::Table) {
                            inside -= 1;
                            self.close(inside);
                        }
                        let same = matches!(&self.tip().block.kind,
                            Kind::List { mark: m, start, .. } if *m == mark && start.is_some() == number.is_some());
                        if !same {
                            self.close_text(&mut inside);
                            let list = Kind::List {
                                start: number,
                                mark,
                                tight: true,
                            };
                            self.push(list, How::List, after);
                            inside += 1;
                        }
                        cursor.skip_space();
                        cursor.skip(len);
                        let marked = cursor.at - len..cursor.at;
                        let (space, _) = cursor.indent();
                        let room = if empty || space > 4 { 1 } else { space };
                        cursor.take(room);
                        let item = Kind::Item {
                            mark: marked.clone(),
                            task: None,
                        };
                        self.push(
                            item,
                            How::Item {
                                indent: indent + len + room,
                            },
                            marked.start,
                        );
                        self.tip().block.src.end = marked.end;
                        inside += 1;
                        continue;
                    }
                }
                if first == b'['
                    && !paragraph
                    && let Some(len) = note_label(rest)
                {
                    self.close_text(&mut inside);
                    cursor.skip_space();
                    let label = cursor.at..cursor.at + len - 1;
                    self.push(Kind::Footnote { label }, How::Footnote, cursor.at);
                    inside += 1;
                    cursor.skip(len);
                    self.tip().block.src.end = cursor.at;
                    cursor.skip_space();
                    continue;
                }
                break;
            }
        }

        let blank = cursor.blank();
        // A paragraph goes on even in a line that leaves out the marks before it.
        if !whole && inside == depth && !blank && matches!(self.tip().how, How::Paragraph) {
            cursor.skip_space();
            self.tip().block.lines.push(cursor.line());
            return;
        }
        self.close(inside);
        if blank {
            let at = start;
            let tip = &mut self.tip().block;
            if let Some(last) = tip.children.last_mut() {
                last.blank_after = true;
            }
            let nothing_yet = matches!(tip.kind, Kind::Item { .. })
                && tip.children.is_empty()
                && tip.src.start >= at;
            let fenced = matches!(tip.kind, Kind::Code { info: Some(_), .. });
            let blank_after = !matches!(tip.kind, Kind::Quote) && !nothing_yet && !fenced;
            tip.blank_after = blank_after;
            let count = self.open.len();
            for open in &mut self.open[..count - 1] {
                open.block.blank_after = false;
            }
        } else {
            for open in &mut self.open {
                open.block.blank_after = false;
            }
        }
        match self.tip().how.clone() {
            How::Fence { .. } | How::Indented => self.tip().block.lines.push(cursor.line()),
            How::Html { until } => {
                self.tip().block.lines.push(cursor.line());
                if html_end(until, &self.text[cursor.at..cursor.end]) {
                    self.close(self.open.len() - 1);
                }
            }
            How::Paragraph | How::Table => {
                cursor.skip_space();
                self.tip().block.lines.push(cursor.line());
            }
            _ if blank => {
                // A list goes on past a blank line.
            }
            _ => {
                if matches!(self.tip().how, How::List) {
                    self.close(self.open.len() - 1);
                }
                cursor.skip_space();
                self.push(Kind::Paragraph, How::Paragraph, cursor.at);
                self.tip().block.lines.push(cursor.line());
            }
        }
    }

    /// Closes the paragraph or table that a new block interrupts, and the list that ends
    /// with anything but an item.
    fn close_text(&mut self, inside: &mut usize) {
        self.close(*inside);
        while matches!(self.tip().how, How::Paragraph | How::Table | How::List) {
            *inside -= 1;
            self.close(*inside);
        }
    }

    fn front_matter(&self) -> bool {
        let mut lines = self.text.lines().skip(1).take(400);
        let first = lines.next().unwrap_or("").trim();
        let ends = |l: &str| matches!(l.trim_end(), "---" | "...");
        !first.is_empty() && !ends(first) && lines.any(ends)
    }

    fn underline(&mut self, level: u8, line: Line) -> bool {
        // Definitions at its start aren't part of the heading.
        let Open { block, .. } = self.open.pop().expect("the paragraph is open");
        let depth = self.open.len();
        let before = self.tip().block.children.len();
        let tops = self.tops.len();
        self.close_paragraph(block);
        let last = match depth {
            1 => {
                self.tops.len() > tops
                    && self
                        .tops
                        .last()
                        .is_some_and(|t| t.block.kind == Kind::Paragraph)
            }
            _ => {
                let children = &self.tip().block.children;
                children.len() > before
                    && children.last().is_some_and(|c| c.kind == Kind::Paragraph)
            }
        };
        if !last {
            self.bare = true;
            self.push(Kind::Paragraph, How::Paragraph, line.src.start);
            self.tip().block.lines.push(line);
            return true;
        }
        let mut block = match depth {
            1 => {
                let top = self.tops.pop().expect("it was just put there");
                let mut block = Rc::unwrap_or_clone(top.block);
                block.unshift(top.start);
                block
            }
            _ => self
                .tip()
                .block
                .children
                .pop()
                .expect("it was just put there"),
        };
        block.kind = Kind::Heading {
            level,
            underlined: true,
        };
        block.src.end = line.src.start + self.text[line.src.clone()].trim_end().len();
        block.lines.push(line);
        self.attach(block);
        true
    }

    fn table(&mut self, aligns: Vec<Align>, line: Line) -> bool {
        let paragraph = &mut self.tip().block;
        let header = paragraph
            .lines
            .last()
            .expect("a paragraph has a line")
            .clone();
        let text = self.text;
        if cells(&text[header.src.clone()]).len() != aligns.len() {
            return false;
        }
        let paragraph = &mut self.tip().block;
        paragraph.lines.pop();
        if paragraph.lines.is_empty() {
            self.open.pop();
        } else {
            self.close(self.open.len() - 1);
        }
        self.push(Kind::Table { aligns }, How::Table, header.src.start);
        self.tip().block.lines.extend([header, line]);
        true
    }
}

impl Block {
    fn unshift(&mut self, by: usize) {
        // Shifting back is shifting by what wraps around.
        let to = |r: &mut Range<usize>| *r = r.start + by..r.end + by;
        to(&mut self.src);
        self.lines.iter_mut().for_each(|l| to(&mut l.src));
        self.children.iter_mut().for_each(|c| c.unshift(by));
    }
}

fn ends_blank(block: &Block) -> bool {
    block.blank_after
        || matches!(block.kind, Kind::List { .. } | Kind::Item { .. })
            && block.children.last().is_some_and(ends_blank)
}

fn loose(list: &Block) -> bool {
    let items = &list.children;
    items.iter().enumerate().any(|(i, item)| {
        let last = i + 1 == items.len();
        !last && ends_blank(item)
            || item
                .children
                .iter()
                .enumerate()
                .any(|(j, child)| (j + 1 < item.children.len() || !last) && ends_blank(child))
    })
}

fn is_rule(rest: &[u8]) -> bool {
    let mark = rest[0];
    matches!(mark, b'*' | b'-' | b'_')
        && rest.iter().all(|b| *b == mark || *b == b' ' || *b == b'\t')
        && rest.iter().filter(|b| **b == mark).count() >= 3
}

/// A bullet or a number: its length, the number, and the mark that makes lists differ.
pub fn list_mark(rest: &[u8]) -> Option<(usize, Option<u64>, u8)> {
    let after = |len: usize| matches!(rest.get(len), None | Some(b' ' | b'\t'));
    match rest.first()? {
        mark @ (b'-' | b'+' | b'*') if after(1) => Some((1, None, *mark)),
        b'0'..=b'9' => {
            let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
            let mark = *rest.get(digits)?;
            let number = std::str::from_utf8(&rest[..digits]).ok()?.parse().ok()?;
            (digits <= 9 && matches!(mark, b'.' | b')') && after(digits + 1)).then_some((
                digits + 1,
                Some(number),
                mark,
            ))
        }
        _ => None,
    }
}

/// The marks that a line starts with.
pub struct Marks {
    /// Where the line's text starts, and the last of the marks before it.
    pub text: usize,
    pub last: usize,
    /// What a line that goes on in the same block starts with.
    pub goes_on: String,
    /// What the next item starts with, if the line starts one.
    pub next: Option<String>,
}

pub fn marks(line: &str) -> Marks {
    let bytes = line.as_bytes();
    let mut marks = Marks {
        text: 0,
        last: 0,
        goes_on: String::new(),
        next: None,
    };
    loop {
        let from = marks.text;
        let space = bytes[from..]
            .iter()
            .take_while(|b| matches!(b, b' ' | b'\t'))
            .count();
        let at = from + space;
        let rest = &bytes[at..];
        if rest.first() == Some(&b'>') {
            marks.goes_on.push_str(&line[from..=at]);
            marks.goes_on.push(' ');
            marks.text = at + 1 + rest[1..].starts_with(b" ") as usize;
            (marks.last, marks.next) = (at, None);
            continue;
        }
        let item = list_mark(rest).filter(|_| !rest.is_empty() && !is_rule(rest));
        let Some((len, number, sign)) = item else {
            // Space alone goes on too, as in an item's second paragraph.
            if marks.next.is_none() {
                marks.goes_on.push_str(&line[from..at]);
                marks.text = at;
            }
            return marks;
        };
        let after = bytes[at + len..]
            .iter()
            .take_while(|b| **b == b' ')
            .count()
            .clamp(0, 4);
        let mut next = marks.goes_on.clone() + &line[from..at];
        match number {
            Some(n) => next.push_str(&format!("{}{}", n + 1, sign as char)),
            None => next.push(sign as char),
        }
        next.push_str(&" ".repeat(after.max(1)));
        marks.goes_on.push_str(&line[from..at]);
        marks.goes_on.push_str(&" ".repeat(len + after.max(1)));
        marks.last = at;
        marks.text = at + len + after;
        let tick = bytes.get(marks.text..marks.text + 3);
        if matches!(tick, Some([b'[', b' ' | b'x' | b'X', b']'])) {
            next.push_str("[ ] ");
            marks.text += 3 + bytes[marks.text + 3..].starts_with(b" ") as usize;
        }
        marks.next = Some(next);
    }
}

/// `[^label]:`, and how long it is.
fn note_label(rest: &[u8]) -> Option<usize> {
    let end = rest.iter().position(|b| *b == b']')?;
    let label = rest.get(2..end)?;
    (rest[1] == b'^'
        && !label.is_empty()
        && !label.iter().any(|b| b.is_ascii_whitespace() || *b == b'[')
        && rest.get(end + 1) == Some(&b':'))
    .then_some(end + 2)
}

/// The columns' sides, if this is the line under a table's header.
fn under_header(line: &str) -> Option<Vec<Align>> {
    if !line.contains(['|', ':']) && !line.contains('-')
        || line.contains(|c: char| !matches!(c, '|' | '-' | ':' | ' ' | '\t'))
    {
        return None;
    }
    let aligns: Option<Vec<Align>> = cells(line)
        .iter()
        .map(|cell| {
            let cell = line[cell.clone()].trim();
            let dashes = cell.trim_start_matches(':').trim_end_matches(':');
            if dashes.is_empty() || dashes.contains(|c| c != '-') || cell.len() - dashes.len() > 2 {
                return None;
            }
            Some(match (cell.starts_with(':'), cell.ends_with(':')) {
                (true, true) => Align::Center,
                (true, false) => Align::Left,
                (false, true) => Align::Right,
                (false, false) => Align::None,
            })
        })
        .collect();
    aligns.filter(|a| !a.is_empty() && (a.len() > 1 || line.contains('|')))
}

/// Where the text of each cell of a row is.
pub fn cells(line: &str) -> Vec<Range<usize>> {
    let mut cells = Vec::new();
    let whole = line.trim_end();
    let mut from = whole.len() - whole.trim_start().len();
    if whole[from..].starts_with('|') {
        from += 1;
    }
    let mut add = |range: Range<usize>| {
        let text = &line[range.clone()];
        // In one with nothing in it, there is a space before the cursor.
        let start = match text.trim_start() {
            "" => range.start + text.len().min(1),
            rest => range.start + text.len() - rest.len(),
        };
        cells.push(start..start + text.trim().len());
    };
    let mut escaped = false;
    for (i, b) in whole.bytes().enumerate().skip(from) {
        match b {
            b'|' if !escaped => {
                add(from..i);
                from = i + 1;
            }
            _ => {}
        }
        escaped = b == b'\\' && !escaped;
    }
    if from < whole.len() {
        add(from..whole.len());
    }
    cells
}

const HTML_BLOCKS: &[&str] = &[
    "address",
    "article",
    "aside",
    "base",
    "basefont",
    "blockquote",
    "body",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hr",
    "html",
    "iframe",
    "legend",
    "li",
    "link",
    "main",
    "menu",
    "menuitem",
    "nav",
    "noframes",
    "ol",
    "optgroup",
    "option",
    "p",
    "param",
    "search",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
];

/// Which of the spec's seven kinds of HTML block a line starts, if any.
fn html_start(line: &str, interrupts: bool) -> Option<usize> {
    let lower = line.to_ascii_lowercase();
    let after = |name: &str| {
        lower[1..]
            .strip_prefix(name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t', '>']))
    };
    if ["script", "pre", "style", "textarea"]
        .iter()
        .any(|n| after(n))
    {
        return Some(1);
    }
    if lower.starts_with("<!--") {
        return Some(2);
    }
    if lower.starts_with("<?") {
        return Some(3);
    }
    if lower.starts_with("<![cdata[") {
        return Some(5);
    }
    if lower
        .strip_prefix("<!")
        .is_some_and(|r| r.starts_with(|c: char| c.is_ascii_alphabetic()))
    {
        return Some(4);
    }
    let name = lower[1..].trim_start_matches('/');
    if lower.len() - 1 - name.len() <= 1 {
        let len = name
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(name.len());
        let rest = &name[len..];
        if HTML_BLOCKS.contains(&&name[..len])
            && (rest.is_empty() || rest.starts_with([' ', '\t', '>']) || rest.starts_with("/>"))
        {
            return Some(6);
        }
    }
    let tag = html_tag(line)?;
    (!interrupts && matches!(tag.1, Tag::Open | Tag::Close) && line[tag.0..].trim().is_empty())
        .then_some(7)
}

fn html_end(until: usize, line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    match until {
        1 => ["</script>", "</pre>", "</style>", "</textarea>"]
            .iter()
            .any(|t| lower.contains(t)),
        2 => line.contains("-->"),
        3 => line.contains("?>"),
        4 => line.contains('>'),
        5 => line.contains("]]>"),
        _ => false,
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Tag {
    Open,
    Close,
    Other,
}

/// A tag, comment or the like at the start of `s`, and its length.
fn html_tag(s: &str) -> Option<(usize, Tag)> {
    let b = s.as_bytes();
    let name = |mut i: usize| {
        let start = i;
        while i < b.len() && (b[i].is_ascii_alphanumeric() || i > start && b[i] == b'-') {
            i += 1;
        }
        (i > start && b[start].is_ascii_alphabetic()).then_some(i)
    };
    let space = |mut i: usize| {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        i
    };
    let until = |from: usize, end: &str| {
        s.get(from..)?
            .find(end)
            .map(|i| (from + i + end.len(), Tag::Other))
    };
    match b.get(1)? {
        b'!' if s.starts_with("<!-->") => Some((5, Tag::Other)),
        b'!' if s.starts_with("<!--->") => Some((6, Tag::Other)),
        b'!' if s.starts_with("<!--") => until(4, "-->"),
        b'!' if s.starts_with("<![CDATA[") => until(9, "]]>"),
        b'!' if b.get(2)?.is_ascii_alphabetic() => until(2, ">"),
        b'?' => until(2, "?>"),
        b'/' => {
            let i = space(name(2)?);
            (b.get(i) == Some(&b'>')).then_some((i + 1, Tag::Close))
        }
        _ => {
            let mut i = name(1)?;
            loop {
                let next = space(i);
                match b.get(next)? {
                    b'>' => return Some((next + 1, Tag::Open)),
                    b'/' => {
                        return (b.get(next + 1) == Some(&b'>')).then_some((next + 2, Tag::Open));
                    }
                    _ if next == i => return None,
                    c if c.is_ascii_alphabetic() || matches!(c, b'_' | b':') => {}
                    _ => return None,
                }
                i = next;
                while i < b.len()
                    && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'.' | b':' | b'-'))
                {
                    i += 1;
                }
                let equals = space(i);
                if b.get(equals) == Some(&b'=') {
                    i = space(equals + 1);
                    match b.get(i)? {
                        q @ (b'"' | b'\'') => i += 2 + b[i + 1..].iter().position(|c| c == q)?,
                        _ => {
                            let from = i;
                            while i < b.len()
                                && !b[i].is_ascii_whitespace()
                                && !matches!(b[i], b'"' | b'\'' | b'=' | b'<' | b'>' | b'`')
                            {
                                i += 1;
                            }
                            if i == from {
                                return None;
                            }
                        }
                    }
                }
            }
        }
    }
}

// ---- inside a block

/// The text of some lines in one piece, and where each part of it came from.
pub struct Flow {
    pub text: String,
    from: Vec<(usize, usize)>,
}

impl Flow {
    /// `base` is where the lines' top-level block starts in `text`.
    pub fn new(text: &str, base: usize, lines: &[Line]) -> Flow {
        let mut flow = Flow {
            text: String::new(),
            from: Vec::new(),
        };
        for (i, line) in lines.iter().enumerate() {
            let src = base + line.src.start..base + line.src.end;
            let mut part = &text[src.clone()];
            if i + 1 == lines.len() {
                part = part.trim_end_matches([' ', '\t']);
            }
            flow.from.push((flow.text.len(), src.start));
            flow.text.push_str(part);
            if i + 1 < lines.len() {
                flow.from.push((flow.text.len(), src.end));
                flow.text.push('\n');
            }
        }
        flow
    }

    /// One cell of a table. A bar in it has a backslash before it, even in code.
    pub fn cell(text: &str, src: Range<usize>) -> Flow {
        let mut flow = Flow {
            text: String::new(),
            from: Vec::new(),
        };
        let mut from = src.start;
        for (i, _) in text[src.clone()].match_indices("\\|") {
            flow.from.push((flow.text.len(), from));
            flow.text.push_str(&text[from..src.start + i]);
            from = src.start + i + 1;
        }
        flow.from.push((flow.text.len(), from));
        flow.text.push_str(&text[from..src.end]);
        flow
    }

    pub fn src(&self, at: usize) -> usize {
        let i = self.from.partition_point(|(t, _)| *t <= at).max(1) - 1;
        self.from.get(i).map_or(0, |(t, s)| s + at - t)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Span {
    /// Shown as it is.
    Text,
    /// Shown as something else: an escaped letter, or a letter by name.
    Instead(String),
    /// A line's end in the source, which shows as a space, or as a new line when `hard`.
    Break {
        hard: bool,
    },
    Code,
    Emphasis,
    Strong,
    Strike,
    Link(Target),
    Image(Target),
    /// A bare address or one in angle brackets.
    Auto(String),
    Html,
    Note(String),
    /// `[[target]]` and `[[target|text]]`; as an embed with `!` before it.
    Wiki {
        target: String,
        embed: bool,
    },
    Math {
        display: bool,
    },
}

/// A piece of text with a meaning. `open` and `close` are the marks around it, which
/// aren't shown; they are empty where it has none.
#[derive(Clone, Debug, PartialEq)]
pub struct Inline {
    pub span: Span,
    pub src: Range<usize>,
    pub open: usize,
    pub close: usize,
    pub children: Vec<Inline>,
}

struct Delimiter {
    /// Which node it is.
    node: usize,
    mark: u8,
    count: usize,
    whole: usize,
    opens: bool,
    closes: bool,
}

struct Bracket {
    node: usize,
    /// Just after it.
    at: usize,
    image: bool,
    active: bool,
    delimiters: usize,
}

struct Inlines<'a> {
    text: &'a str,
    refs: &'a Refs,
    at: usize,
    nodes: Vec<Inline>,
    delimiters: Vec<Delimiter>,
    brackets: Vec<Bracket>,
    /// No run of this many backticks closes anything after here.
    no_ticks: HashMap<usize, usize>,
}

fn node(span: Span, src: Range<usize>, marks: usize, children: Vec<Inline>) -> Inline {
    Inline {
        span,
        open: src.start + marks,
        close: src.end - marks,
        src,
        children,
    }
}

/// Text over some lines, in pieces.
fn pieces(text: &str, range: Range<usize>) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut from = range.start;
    for (i, _) in text[range.clone()].match_indices('\n') {
        let at = range.start + i;
        if from < at {
            out.push(node(Span::Text, from..at, 0, Vec::new()));
        }
        out.push(node(Span::Break { hard: false }, at..at + 1, 0, Vec::new()));
        from = at + 1;
    }
    if from < range.end {
        out.push(node(Span::Text, from..range.end, 0, Vec::new()));
    }
    out
}

/// The inlines of a text, by places in the document.
pub fn inlines(flow: &Flow, refs: &Refs) -> Vec<Inline> {
    let mut nodes = parse_inlines(&flow.text, refs);
    fn place(nodes: &mut Vec<Inline>, flow: &Flow) {
        // Text can't run over what the flow leaves out.
        let mut i = 0;
        while i < nodes.len() {
            let src = nodes[i].src.clone();
            let next = flow.from.partition_point(|(t, _)| *t <= src.start);
            if nodes[i].span == Span::Text
                && let Some((at, _)) = flow.from.get(next)
                && *at < src.end
            {
                nodes[i] = node(Span::Text, src.start..*at, 0, Vec::new());
                nodes.insert(i + 1, node(Span::Text, *at..src.end, 0, Vec::new()));
            }
            i += 1;
        }
        for node in nodes {
            node.src = flow.src(node.src.start)..match node.src.end {
                0 => flow.src(0),
                end => flow.src(end - 1) + 1,
            };
            node.open = flow.src(node.open).min(node.src.end);
            node.close = match node.close {
                0 => flow.src(0),
                close => flow.src(close - 1) + 1,
            };
            place(&mut node.children, flow);
        }
    }
    place(&mut nodes, flow);
    nodes
}

fn parse_inlines(text: &str, refs: &Refs) -> Vec<Inline> {
    let mut parser = Inlines {
        text,
        refs,
        at: 0,
        nodes: Vec::new(),
        delimiters: Vec::new(),
        brackets: Vec::new(),
        no_ticks: HashMap::new(),
    };
    parser.run();
    parser.emphasis(0);
    let nodes = std::mem::take(&mut parser.nodes);
    tidy(nodes, text, false)
}

/// Joins text that ended up in pieces, and finds email addresses in it.
fn tidy(nodes: Vec<Inline>, text: &str, linked: bool) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::with_capacity(nodes.len());
    for mut n in nodes {
        // A bare address in a link's text is only text.
        if linked && matches!(n.span, Span::Auto(_)) && n.open == n.src.start {
            n = node(Span::Text, n.src, 0, Vec::new());
        }
        if n.src.is_empty() && n.span == Span::Text {
            continue;
        }
        let inside = linked || matches!(n.span, Span::Link(_));
        if !matches!(n.span, Span::Code | Span::Html | Span::Math { .. }) {
            n.children = tidy(std::mem::take(&mut n.children), text, inside);
        }
        match out.last_mut() {
            Some(last)
                if last.span == Span::Text
                    && n.span == Span::Text
                    && last.src.end == n.src.start =>
            {
                last.src.end = n.src.end;
                last.close = n.src.end;
            }
            _ => out.push(n),
        }
    }
    if linked
        || !out
            .iter()
            .any(|n| n.span == Span::Text && text[n.src.clone()].contains('@'))
    {
        return out;
    }
    let mut found = Vec::new();
    for n in out {
        if n.span != Span::Text {
            found.push(n);
            continue;
        }
        let mut from = n.src.start;
        while let Some(at) = text[from..n.src.end].find('@').map(|i| from + i) {
            let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+');
            let start = from + text[from..at].trim_end_matches(ok).len();
            let host = &text[at + 1..n.src.end];
            let len = host
                .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')))
                .unwrap_or(host.len());
            let cut = host[..len].trim_end_matches('.');
            if start < at
                && cut.contains('.')
                && !cut.starts_with('.')
                && !cut.ends_with(['-', '_'])
            {
                let end = at + 1 + cut.len();
                if from < start {
                    found.push(node(Span::Text, from..start, 0, Vec::new()));
                }
                found.push(node(
                    Span::Auto(format!("mailto:{}", &text[start..end])),
                    start..end,
                    0,
                    Vec::new(),
                ));
                from = end;
            } else {
                found.push(node(Span::Text, from..at + 1, 0, Vec::new()));
                from = at + 1;
            }
        }
        if from < n.src.end {
            found.push(node(Span::Text, from..n.src.end, 0, Vec::new()));
        }
    }
    // The pieces around what was not an address.
    let mut out: Vec<Inline> = Vec::with_capacity(found.len());
    for n in found {
        match out.last_mut() {
            Some(last)
                if last.span == Span::Text
                    && n.span == Span::Text
                    && last.src.end == n.src.start =>
            {
                last.src.end = n.src.end;
                last.close = n.src.end;
            }
            _ => out.push(n),
        }
    }
    out
}

fn is_mark(c: char) -> bool {
    match c.is_ascii() {
        true => c.is_ascii_punctuation(),
        false => !c.is_alphanumeric() && !c.is_whitespace() && !c.is_control(),
    }
}

impl Inlines<'_> {
    fn add(&mut self, span: Span, src: Range<usize>, marks: usize, children: Vec<Inline>) {
        self.nodes.push(node(span, src, marks, children));
    }

    fn run(&mut self) {
        let bytes = self.text.as_bytes();
        let mut plain = 0;
        while self.at < bytes.len() {
            let start = self.at;
            let special = match bytes[start] {
                b'\n' | b'\\' | b'`' | b'*' | b'_' | b'~' | b'[' | b']' | b'<' | b'&' | b'$' => {
                    true
                }
                b'!' => bytes.get(start + 1) == Some(&b'['),
                b':' => crate::emoji::at_start(&self.text[start..]).is_some(),
                b'h' | b'w' | b'f' | b'H' | b'W' | b'F' => {
                    address_start(self.text, start).is_some()
                }
                _ => false,
            };
            if !special {
                self.at += 1;
                continue;
            }
            if plain < start {
                self.add(Span::Text, plain..start, 0, Vec::new());
            }
            plain = start;
            match self.special(bytes[start]) {
                true => plain = self.at,
                false => self.at = start + 1,
            }
        }
        if plain < bytes.len() {
            self.add(Span::Text, plain..bytes.len(), 0, Vec::new());
        }
    }

    /// Takes what a special letter begins. False if it is only itself.
    fn special(&mut self, mark: u8) -> bool {
        let (text, start) = (self.text, self.at);
        let bytes = text.as_bytes();
        match mark {
            b'\n' => {
                let mut from = start;
                let mut spaces = 0;
                if let Some(last) = self.nodes.last_mut()
                    && last.span == Span::Text
                    && last.src.end == start
                {
                    let kept = text[last.src.clone()].trim_end_matches([' ', '\t']).len();
                    from = last.src.start + kept;
                    spaces = text[from..start]
                        .bytes()
                        .rev()
                        .take_while(|b| *b == b' ')
                        .count();
                    (last.src.end, last.close) = (from, from);
                }
                self.at = start + 1;
                self.add(
                    Span::Break { hard: spaces >= 2 },
                    from..self.at,
                    0,
                    Vec::new(),
                );
                true
            }
            b'\\' => match bytes.get(start + 1) {
                Some(b'\n') => {
                    self.at = start + 2;
                    self.add(Span::Break { hard: true }, start..self.at, 0, Vec::new());
                    true
                }
                Some(c) if c.is_ascii_punctuation() => {
                    self.at = start + 2;
                    self.add(
                        Span::Instead((*c as char).into()),
                        start..self.at,
                        0,
                        Vec::new(),
                    );
                    true
                }
                _ => false,
            },
            b'`' => self.code(),
            b'$' => self.math(),
            b'*' | b'_' | b'~' => {
                let count = bytes[start..].iter().take_while(|b| **b == mark).count();
                self.at = start + count;
                let before = text[..start].chars().next_back().unwrap_or(' ');
                let after = text[self.at..].chars().next().unwrap_or(' ');
                let left = !after.is_whitespace()
                    && (!is_mark(after) || before.is_whitespace() || is_mark(before));
                let right = !before.is_whitespace()
                    && (!is_mark(before) || after.is_whitespace() || is_mark(after));
                let (opens, closes) = match mark {
                    b'_' => (
                        left && (!right || is_mark(before)),
                        right && (!left || is_mark(after)),
                    ),
                    b'~' => (left && count <= 2, right && count <= 2),
                    _ => (left, right),
                };
                self.delimiters.push(Delimiter {
                    node: self.nodes.len(),
                    mark,
                    count,
                    whole: count,
                    opens,
                    closes,
                });
                self.add(Span::Text, start..self.at, 0, Vec::new());
                true
            }
            b'[' => self.open_bracket(false),
            b'!' => self.open_bracket(true),
            b']' => self.close_bracket(),
            b'<' => {
                if let Some((len, url)) = angle_address(&text[start..]) {
                    self.at = start + len;
                    let shown = pieces(text, start + 1..self.at - 1);
                    self.add(Span::Auto(url), start..self.at, 1, shown);
                    return true;
                }
                let Some((len, _)) = html_tag(&text[start..]) else {
                    return false;
                };
                self.at = start + len;
                let shown = pieces(text, start..self.at);
                self.add(Span::Html, start..self.at, 0, shown);
                true
            }
            b'&' => {
                let Some((len, shown)) = entity(&text[start..]) else {
                    return false;
                };
                self.at = start + len;
                self.add(Span::Instead(shown), start..self.at, 0, Vec::new());
                true
            }
            b':' => {
                let Some((len, sign)) = crate::emoji::at_start(&text[start..]) else {
                    return false;
                };
                self.at = start + len;
                self.add(Span::Instead(sign.into()), start..self.at, 0, Vec::new());
                true
            }
            _ => {
                let Some(mut len) = address_start(text, start) else {
                    return false;
                };
                if !self.brackets.is_empty() {
                    len = text[start..start + len].find(']').unwrap_or(len);
                }
                let shown = &text[start..start + len];
                let url = match shown.as_bytes()[0] | 0x20 {
                    b'w' => format!("http://{shown}"),
                    _ => shown.to_owned(),
                };
                self.at = start + len;
                self.add(Span::Auto(url), start..self.at, 0, Vec::new());
                true
            }
        }
    }

    fn code(&mut self) -> bool {
        let bytes = self.text.as_bytes();
        let start = self.at;
        let ticks = |at: usize| bytes[at..].iter().take_while(|b| **b == b'`').count();
        let count = ticks(start);
        let open = start + count;
        let mut at = open;
        if self.no_ticks.get(&count).is_none_or(|from| *from > start) {
            while let Some(i) = bytes[at..].iter().position(|b| *b == b'`') {
                at += i;
                let found = ticks(at);
                if found != count {
                    at += found;
                    continue;
                }
                let (mut from, mut to) = (open, at);
                let space = |b: u8| b == b' ' || b == b'\n';
                if space(bytes[from])
                    && space(bytes[to - 1])
                    && !bytes[from..to].iter().all(|b| space(*b))
                {
                    from += 1;
                    to -= 1;
                }
                self.at = at + count;
                self.nodes.push(Inline {
                    span: Span::Code,
                    src: start..self.at,
                    open: from,
                    close: to,
                    children: pieces(self.text, from..to),
                });
                return true;
            }
            self.no_ticks.insert(count, start);
        }
        self.at = open;
        self.add(Span::Text, start..open, 0, Vec::new());
        true
    }

    fn math(&mut self) -> bool {
        let bytes = self.text.as_bytes();
        let start = self.at;
        let count = if bytes.get(start + 1) == Some(&b'$') {
            2
        } else {
            1
        };
        let open = start + count;
        let space = |at: usize| bytes.get(at).is_none_or(|b| b.is_ascii_whitespace());
        if count == 1 && space(open) {
            return false;
        }
        let mut at = open;
        while at < bytes.len() {
            match bytes[at] {
                b'\\' => at += 1,
                b'$' if count == 2 && at > open && bytes.get(at + 1) == Some(&b'$') => break,
                // Two prices in a sentence aren't a formula.
                b'$' if count == 1 => {
                    if space(at - 1) || bytes.get(at + 1).is_some_and(u8::is_ascii_digit) {
                        return false;
                    }
                    break;
                }
                _ => {}
            }
            at += 1;
        }
        if at >= bytes.len() {
            return false;
        }
        self.at = at + count;
        let shown = pieces(self.text, open..at);
        self.add(
            Span::Math {
                display: count == 2,
            },
            start..self.at,
            count,
            shown,
        );
        true
    }

    fn open_bracket(&mut self, image: bool) -> bool {
        let start = self.at;
        let open = start + image as usize;
        let rest = &self.text[open..];
        if let Some(inner) = rest.strip_prefix("[[")
            && let Some(len) = inner.find(['[', ']', '\n'])
            && len > 0
            && inner[len..].starts_with("]]")
            && self.refs.link(&inner[..len]).is_none()
        {
            let bar = inner[..len].find('|');
            let target = inner[..bar.unwrap_or(len)].trim().to_owned();
            if !target.is_empty() {
                let from = open + 2 + bar.map_or(0, |bar| bar + 1);
                self.at = open + len + 4;
                self.nodes.push(Inline {
                    span: Span::Wiki {
                        target,
                        embed: image,
                    },
                    src: start..self.at,
                    open: from,
                    close: self.at - 2,
                    children: pieces(self.text, from..self.at - 2),
                });
                return true;
            }
        }
        if !image
            && let Some(label) = rest.strip_prefix("[^")
            && let Some(len) = label.find(']')
            && self.refs.has_note(&label[..len])
        {
            self.at = open + len + 3;
            self.nodes.push(Inline {
                span: Span::Note(fold(&label[..len])),
                src: start..self.at,
                open: open + 2,
                close: self.at - 1,
                children: Vec::new(),
            });
            return true;
        }
        self.at = open + 1;
        self.brackets.push(Bracket {
            node: self.nodes.len(),
            at: self.at,
            image,
            active: true,
            delimiters: self.delimiters.len(),
        });
        self.add(Span::Text, start..self.at, 0, Vec::new());
        true
    }

    fn close_bracket(&mut self) -> bool {
        let Some(bracket) = self.brackets.pop() else {
            return false;
        };
        let close = self.at;
        let Some((end, target)) = bracket.active.then(|| self.target(&bracket)).flatten() else {
            return false;
        };
        self.emphasis(bracket.delimiters);
        let children = self.nodes.split_off(bracket.node + 1);
        let opener = self.nodes.pop().expect("the bracket is a node");
        self.at = end;
        self.nodes.push(Inline {
            span: match bracket.image {
                true => Span::Image(target),
                false => Span::Link(target),
            },
            src: opener.src.start..end,
            open: bracket.at,
            close,
            children,
        });
        if !bracket.image {
            // A link can't be in another.
            for outer in self.brackets.iter_mut().filter(|b| !b.image) {
                outer.active = false;
            }
        }
        true
    }

    /// What the bracket that closes here points to, and where that ends.
    fn target(&self, bracket: &Bracket) -> Option<(usize, Target)> {
        let after = self.at + 1;
        let rest = &self.text[after..];
        if rest.starts_with('(')
            && let Some((len, target)) = link_target(&rest[1..])
        {
            return Some((after + 1 + len, target));
        }
        let shown = &self.text[bracket.at..self.at];
        let (label, len) = match rest.starts_with('[').then(|| link_label(rest)).flatten() {
            Some(len) if len > 2 => (&rest[1..len - 1], len),
            Some(len) => (shown, len),
            None if rest.starts_with("[]") => (shown, 2),
            None => (shown, 0),
        };
        Some((after + len, self.refs.link(label)?.clone()))
    }

    /// Pairs the marks for emphasis from `bottom` up.
    fn emphasis(&mut self, bottom: usize) {
        // No opener for this kind of closer is before here.
        let mut floors: HashMap<(u8, usize, bool), usize> = HashMap::new();
        let mut c = bottom;
        while c < self.delimiters.len() {
            let closer = &self.delimiters[c];
            if !closer.closes {
                c += 1;
                continue;
            }
            let (mark, whole, opens) = (closer.mark, closer.whole, closer.opens);
            let key = (mark, if mark == b'~' { whole } else { whole % 3 }, opens);
            let floor = floors.get(&key).copied().unwrap_or(bottom);
            let opener = (floor..c).rev().find(|o| {
                let o = &self.delimiters[*o];
                o.mark == mark
                    && o.opens
                    && match mark {
                        b'~' => o.whole == whole,
                        _ => {
                            !(o.closes || opens)
                                || !(o.whole + whole).is_multiple_of(3)
                                || o.whole.is_multiple_of(3) && whole.is_multiple_of(3)
                        }
                    }
            });
            let Some(o) = opener else {
                floors.insert(key, c);
                match opens {
                    true => c += 1,
                    false => drop(self.delimiters.remove(c)),
                }
                continue;
            };
            let count = match mark {
                b'~' => whole,
                _ => self.delimiters[o]
                    .count
                    .min(self.delimiters[c].count)
                    .min(2),
            };
            let (from, to) = (self.delimiters[o].node, self.delimiters[c].node);
            self.nodes[from].src.end -= count;
            self.nodes[from].close -= count;
            self.nodes[to].src.start += count;
            self.nodes[to].open += count;
            let src = self.nodes[from].src.end..self.nodes[to].src.start;
            let span = match (mark, count) {
                (b'~', _) => Span::Strike,
                (_, 2) => Span::Strong,
                _ => Span::Emphasis,
            };
            let children: Vec<Inline> = self.nodes.drain(from + 1..to).collect();
            let gone = children.len();
            self.nodes
                .insert(from + 1, node(span, src, count, children));
            for d in &mut self.delimiters[c..] {
                d.node = d.node + 1 - gone;
            }
            self.delimiters.drain(o + 1..c);
            c = o + 1;
            self.delimiters[c].count -= count;
            if self.delimiters[c].count == 0 {
                self.delimiters.remove(c);
            }
            self.delimiters[o].count -= count;
            if self.delimiters[o].count == 0 {
                self.delimiters.remove(o);
                c = o;
            }
            for floor in floors.values_mut() {
                *floor = (*floor).min(c);
            }
        }
        self.delimiters.truncate(bottom);
    }
}

/// `[label]`, and its length with the brackets.
fn link_label(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut at = 1;
    loop {
        match bytes.get(at)? {
            b'\\' => at += 1,
            b'[' => return None,
            b']' => break,
            _ => {}
        }
        at += 1;
    }
    (at <= 1000 && !s[1..at].trim().is_empty()).then_some(at + 1)
}

fn spaces(s: &str, at: usize) -> usize {
    at + s[at..].len() - s[at..].trim_start_matches([' ', '\t', '\n']).len()
}

/// An address at the start of `s`, and its length.
fn destination(s: &str) -> Option<(usize, String)> {
    let bytes = s.as_bytes();
    let mut at = 0;
    if bytes.first() == Some(&b'<') {
        loop {
            at += 1;
            match bytes.get(at)? {
                b'\\' if bytes.get(at + 1).is_some_and(u8::is_ascii_punctuation) => at += 1,
                b'\n' | b'<' => return None,
                b'>' => return Some((at + 1, unescape(&s[1..at]))),
                _ => {}
            }
        }
    }
    let mut depth = 0;
    while let Some(b) = bytes.get(at) {
        match b {
            b'\\' if bytes.get(at + 1).is_some_and(u8::is_ascii_punctuation) => at += 1,
            b'(' => depth += 1,
            b')' if depth == 0 => break,
            b')' => depth -= 1,
            b if *b <= b' ' || *b == 127 => break,
            _ => {}
        }
        at += 1;
    }
    (at > 0 && depth == 0).then(|| (at, unescape(&s[..at])))
}

fn link_title(s: &str) -> Option<(usize, String)> {
    let bytes = s.as_bytes();
    let close = match bytes.first()? {
        b'(' => b')',
        q @ (b'"' | b'\'') => *q,
        _ => return None,
    };
    let mut at = 1;
    loop {
        match bytes.get(at)? {
            b'\\' => at += 1,
            b if *b == close => return Some((at + 1, unescape(&s[1..at]))),
            b'(' if close == b')' => return None,
            _ => {}
        }
        at += 1;
    }
}

/// What is in the parentheses after a link's text, and its length with the last of them.
fn link_target(s: &str) -> Option<(usize, Target)> {
    let mut at = spaces(s, 0);
    let mut target = Target::default();
    if !s[at..].starts_with(')') {
        let (len, url) = destination(&s[at..])?;
        target.url = url;
        at += len;
        let next = spaces(s, at);
        if next > at
            && let Some((len, title)) = link_title(&s[next..])
        {
            target.title = Some(title);
            at = next + len;
        }
        at = spaces(s, at);
    }
    s[at..].starts_with(')').then_some((at + 1, target))
}

/// A link's definition at the start of a paragraph: its label, where it points, and how
/// many lines it takes.
fn definition(s: &str) -> Option<(String, Target, usize)> {
    let len = link_label(s)?;
    if !s[len..].starts_with(':') || s.starts_with("[^") {
        return None;
    }
    let from = spaces(s, len + 1);
    let (length, url) = destination(&s[from..])?;
    let end = from + length;
    let line_ends = |at: usize| {
        let rest = s[at..].trim_start_matches([' ', '\t']);
        rest.is_empty() || rest.starts_with('\n')
    };
    let lines = |at: usize| s[..at].matches('\n').count() + 1;
    let label = s[1..len - 1].to_owned();
    let title = spaces(s, end);
    if title > end
        && let Some((length, text)) = link_title(&s[title..])
        && line_ends(title + length)
    {
        let title = title + length;
        return Some((
            label,
            Target {
                url,
                title: Some(text),
            },
            lines(title),
        ));
    }
    line_ends(end).then(|| (label, Target { url, title: None }, lines(end)))
}

/// `<address>`: its length, and where it leads.
fn angle_address(s: &str) -> Option<(usize, String)> {
    let end = s.find(['>', ' ', '\n'])?;
    let inner = &s[1..end];
    if !s[end..].starts_with('>') || inner.contains(|c: char| c == '<' || c.is_control()) {
        return None;
    }
    if let Some(colon) = inner.find(':') {
        let scheme = &inner[..colon];
        let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-');
        if (2..=32).contains(&scheme.len())
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme.chars().all(ok)
        {
            return Some((end + 1, inner.to_owned()));
        }
    }
    let (name, host) = inner.split_once('@')?;
    let label = |l: &str| {
        (1..=63).contains(&l.len())
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    let ok = |b: u8| b.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&b);
    (!name.is_empty() && name.bytes().all(ok) && host.split('.').all(label))
        .then(|| (end + 1, format!("mailto:{inner}")))
}

/// The length of a web address that starts here with nothing around it, if one does.
fn address_start(text: &str, at: usize) -> Option<usize> {
    let rest = &text[at..];
    let starts = |s: &str| {
        rest.get(..s.len())
            .is_some_and(|r| r.eq_ignore_ascii_case(s))
    };
    let scheme = ["http://", "https://", "ftp://"].iter().find(|s| starts(s));
    let from = match scheme {
        Some(scheme) => scheme.len(),
        None if starts("www.") => 0,
        None => return None,
    };
    let before = text[..at].chars().next_back();
    if before.is_some_and(|c| !c.is_whitespace() && !matches!(c, '*' | '_' | '~' | '(' | '[' | '|'))
    {
        return None;
    }
    let host = &rest[from..];
    let host = &host[..host
        .find(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '-' | '_')))
        .unwrap_or(host.len())];
    let mut parts = host.trim_end_matches('.').rsplit('.');
    let last = parts.next().unwrap_or("");
    if last.is_empty() || last.contains('_') || parts.next().is_some_and(|p| p.contains('_')) {
        return None;
    }
    let mut end = rest
        .find(|c: char| c.is_whitespace() || c == '<')
        .unwrap_or(rest.len());
    // What ends the sentence isn't part of the address.
    loop {
        let url = &rest[..end];
        let last = url.chars().next_back()?;
        let cut = match last {
            '?' | '!' | '.' | ',' | ':' | '*' | '_' | '~' | '\'' | '"' => 1,
            ')' if url.matches(')').count() > url.matches('(').count() => 1,
            ';' => {
                let name = url[..end - 1].trim_end_matches(|c: char| c.is_ascii_alphanumeric());
                match name.ends_with('&') && name.len() < end - 1 {
                    true => end + 1 - name.len(),
                    false => 1,
                }
            }
            _ => 0,
        };
        if cut == 0 {
            break;
        }
        end -= cut;
    }
    (end > from).then_some(end)
}

/// A letter by name or number, `&amp;` or `&#38;`: its length and the letter.
pub fn entity(s: &str) -> Option<(usize, String)> {
    static NAMES: OnceLock<HashMap<&str, String>> = OnceLock::new();
    let end = s.as_bytes().iter().take(40).position(|b| *b == b';')?;
    let name = &s[1..end];
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex)
                if (1..=6).contains(&hex.len()) && hex.bytes().all(|b| b.is_ascii_hexdigit()) =>
            {
                u32::from_str_radix(hex, 16).ok()?
            }
            None if (1..=7).contains(&number.len())
                && number.bytes().all(|b| b.is_ascii_digit()) =>
            {
                number.parse().ok()?
            }
            _ => return None,
        };
        let c = char::from_u32(code)
            .filter(|c| *c != '\0')
            .unwrap_or('\u{fffd}');
        return Some((end + 1, c.into()));
    }
    let names = NAMES.get_or_init(|| {
        let letter = |hex: &str| u32::from_str_radix(hex, 16).ok().and_then(char::from_u32);
        let line = |line: &'static str| {
            let (name, codes) = line.split_once(' ')?;
            Some((name, codes.split(' ').filter_map(letter).collect()))
        };
        include_str!("entities.txt")
            .lines()
            .filter_map(line)
            .collect()
    });
    Some((end + 1, names.get(name)?.clone()))
}

/// Text with its named letters worked out.
pub fn entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let (len, letter) = entity(rest).unwrap_or((1, "&".into()));
        out.push_str(&letter);
        rest = &rest[len..];
    }
    out + rest
}

/// Text with its backslashes and named letters worked out.
pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(['\\', '&']) {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if rest.starts_with('&')
            && let Some((len, letter)) = entity(rest)
        {
            out.push_str(&letter);
            rest = &rest[len..];
            continue;
        }
        if rest.starts_with('\\') && rest[1..].starts_with(|c: char| c.is_ascii_punctuation()) {
            rest = &rest[1..];
        }
        let len = rest.chars().next().map_or(0, char::len_utf8);
        out.push_str(&rest[..len]);
        rest = &rest[len..];
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_around_a_place() {
        let around = |text: &str, what: &str| {
            let at = text.find(what).unwrap();
            let all = Markdown::new(text).around(text, &(at..at + what.len()));
            let all = all.iter().map(|i| text[i.src.clone()].to_owned());
            all.collect::<Vec<_>>()
        };
        assert_eq!(around("a **b *c d* e** f", "c"), ["**b *c d* e**", "*c d*"]);
        assert_eq!(
            around("a **b *c d* e** f", "**b *c d* e**"),
            ["**b *c d* e**"]
        );
        assert!(around("a **b** c", "a").is_empty());
        assert_eq!(
            around("> # x\n> two **words\n> on** lines", "on"),
            ["**words\n> on**"]
        );
        assert_eq!(around("| a |\n| - |\n| x `y\\|z` |", "z"), ["`y\\|z`"]);
        assert!(around("```\n**b**\n```", "b").is_empty());
    }

    /// Whatever is typed, parsing only what changed gives what parsing it all would.
    #[test]
    fn a_page_is_read_aloud_without_its_marks() {
        let text = "---\na: b\n---\n## A *b*\n\n- [x] one\n- two **c**\n  > q\n\n3. n\n\n```rs\nlet\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nx\n===\n";
        let said = Markdown::new(text).spoken(text);
        let said: Vec<_> = said
            .iter()
            .map(|(at, h, s)| (&text[*at..*at + 1], *h, &**s))
            .collect();
        let wanted = [
            ("A", Some(2), "A b"),
            ("o", None, "Done: one"),
            ("t", None, "• two c"),
            ("q", None, "Quote: q"),
            ("n", None, "3. n"),
            ("l", None, "Code: let"),
            ("|", None, "a, b"),
            ("|", None, "1, 2"),
            ("x", Some(1), "x"),
        ];
        assert_eq!(said, wanted);
    }

    #[test]
    fn an_edit_parses_like_the_whole() {
        let bits = [
            "# h\n",
            "para\n",
            "\n",
            "\n\n",
            "- a\n",
            "  - b\n",
            "1. x\n",
            "> q\n",
            "```\n",
            "    code\n",
            "---\n",
            "===\n",
            "| a | b |\n",
            "|---|---|\n",
            "[a]: /x\n",
            "\"t\"\n",
            "<div>\n",
            "<b>\n",
            "<!--\n",
            "-->\n",
            "[^n]: note\n",
            "- [ ] t\n",
            "\t",
            " ",
            "a",
            "*",
            "`",
            "\r\n",
            "é",
            "~~~\n",
            "...\n",
        ];
        let mut seed = 7u64;
        let mut random = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for _ in 0..2000 {
            let mut text = String::new();
            for _ in 0..random(30) {
                text.push_str(bits[random(bits.len())]);
            }
            let mut markdown = Markdown::new(&text);
            for _ in 0..30 {
                let place = |text: &str, mut at: usize| {
                    while !text.is_char_boundary(at) {
                        at -= 1;
                    }
                    at
                };
                let at = place(&text, random(text.len() + 1));
                let end = place(&text, (at + random(3) * random(8)).min(text.len()));
                let new = if random(4) == 0 {
                    ""
                } else {
                    bits[random(bits.len())]
                };
                let before = text.clone();
                text.replace_range(at..end.max(at), new);
                let edit = Edit {
                    at,
                    old: end.max(at) - at,
                    new: new.len(),
                };
                markdown.update(&text, edit);
                let whole = Markdown::new(&text);
                let list = |m: &Markdown| -> Vec<(usize, Rc<Block>, bool)> {
                    m.tops
                        .iter()
                        .map(|t| (t.start, t.block.clone(), t.fresh))
                        .collect()
                };
                let (got, wanted) = (list(&markdown), list(&whole));
                let differs =
                    (0..got.len().max(wanted.len())).find(|i| got.get(*i) != wanted.get(*i));
                if let Some(i) = differs {
                    panic!(
                        "{before:?} became {text:?}\ngot    {:?}\nwanted {:?}",
                        got.get(i),
                        wanted.get(i)
                    );
                }
                assert!(markdown.refs == whole.refs);
            }
        }
    }

    #[test]
    fn what_folds_is_what_stands_under_it() {
        let text = "# A\n\none\n\n## B\n\n- x\n  y\n  - in\n    - deep\n- z\n\n# C\n\n> # D\n> e\n";
        let markdown = Markdown::new(text);
        let under = |line: &str| {
            let at = text.find(line).unwrap();
            markdown.under(text, at).map(|r| &text[r])
        };
        assert_eq!(under("## B"), Some("\n- x\n  y\n  - in\n    - deep\n- z"));
        assert!(under("# A").unwrap().ends_with("- z"));
        assert_eq!(under("- x"), Some("  - in\n    - deep"));
        assert_eq!(under("  - in"), Some("    - deep"));
        assert_eq!(under("- z"), None);
        assert_eq!(under("  y"), None);
        assert_eq!(under("# C"), Some("\n> # D\n> e"));
        assert_eq!(under("> # D"), None);
    }

    /// The examples of a specification, prepared outside: `ANNIE_SPEC` names the file.
    #[test]
    #[ignore]
    fn follows_the_specification() {
        let path = std::env::var("ANNIE_SPEC").expect("ANNIE_SPEC names the examples");
        let examples = std::fs::read_to_string(path).unwrap();
        let (mut right, mut all) = (0, 0);
        for example in examples.split('\x1e').filter(|e| !e.is_empty()) {
            let mut parts = example.split('\x1f');
            let mut next = || parts.next().unwrap();
            let (name, source, wanted) = (next(), next(), next());
            let got = crate::html::plain(source);
            all += 1;
            match got == wanted {
                true => right += 1,
                false => println!("== {name}\n{source}-- wanted\n{wanted}-- got\n{got}"),
            }
        }
        println!("{right} of {all}");
    }
}
