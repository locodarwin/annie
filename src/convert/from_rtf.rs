//! From rich text, as WordPad, TextEdit and older programs write it.

use std::collections::HashMap;
use std::rc::Rc;

use super::{
    Block, Doc, Entry, Gather, KEPT, Media, Picture, Run, Said, Style, Table, What, tidy, trimmed,
    unbold,
};
use crate::md::Align;

/// What text is for, by the group it is in.
#[derive(Clone, Copy, PartialEq)]
enum Goes {
    Page,
    Nowhere,
    Fonts,
    Styles,
    Field,
    Picture,
    /// The sign before a list's item.
    Sign,
    /// The name of a place, for links to it.
    Name,
}

#[derive(Clone)]
struct State {
    goes: Goes,
    style: Style,
    font: i32,
    /// How many letters follow each one that older programs can't read.
    skip: usize,
}

#[derive(Default)]
struct Place {
    style: i32,
    level: Option<u8>,
    list: Option<usize>,
    listed: bool,
    in_table: bool,
    align: Align,
    left: i32,
    first: i32,
    /// It has a line at its left, as quotes do.
    bar: bool,
    side: bool,
}

struct Reader {
    state: State,
    stack: Vec<State>,
    place: Place,
    fonts: HashMap<i32, String>,
    styles: HashMap<i32, String>,
    gather: Gather,
    runs: Vec<Run>,
    sign: String,
    name: String,
    /// The names of places in the paragraph so far, and of the headings.
    here: Vec<String>,
    names: HashMap<String, String>,
    /// The paragraphs of the cell so far.
    cell: Gather,
    only: Vec<Block>,
    /// What the innermost field says, and where it leads.
    field: String,
    links: Vec<(usize, Option<Rc<str>>)>,
    picture: Vec<u8>,
    half: Option<u8>,
    wide: Option<f32>,
    table: Table,
    cells: Vec<Vec<Run>>,
    notes: Vec<Vec<Block>>,
    /// What a footnote interrupts, and how deep it is.
    outer: Vec<(usize, Gather, Vec<Run>, Place)>,
    /// Half of a letter that takes two numbers.
    high: Option<u32>,
    passing: usize,
}

pub fn read(data: &[u8]) -> Option<Doc> {
    if !data.starts_with(b"{\\rtf") {
        return None;
    }
    let state = State {
        goes: Goes::Page,
        style: Style::default(),
        font: 0,
        skip: 1,
    };
    let mut reader = Reader {
        state,
        stack: Vec::new(),
        place: Place::default(),
        fonts: HashMap::new(),
        styles: HashMap::new(),
        gather: Gather::default(),
        runs: Vec::new(),
        sign: String::new(),
        name: String::new(),
        here: Vec::new(),
        names: HashMap::new(),
        cell: Gather::default(),
        only: Vec::new(),
        field: String::new(),
        links: Vec::new(),
        picture: Vec::new(),
        half: None,
        wide: None,
        table: Table::default(),
        cells: Vec::new(),
        notes: Vec::new(),
        outer: Vec::new(),
        high: None,
        passing: 0,
    };
    reader.all(data);
    reader.paragraph();
    reader.end_table();
    let mut doc = Doc {
        blocks: reader.gather.done(),
        notes: reader.notes,
        ..Doc::default()
    };
    super::relink(&mut doc, &reader.names);
    Some(doc)
}

impl Reader {
    fn all(&mut self, data: &[u8]) {
        let mut at = 0;
        while let Some(byte) = data.get(at) {
            at += 1;
            match byte {
                b'{' => {
                    self.passing = 0;
                    self.stack.push(self.state.clone());
                }
                b'}' => {
                    self.passing = 0;
                    self.close();
                }
                b'\r' | b'\n' => {}
                b'\\' => {
                    let Some(next) = data.get(at) else { return };
                    if !next.is_ascii_alphabetic() {
                        at += 1;
                        if *next == b'\'' {
                            let hex = data.get(at..at + 2);
                            let hex = hex.and_then(|h| std::str::from_utf8(h).ok());
                            let code = hex.and_then(|h| u8::from_str_radix(h, 16).ok());
                            at += 2;
                            if let Some(code) = code {
                                self.letter(crate::file::from_1252(code));
                            }
                            continue;
                        }
                        match next {
                            b'~' => self.letter('\u{A0}'),
                            b'_' => self.letter('-'),
                            b'\r' | b'\n' => self.word("par", None),
                            b'*' => {
                                // What isn't known by now is for others.
                                let rest = &data[at..data.len().min(at + 40)];
                                let named: [&[u8]; 4] =
                                    [b"\\fldinst", b"\\shppict", b"\\bkmkstart", b"\\footnote"];
                                if !named.iter().any(|n| rest.starts_with(n)) {
                                    self.state.goes = Goes::Nowhere;
                                }
                            }
                            b'\\' | b'{' | b'}' => self.letter(*next as char),
                            _ => {}
                        }
                        continue;
                    }
                    let end = |from: usize, is: fn(&u8) -> bool| {
                        let len = data[from..].iter().position(|b| !is(b));
                        len.map_or(data.len(), |l| from + l)
                    };
                    let to = end(at, u8::is_ascii_alphabetic);
                    let word = String::from_utf8_lossy(&data[at..to]).into_owned();
                    let minus = data.get(to) == Some(&b'-');
                    let digits = end(to + minus as usize, u8::is_ascii_digit);
                    let number = std::str::from_utf8(&data[to..digits]).ok();
                    let number = number.and_then(|n| n.parse::<i32>().ok());
                    at = match number {
                        Some(_) => digits,
                        None => to,
                    };
                    at += (data.get(at) == Some(&b' ')) as usize;
                    if word == "bin" {
                        // Bytes as they are, which can have braces among them.
                        let len = number.unwrap_or(0).max(0) as usize;
                        let bytes = &data[at.min(data.len())..data.len().min(at + len)];
                        if self.state.goes == Goes::Picture {
                            self.picture.extend(bytes);
                        }
                        at += len;
                        continue;
                    }
                    self.word(&word, number);
                }
                byte => {
                    let c = match byte.is_ascii() {
                        true => *byte as char,
                        false => crate::file::from_1252(*byte),
                    };
                    self.letter(c);
                }
            }
        }
    }

    fn letter(&mut self, c: char) {
        if self.passing > 0 {
            self.passing -= 1;
            return;
        }
        match self.state.goes {
            Goes::Nowhere => {}
            Goes::Fonts => self.fonts.entry(self.state.font).or_default().push(c),
            Goes::Styles => self.styles.entry(self.place.style).or_default().push(c),
            Goes::Field => self.field.push(c),
            Goes::Sign => self.sign.push(c),
            Goes::Name => self.name.push(c),
            Goes::Picture => {
                let Some(digit) = c.to_digit(16) else { return };
                match self.half.take() {
                    Some(high) => self.picture.push(high << 4 | digit as u8),
                    None => self.half = Some(digit as u8),
                }
            }
            Goes::Page => {
                let mut style = self.state.style;
                let font = self.fonts.get(&self.state.font);
                style.code = font.is_some_and(|f| super::is_mono(f.trim_end_matches(';')));
                let link = self.links.last().and_then(|l| l.1.clone());
                style.under &= link.is_none();
                if let Some(run) = self.runs.last_mut()
                    && run.style == style
                    && run.link == link
                    && let What::Text(text) = &mut run.what
                {
                    return text.push(c);
                }
                self.put(What::Text(c.into()), style, link);
            }
        }
    }

    fn put(&mut self, what: What, style: Style, link: Option<Rc<str>>) {
        self.runs.push(Run { what, style, link });
    }

    fn close(&mut self) {
        let depth = self.stack.len();
        let before = self.state.goes;
        if let Some(state) = self.stack.pop() {
            self.state = state;
        }
        let ended = before != self.state.goes;
        if ended && before == Goes::Field {
            let link = super::from_docx::leads_to(&std::mem::take(&mut self.field));
            self.links.push((depth - 1, link));
        }
        while self.links.last().is_some_and(|l| l.0 >= depth) {
            self.links.pop();
        }
        if ended && before == Goes::Name {
            self.here.push(std::mem::take(&mut self.name));
        }
        if ended && before == Goes::Picture {
            self.half = None;
            let data = std::mem::take(&mut self.picture);
            let wide = self.wide.take();
            if let Some(media) = Media::new(data).filter(|m| m.kind != "svg") {
                let picture = Picture {
                    url: format!("{KEPT}picture"),
                    alt: String::new(),
                    width: wide,
                    media: Some(Rc::new(media)),
                };
                self.put(What::Picture(picture), Style::default(), None);
            }
        }
        if self.outer.last().is_some_and(|o| o.0 == depth) {
            self.paragraph();
            if let Some((_, gather, runs, place)) = self.outer.pop() {
                let note = std::mem::replace(&mut self.gather, gather);
                self.notes.push(note.done());
                (self.runs, self.place) = (runs, place);
                let what = What::Note(self.notes.len());
                self.put(what, Style::default(), None);
            }
        }
    }

    fn word(&mut self, word: &str, number: Option<i32>) {
        let on = number != Some(0);
        let style = &mut self.state.style;
        if self.state.goes == Goes::Nowhere {
            return;
        }
        match word {
            "b" => style.bold = on,
            "i" => style.italic = on,
            "strike" | "striked" => style.strike = on,
            "ul" | "uldb" | "ulw" | "uld" | "uldash" => style.under = on,
            "ulnone" => style.under = false,
            "super" => (style.sup, style.sub) = (on, false),
            "sub" => (style.sup, style.sub) = (false, on),
            "nosupersub" => (style.sup, style.sub) = (false, false),
            "highlight" => style.mark = on,
            "plain" => *style = Style::default(),
            "f" => self.state.font = number.unwrap_or(0),
            "uc" => self.state.skip = number.unwrap_or(1).max(0) as usize,
            "u" => {
                let code = number.unwrap_or(0);
                let code = if code < 0 { code + 65536 } else { code } as u32;
                self.passing = 0;
                let c = match (code, self.high.take()) {
                    (0xD800..=0xDBFF, _) => {
                        self.high = Some(code);
                        None
                    }
                    (0xDC00..=0xDFFF, Some(high)) => {
                        char::from_u32(0x10000 + ((high - 0xD800) << 10) + (code - 0xDC00))
                    }
                    // Word's signs for bullets, in a font of their own.
                    (0xF000..=0xF0FF, _) => Some('•'),
                    _ => char::from_u32(code),
                };
                if let Some(c) = c {
                    self.letter(c);
                }
                self.passing = self.state.skip;
            }
            "tab" => {
                let font = self.fonts.get(&self.state.font);
                match font.is_some_and(|f| super::is_mono(f)) {
                    true => (0..4).for_each(|_| self.letter(' ')),
                    false => self.letter(' '),
                }
            }
            "line" | "softline" => {
                if self.state.goes == Goes::Page {
                    self.put(What::Break, Style::default(), None);
                }
            }
            "emdash" => self.letter('—'),
            "endash" => self.letter('–'),
            "bullet" => self.letter('•'),
            "lquote" => self.letter('‘'),
            "rquote" => self.letter('’'),
            "ldblquote" => self.letter('“'),
            "rdblquote" => self.letter('”'),
            "par" | "sect" => self.paragraph(),
            "pard" => {
                self.place = Place {
                    in_table: false,
                    ..Place::default()
                }
            }
            "s" => self.place.style = number.unwrap_or(0),
            "outlinelevel" if self.state.goes == Goes::Page => {
                self.place.level = number.filter(|n| (0..9).contains(n)).map(|n| n as u8 + 1);
            }
            "ls" => self.place.listed = on,
            "ilvl" => self.place.list = Some(number.unwrap_or(0).max(0) as usize),
            "li" => self.place.left = number.unwrap_or(0),
            "fi" => self.place.first = number.unwrap_or(0),
            "brdrl" => self.place.side = true,
            "brdrt" | "brdrb" | "brdrr" | "box" | "clbrdrl" | "clbrdrt" | "clbrdrb" | "clbrdrr" => {
                self.place.side = false
            }
            "brdrs" | "brdrth" | "brdrdb" => self.place.bar |= self.place.side,
            "qc" => self.place.align = Align::Center,
            "qr" => self.place.align = Align::Right,
            "intbl" => self.place.in_table = true,
            "trowd" => self.place.in_table = true,
            "cell" => {
                self.place.in_table = true;
                self.paragraph();
                let blocks = std::mem::take(&mut self.cell).done();
                let align = self.place.align;
                super::put_cell(&mut self.table, &mut self.cells, &blocks, align, 1);
                self.only = blocks;
            }
            "row" => {
                let cells = std::mem::take(&mut self.cells);
                self.table.rows.push(cells);
            }
            "fonttbl" => self.state.goes = Goes::Fonts,
            "stylesheet" => self.state.goes = Goes::Styles,
            "fldinst" => self.state.goes = Goes::Field,
            "pict" => self.state.goes = Goes::Picture,
            "picwgoal" => self.wide = number.map(|w| w as f32 / 15.),
            "listtext" | "pntext" => {
                self.sign.clear();
                self.state.goes = Goes::Sign;
            }
            "bkmkstart" => {
                self.name.clear();
                self.state.goes = Goes::Name;
            }
            "chftn" => {}
            "footnote" => {
                let gather = std::mem::take(&mut self.gather);
                let runs = std::mem::take(&mut self.runs);
                let place = std::mem::take(&mut self.place);
                self.outer.push((self.stack.len(), gather, runs, place));
                self.state.style = Style::default();
            }
            "colortbl" | "info" | "nonshppict" | "header" | "headerl" | "headerr" | "headerf"
            | "footer" | "footerl" | "footerr" | "footerf" | "listtable" | "listoverridetable"
            | "object" | "themedata" | "xe" | "tc" => self.state.goes = Goes::Nowhere,
            _ => {}
        }
    }

    fn end_table(&mut self) {
        let table = std::mem::take(&mut self.table);
        let only = std::mem::take(&mut self.only);
        if let Some(block) = super::table_of(table, only) {
            self.gather.put(Said::Block(block));
        }
    }

    fn paragraph(&mut self) {
        if !self.place.in_table {
            self.end_table();
        }
        let Some(said) = self.said() else { return };
        let to = match self.place.in_table {
            true => &mut self.cell,
            false => &mut self.gather,
        };
        to.put(match said {
            Said::Quote(_) | Said::Code(_) => said,
            said if self.place.bar => Said::Quote(Box::new(said)),
            said => said,
        });
    }

    /// What the paragraph so far is.
    fn said(&mut self) -> Option<Said> {
        let here = std::mem::take(&mut self.here);
        let runs = std::mem::take(&mut self.runs);
        let sign = std::mem::take(&mut self.sign);
        let name = self
            .styles
            .get(&self.place.style)
            .map_or("", |n| n.trim_end_matches(';'));
        let name = name.trim().to_lowercase();
        let named = name
            .strip_prefix("heading ")
            .and_then(|l| l.trim().parse().ok());
        let level = match name.as_str() {
            "title" => Some(1),
            _ => named.or(self.place.level),
        };
        let code = |r: &Run| match &r.what {
            What::Text(text) => r.style.code || text.trim().is_empty(),
            what => *what == What::Break,
        };
        if level.is_none() && runs.iter().any(|r| r.style.code) && runs.iter().all(code) {
            let line = |r: &Run| match &r.what {
                What::Text(text) => text.clone(),
                _ => "\n".into(),
            };
            return Some(Said::Code(runs.iter().map(line).collect()));
        }
        let mut runs = trimmed(runs);
        if runs.is_empty() {
            return None;
        }
        if let Some(level) = level {
            unbold(&mut runs);
            let words = super::words(&runs);
            self.names
                .extend(here.into_iter().map(|name| (name, words.clone())));
            let heading = Block::Heading(level.clamp(1, 6), tidy(runs));
            return Some(Said::Block(heading));
        }
        let mut sign = sign.trim().to_owned();
        let mut level = self.place.list.unwrap_or(0);
        // Some programs write the sign as text, to the left of the rest.
        if sign.is_empty()
            && self.place.first < 0
            && let Some(What::Text(text)) = runs.first_mut().map(|r| &mut r.what)
            && let Some((first, rest)) = text.split_once(' ')
            && (matches!(first, "•" | "–" | "▪" | "◦" | "-" | "·" | "o")
                || first.len() < 5 && first.ends_with(['.', ')']))
        {
            sign = first.to_owned();
            *text = rest.trim_start().to_owned();
            level = (self.place.left / 360 - 1).max(0) as usize;
        }
        let sign = sign.as_str();
        if self.place.listed || !sign.is_empty() {
            let digits: String = sign.chars().filter(char::is_ascii_digit).collect();
            let numbered = sign.chars().any(char::is_alphanumeric) && sign != "o";
            let number = numbered.then(|| digits.parse().unwrap_or(1));
            let task = match sign {
                "☐" => Some(false),
                "☑" | "☒" => Some(true),
                _ => super::ticked(&mut runs),
            };
            return Some(Said::Item(Entry {
                level,
                start: number,
                task,
                blocks: vec![Block::Paragraph(runs)],
            }));
        }
        let block = Block::Paragraph(runs);
        Some(match name.contains("quot") {
            true => Said::Quote(Box::new(Said::Block(block))),
            false if self.place.left >= 300 && !self.place.bar => Said::More(block),
            false => Said::Block(block),
        })
    }
}
