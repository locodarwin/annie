//! To pages: lines filled, tables fitted, and all of it divided so that what belongs
//! together stays together. A PDF is written from this, and it is what gets printed.

use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use gpui::Hsla;

use super::{Anchors, Block, Decode, Doc, List, Media, Paper, Picture, Run, Style, Table, What};
use crate::diagram::{self, Area, Drawing, Ink, Spot, Step};
use crate::font::{self, Face, Known};
use crate::md::Align;
use crate::page;
use crate::pdf::{Heading, Mark, Print};
use crate::theme::Theme;

pub struct Setting<'a> {
    pub paper: Paper,
    pub theme: &'a Theme,
    pub decode: Decode<'a>,
    pub link: &'a dyn Fn(&str) -> String,
    /// The number of each page at its foot.
    pub numbers: bool,
    /// The title over every page but the first.
    pub header: bool,
    /// A page of contents before all else.
    pub contents: bool,
}

const BODY: f32 = 10.5;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Family {
    Prose,
    Heading,
    Mono,
}

/// The fonts in use, and the system's, looked through only when one is needed.
struct Fonts<'a> {
    theme: &'a Theme,
    faces: Vec<Rc<Face>>,
    looks: HashMap<(Family, bool, bool), usize>,
    /// The same by their names, as headings mostly have the page's font.
    named: HashMap<(String, usize), usize>,
    /// For letters that the font doesn't have.
    others: HashMap<(char, bool), Option<usize>>,
    system: Option<Vec<Known>>,
}

impl Fonts<'_> {
    fn system(&mut self) -> &[Known] {
        self.system.get_or_insert_with(font::system)
    }

    fn face(&mut self, family: Family, bold: bool, leans: bool) -> usize {
        if let Some(i) = self.looks.get(&(family, bold, leans)) {
            return *i;
        }
        let kind = &self.theme.kind;
        let named = match family {
            Family::Prose => &kind.font,
            Family::Heading => kind
                .heading_font
                .as_ref()
                .map_or(&kind.font, |_| &kind.heading_font),
            Family::Mono => &kind.code_font,
        };
        let own = if family == Family::Mono { 4 } else { 0 };
        let own = own + bold as usize * 2 + leans as usize;
        let named = named.as_ref().filter(|n| **n != font::OWN[own].0).cloned();
        let key = (named.as_ref().map_or(String::new(), |n| n.to_string()), own);
        if let Some(i) = self.named.get(&key) {
            self.looks.insert((family, bold, leans), *i);
            return *i;
        }
        let weight = if bold { 700 } else { 400 };
        let found = named.and_then(|n| font::nearest(self.system(), &n, weight, leans)?.load());
        self.faces
            .push(Rc::new(found.unwrap_or_else(|| font::own(own))));
        let i = self.faces.len() - 1;
        self.named.insert(key, i);
        self.looks.insert((family, bold, leans), i);
        i
    }

    /// The font for a letter: this one, or another that has it.
    fn with(&mut self, face: usize, c: char, bold: bool) -> Option<usize> {
        if self.faces[face].has(c) {
            return Some(face);
        }
        if let Some(known) = self.others.get(&(c, bold)) {
            return *known;
        }
        let used: Vec<usize> = self.others.values().filter_map(|o| *o).collect();
        let found = used.into_iter().find(|i| self.faces[*i].has(c));
        let found = found.or_else(|| {
            let face = font::for_letter(self.system(), c, bold)?.load()?;
            self.faces.push(Rc::new(face));
            Some(self.faces.len() - 1)
        });
        self.others.insert((c, bold), found);
        found
    }
}

/// How text looks before anything in it changes that.
#[derive(Clone, Copy)]
struct Look {
    family: Family,
    size: f32,
    color: Hsla,
    bold: bool,
}

#[derive(Clone, Debug)]
enum Content {
    Glyphs(usize, Vec<(u16, f32, char)>),
    /// How tall it is, and how far it goes under the line.
    Picture(Rc<Media>, f32, f32),
    /// The line ends here.
    End,
}

/// A piece of a line that is never divided, unless it is wider than all of the line.
#[derive(Clone, Debug)]
struct Bit {
    ink: Content,
    wide: f32,
    size: f32,
    color: Hsla,
    /// How far up it is.
    rise: f32,
    style: Style,
    link: Option<Rc<str>>,
    /// The footnote that this is the mark of.
    note: Option<usize>,
    space: bool,
    /// A line can end after this.
    free: bool,
    /// It is read from right to left.
    back: bool,
    /// Which run it is from: those of one run share what is behind them.
    run: usize,
}

/// Something behind or beside a stretch of the page, which can go on on the next.
#[derive(Clone)]
struct Frame {
    /// Where its shape goes among the marks, to be behind what is in it.
    at: usize,
    top: f32,
    x: f32,
    wide: f32,
    fill: Option<Hsla>,
    bar: Option<Hsla>,
    pad: f32,
    round: f32,
}

/// What stands before an item of a list.
#[derive(Clone)]
enum Sign {
    Bullet(usize),
    Number(String),
    Box(bool),
}

struct Layout<'a> {
    set: &'a Setting<'a>,
    doc: &'a Doc,
    fonts: Fonts<'a>,
    pages: Vec<Vec<Mark>>,
    marks: Vec<Mark>,
    frames: Vec<Frame>,
    headings: Vec<Heading>,
    anchors: Anchors,
    /// The names of all headings, to know which links lead somewhere.
    names: Vec<String>,
    /// How large text is, of its usual size.
    scale: f32,
    x: f32,
    wide: f32,
    y: f32,
    top: f32,
    bottom: f32,
    /// The room before what comes next, if that isn't at the top.
    gap: f32,
    fresh: bool,
    align: f32,
    sign: Option<Sign>,
    /// How much of the next block is to be with this one, if this is a heading.
    next: f32,
    /// How many lists this is in.
    level: usize,
    /// Words that are pictures, by what they are, whether bold, and their color.
    drawn: HashMap<(String, bool, [u8; 3]), Option<(Rc<Media>, f32, f32)>>,
    /// The footnotes of this page and how tall each is, and those that had their turn.
    foot: Vec<(Vec<Mark>, f32)>,
    noted: Vec<usize>,
    /// This is by itself, and is put on a page later.
    apart: bool,
}

pub fn write(doc: &Doc, set: &Setting) -> Print {
    let paper = set.paper;
    let fonts = Fonts {
        theme: set.theme,
        faces: Vec::new(),
        looks: HashMap::new(),
        named: HashMap::new(),
        others: HashMap::new(),
        system: None,
    };
    let mut anchors = Anchors::default();
    let names = super::headings(&doc.blocks);
    let names: Vec<String> = names.iter().map(|h| anchors.next(&h.1)).collect();
    let mut layout = Layout {
        set,
        doc,
        fonts,
        pages: Vec::new(),
        marks: Vec::new(),
        frames: Vec::new(),
        headings: Vec::new(),
        anchors: Anchors::default(),
        names,
        scale: set.theme.kind.text_size.map_or(1., |s| s / 16.5),
        x: paper.margin,
        wide: paper.wide - paper.margin * 2.,
        y: paper.margin,
        top: paper.margin,
        bottom: paper.tall - paper.margin,
        gap: 0.,
        fresh: true,
        align: 0.,
        sign: None,
        next: 0.,
        level: 0,
        drawn: HashMap::new(),
        foot: Vec::new(),
        noted: Vec::new(),
        apart: false,
    };
    layout.blocks(&doc.blocks);
    layout.turn();
    let mut before = 0;
    if set.contents && !layout.headings.is_empty() {
        // Once to see how many pages it takes, and then with the right numbers.
        for _ in 0..2 {
            let body = std::mem::take(&mut layout.pages);
            layout.contents(before);
            let contents = std::mem::replace(&mut layout.pages, body);
            let again = before > 0;
            before = contents.len();
            if again {
                layout.pages.splice(0..0, contents);
                break;
            }
        }
        layout.headings.iter_mut().for_each(|h| h.page += before);
    }
    layout.margins();
    let white = set.theme.background.l > 0.995;
    Print {
        wide: paper.wide,
        tall: paper.tall,
        pages: layout.pages,
        faces: layout.fonts.faces,
        background: (!white).then_some(set.theme.background),
        headings: layout.headings,
    }
}

impl Layout<'_> {
    fn size(&self) -> f32 {
        BODY * self.scale
    }

    /// How tall a line is, for a size of text.
    fn line(&self, size: f32) -> f32 {
        let spacing = self.set.theme.kind.line_spacing;
        size * spacing.map_or(1.5, |s| s * 1.5 / 1.64)
    }

    fn body(&self) -> Look {
        Look {
            family: Family::Prose,
            size: self.size(),
            color: self.set.theme.text,
            bold: false,
        }
    }

    // ---- pages

    fn foot_height(&self) -> f32 {
        match self.foot.len() {
            0 => 0.,
            _ => self.foot.iter().map(|f| f.1).sum::<f32>() + 14.,
        }
    }

    /// Room before the next thing, at least so much.
    fn space(&mut self, gap: f32) {
        self.gap = self.gap.max(gap * self.scale);
    }

    /// Goes on where the next thing begins, on the next page if there isn't so much room
    /// left on this one.
    fn begin(&mut self, tall: f32) {
        let gap = std::mem::take(&mut self.gap);
        if self.fresh {
            self.fresh = false;
        } else {
            self.y += gap;
        }
        self.need(tall);
    }

    fn need(&mut self, tall: f32) {
        let inside: f32 = self.frames.iter().map(|f| f.pad).sum();
        let room = self.bottom - self.foot_height() - inside;
        if !self.apart && self.y + tall > room + 0.01 && self.y > self.top + inside + 0.01 {
            self.turn();
        }
    }

    /// Finishes the page and begins another.
    fn turn(&mut self) {
        let mut frames = std::mem::take(&mut self.frames);
        for frame in frames.iter().rev() {
            self.close(frame);
        }
        let foot = std::mem::take(&mut self.foot);
        if !foot.is_empty() {
            let tall: f32 = foot.iter().map(|f| f.1).sum();
            // Paper that never ends has them right under the text.
            let mut y = (self.bottom - tall).min(self.y + 30.);
            if self.bottom.is_finite() {
                y = self.bottom - tall;
            }
            let line = [(0., 0.), (120., 0.)].map(|(x, _)| Spot {
                x: self.set.paper.margin + x,
                y: y - 7.,
            });
            self.marks.push(Mark::Shape {
                steps: vec![Step::Move(line[0]), Step::Line(line[1])],
                fill: None,
                stroke: Some((self.set.theme.text.opacity(0.3), 0.6, false)),
            });
            for (marks, tall) in foot {
                self.marks
                    .extend(marks.into_iter().map(|m| moved(m, 0., y)));
                y += tall;
            }
        }
        self.pages.push(std::mem::take(&mut self.marks));
        self.y = self.top;
        for frame in &mut frames {
            frame.at = 0;
            frame.top = self.y;
            self.y += frame.pad;
        }
        self.frames = frames;
    }

    fn close(&mut self, frame: &Frame) {
        if self.y <= frame.top + frame.pad + 0.01 {
            return;
        }
        let area = Area::new(
            frame.x,
            frame.top,
            frame.wide,
            self.y + frame.pad - frame.top,
        );
        let mut shapes = Vec::new();
        if let Some(fill) = frame.fill {
            shapes.push(filled(area, frame.round, fill));
        }
        if let Some(bar) = frame.bar {
            shapes.push(filled(Area { w: 2.2, ..area }, 0., bar));
        }
        let at = frame.at.min(self.marks.len());
        self.marks.splice(at..at, shapes);
    }

    /// Puts what `inside` lays out in a frame.
    fn framed(&mut self, frame: Frame, indent: f32, inside: impl FnOnce(&mut Self)) {
        let line = self.line(self.size());
        self.begin(frame.pad * 2. + line * 2.);
        self.settle_sign();
        let frame = Frame {
            at: self.marks.len(),
            top: self.y,
            x: self.x,
            wide: self.wide,
            ..frame
        };
        let (pad, right) = (frame.pad, if frame.fill.is_some() { indent } else { 0. });
        self.frames.push(frame);
        self.y += pad;
        self.fresh = true;
        self.x += indent;
        self.wide -= indent + right;
        inside(self);
        self.x -= indent;
        self.wide += indent + right;
        self.fresh = false;
        self.gap = 0.;
        if let Some(frame) = self.frames.pop() {
            self.close(&frame);
        }
        self.y += pad;
    }

    // ---- lines

    fn shape(&mut self, runs: &[Run], look: Look) -> Vec<Bit> {
        let mut out: Vec<Bit> = Vec::new();
        for (i, run) in runs.iter().enumerate() {
            let link = run
                .link
                .as_ref()
                .and_then(|link| match link.strip_prefix('#') {
                    Some(name) => {
                        let name = crate::md::anchor(&crate::file::from_link(name));
                        self.names
                            .contains(&name)
                            .then(|| Rc::from(format!("#{name}")))
                    }
                    None => Some(Rc::from((self.set.link)(link))),
                });
            let bit = Bit {
                ink: Content::End,
                wide: 0.,
                size: look.size,
                color: match link.is_some() {
                    true => self.set.theme.accent,
                    false => look.color,
                },
                rise: 0.,
                style: run.style,
                link,
                note: None,
                space: false,
                free: true,
                back: false,
                run: i,
            };
            match &run.what {
                What::Text(text) => self.words(text, look, bit, &mut out),
                What::Break => out.push(bit),
                What::Note(n) => {
                    let bit = Bit {
                        note: Some(*n),
                        color: self.set.theme.accent,
                        style: Style {
                            sup: true,
                            ..Style::default()
                        },
                        ..bit
                    };
                    self.words(&n.to_string(), look, bit, &mut out);
                }
                What::Picture(picture) => {
                    let most = (self.wide, self.room());
                    match self.picture(picture, most.0, most.1) {
                        Some((media, wide, tall)) => out.push(Bit {
                            ink: Content::Picture(media, tall, look.size * 0.2),
                            wide,
                            ..bit
                        }),
                        None => self.words(&picture.alt, look, bit, &mut out),
                    }
                }
            }
        }
        out
    }

    fn words(&mut self, text: &str, look: Look, mut bit: Bit, out: &mut Vec<Bit>) {
        let style = bit.style;
        let bold = look.bold || style.bold;
        let family = if style.code {
            Family::Mono
        } else {
            look.family
        };
        let face = self.fonts.face(family, bold, style.italic);
        let mut size = look.size;
        size *= if style.code && look.family != Family::Mono {
            0.9
        } else {
            1.
        };
        size *= if style.small { 0.85 } else { 1. };
        if style.sup || style.sub {
            bit.rise = if style.sup { 0.36 } else { -0.16 } * look.size;
            size *= 0.7;
        }
        bit.size = size;
        let mut at = 0;
        let letters: Vec<char> = text
            .chars()
            .filter(|c| !c.is_control() || *c == '\t')
            .collect();
        while let Some(first) = letters.get(at) {
            let kind = Kind::of(*first);
            let mut end = at + 1;
            while let Some(next) = letters.get(end) {
                let joined = matches!(
                    next,
                    '\u{FE0E}' | '\u{FE0F}' | '\u{200D}' | '\u{1F3FB}'..='\u{1F3FF}'
                ) || kind == Kind::Sign && letters[end - 1] == '\u{200D}';
                let goes_on = match kind {
                    Kind::Space => Kind::of(*next) == Kind::Space,
                    Kind::Alone | Kind::Sign => joined,
                    _ => Kind::of(*next) == kind && !ends_here(letters[end - 1]),
                };
                if !goes_on {
                    break;
                }
                end += 1;
            }
            let word = &letters[at..end];
            at = end;
            let last = word[word.len() - 1];
            bit.space = kind == Kind::Space;
            bit.free = matches!(kind, Kind::Space | Kind::Alone | Kind::Sign) || ends_here(last);
            bit.back = kind == Kind::Back;
            // What this can't set by itself is set by the system, as a picture.
            if matches!(kind, Kind::Back | Kind::Shaped | Kind::Sign)
                && let Some((media, wide, tall, under)) = self.drawn(word, size, bold, bit.color)
            {
                out.push(Bit {
                    ink: Content::Picture(media, tall, under),
                    wide,
                    ..bit.clone()
                });
                continue;
            }
            // Each stretch in the font that has its letters.
            let letters_in = word.len();
            let mut from = 0;
            while from < word.len() {
                let own = self.fonts.with(face, word[from], bold);
                let mut to = from + 1;
                while to < word.len() && self.fonts.with(face, word[to], bold) == own {
                    to += 1;
                }
                let part: String = word[from..to].iter().collect();
                let part = part
                    .replace('\t', "    ")
                    .replace(['\u{FE0E}', '\u{FE0F}'], "");
                if own.is_none()
                    && let word = &word[from..to]
                    && let Some((media, wide, tall, under)) =
                        self.drawn(word, size, bold, bit.color)
                {
                    from = to;
                    out.push(Bit {
                        ink: Content::Picture(media, tall, under),
                        wide,
                        free: bit.free && from == letters_in,
                        ..bit.clone()
                    });
                    continue;
                }
                from = to;
                let own = own.unwrap_or(face);
                let (glyphs, wide) = self.fonts.faces[own].set(&part);
                let glyphs = glyphs.into_iter().zip(part.chars());
                let glyphs = glyphs.map(|((g, x), c)| (g, x * size, c)).collect();
                out.push(Bit {
                    ink: Content::Glyphs(own, glyphs),
                    wide: wide * size,
                    free: bit.free && from == word.len(),
                    ..bit.clone()
                });
            }
        }
    }

    /// Words as a picture: its size, and how far it goes under the line.
    fn drawn(
        &mut self,
        word: &[char],
        size: f32,
        bold: bool,
        color: Hsla,
    ) -> Option<(Rc<Media>, f32, f32, f32)> {
        const LARGE: f32 = 48.;
        let c = color.to_rgb();
        let c = [c.r, c.g, c.b].map(|v| (v * 255.).round() as u8);
        let text: String = word.iter().collect();
        let key = (text, bold, c);
        if !self.drawn.contains_key(&key) {
            let made = picture_of(&key.0, LARGE, bold, c, self.set.decode);
            self.drawn.insert(key.clone(), made);
        }
        let (media, wide, tall) = self.drawn[&key].clone()?;
        let by = size / LARGE;
        let under = LARGE * 0.6 * by;
        Some((media, wide * by + size * 0.16, tall * by, under))
    }

    /// Puts bits in lines that are no wider than this.
    fn fill(&self, bits: Vec<Bit>, wide: f32) -> Vec<Vec<Bit>> {
        let mut left: VecDeque<Bit> = bits.into();
        let (mut lines, mut line, mut at) = (Vec::new(), Vec::<Bit>::new(), 0.);
        while let Some(bit) = left.pop_front() {
            if matches!(bit.ink, Content::End) {
                lines.push(std::mem::take(&mut line));
                at = 0.;
                continue;
            }
            // No line but a new one begins with a space.
            if bit.space && line.is_empty() && !lines.is_empty() && !bit.style.code {
                continue;
            }
            if bit.space || at + bit.wide <= wide + 0.01 {
                at += bit.wide;
                line.push(bit);
                continue;
            }
            if let Some(end) = line.iter().rposition(|b| b.free) {
                let tail = line.split_off(end + 1);
                left.push_front(bit);
                tail.into_iter().rev().for_each(|b| left.push_front(b));
            } else {
                // Nowhere to end it but in the word.
                let (some, rest) = cut(bit, wide - at, line.is_empty());
                line.extend(some);
                if let Some(rest) = rest {
                    left.push_front(rest);
                }
                if left.is_empty() {
                    break;
                }
            }
            lines.push(std::mem::take(&mut line));
            at = 0.;
        }
        if !line.is_empty() {
            lines.push(line);
        }
        for line in &mut lines {
            while line.last().is_some_and(|b| b.space) {
                line.pop();
            }
            // Words that are read the other way stand the other way round.
            let mut from = 0;
            while from < line.len() {
                if !line[from].back {
                    from += 1;
                    continue;
                }
                let more = line[from..]
                    .iter()
                    .take_while(|b| b.back || b.space)
                    .count();
                let mut to = from + more;
                while line[to - 1].space {
                    to -= 1;
                }
                line[from..to].reverse();
                from = to;
            }
        }
        lines
    }

    fn height(&self, line: &[Bit], least: f32) -> f32 {
        let tall = line.iter().map(|bit| match &bit.ink {
            Content::Picture(_, tall, _) if *tall > bit.size * 2.1 => tall + bit.size * 0.6,
            _ => 0.,
        });
        tall.fold(least, f32::max)
    }

    /// Draws a line with its top at `y`.
    fn draw(&mut self, line: &[Bit], x: f32, y: f32, wide: f32, align: f32, tall: f32) {
        let all: f32 = line.iter().map(|b| b.wide).sum();
        let mut x = x + ((wide - all) * align).max(0.);
        let large = line
            .iter()
            .any(|b| matches!(&b.ink, Content::Picture(_, t, _) if *t > b.size * 2.1));
        let size = line.iter().map(|b| b.size).fold(0., f32::max);
        // The middle of small letters is in the middle of the line.
        let base = match large {
            true => y + tall - size * 0.45,
            false => y + tall / 2. + size * 0.355,
        };
        let theme = self.set.theme;
        let mut at = 0;
        // What is behind the words, first.
        let mut left = x;
        while let Some(bit) = line.get(at) {
            let same = line[at..].iter().take_while(|b| b.run == bit.run).count();
            let run: f32 = line[at..at + same].iter().map(|b| b.wide).sum();
            let back = match bit.style {
                Style { mark: true, .. } => Some(theme.yellow.opacity(0.28)),
                Style { code: true, .. } if bit.size != size || same < line.len() => {
                    Some(theme.text.opacity(0.07))
                }
                _ => None,
            };
            if let Some(color) = back {
                let area = Area::new(left - 1.6, base - size * 0.92, run + 3.2, size * 1.24);
                self.marks.push(filled(area, 2.4, color));
            }
            left += run;
            at += same;
        }
        for bit in line {
            let under = base - bit.rise;
            match &bit.ink {
                Content::Glyphs(face, glyphs) => self.marks.push(Mark::Text {
                    face: *face,
                    size: bit.size,
                    color: bit.color,
                    x,
                    y: under,
                    glyphs: glyphs.clone(),
                }),
                Content::Picture(media, tall, low) => {
                    let area = Area::new(x, under - tall + low, bit.wide, *tall);
                    self.marks.push(Mark::Picture(media.clone(), area));
                }
                Content::End => {}
            }
            let mut rule = |y: f32, color: Hsla| {
                let area = Area::new(x, y, bit.wide, bit.size * 0.055);
                self.marks.push(filled(area, 0., color));
            };
            if bit.style.strike {
                rule(under - bit.size * 0.28, bit.color);
            }
            if bit.style.under {
                rule(under + bit.size * 0.13, bit.color);
            }
            if let Some(link) = &bit.link {
                rule(under + bit.size * 0.15, bit.color.opacity(0.4));
                let area = Area::new(x, under - bit.size, bit.wide, bit.size * 1.3);
                self.marks.push(Mark::Link(area, link.clone()));
            }
            x += bit.wide;
        }
    }

    /// Makes room at the foot for the notes that a line has.
    fn notes_of(&mut self, line: &[Bit]) -> Vec<(Vec<Mark>, f32)> {
        let mut out = Vec::new();
        for n in line.iter().filter_map(|b| b.note) {
            if self.noted.contains(&n) || self.apart {
                continue;
            }
            self.noted.push(n);
            let doc = self.doc;
            if let Some(note) = doc.notes.get(n - 1) {
                out.push(self.by_itself(|l| l.note(n, note)));
            }
        }
        out
    }

    /// Lays something out from the left edge and height 0, on no page.
    fn by_itself(&mut self, what: impl FnOnce(&mut Self)) -> (Vec<Mark>, f32) {
        let margin = self.set.paper.margin;
        let wide = self.set.paper.wide - margin * 2.;
        let marks = std::mem::take(&mut self.marks);
        let frames = std::mem::take(&mut self.frames);
        let before = (
            self.x, self.wide, self.y, self.gap, self.fresh, self.align, self.apart,
        );
        let sign = self.sign.take();
        (self.x, self.wide, self.y, self.gap) = (margin, wide, 0., 0.);
        (self.fresh, self.align, self.apart) = (true, 0., true);
        what(self);
        let tall = self.y;
        self.sign = sign;
        (
            self.x, self.wide, self.y, self.gap, self.fresh, self.align, self.apart,
        ) = before;
        self.frames = frames;
        (std::mem::replace(&mut self.marks, marks), tall)
    }

    fn note(&mut self, n: usize, note: &[Block]) {
        let scale = self.scale;
        self.scale = scale * 0.84;
        self.sign = Some(Sign::Number(n.to_string()));
        self.x += 14.;
        self.wide -= 14.;
        self.blocks(note);
        self.x -= 14.;
        self.wide += 14.;
        self.sign = None;
        self.scale = scale;
        self.y += 3.;
    }

    /// Puts lines down, and never the first or the last of them alone on a page.
    fn lines(&mut self, lines: Vec<Vec<Bit>>, least: f32) {
        let count = lines.len();
        for (i, line) in lines.iter().enumerate() {
            let tall = self.height(line, least);
            let with = match i {
                0 if count > 1 => self.height(&lines[1], least),
                i if i + 2 == count && count > 3 => self.height(&lines[i + 1], least),
                _ => 0.,
            };
            let notes = self.notes_of(line);
            let foot: f32 = notes.iter().map(|n| n.1).sum();
            let rule = if foot > 0. && self.foot.is_empty() {
                14.
            } else {
                0.
            };
            self.need(tall + with + foot + rule);
            self.foot.extend(notes);
            if i == 0 {
                self.settle_sign();
            }
            self.draw(line, self.x, self.y, self.wide, self.align, tall);
            self.y += tall;
        }
    }

    /// Draws the sign of a list's item beside the line that comes next.
    fn settle_sign(&mut self) {
        let Some(sign) = self.sign.take() else { return };
        let (size, theme) = (self.size(), self.set.theme);
        let tall = self.line(size);
        let middle = self.y + tall / 2.;
        match sign {
            Sign::Number(text) => {
                let look = Look {
                    color: theme.text.opacity(0.65),
                    ..self.body()
                };
                let bits = self.shape(&[Run::text(text)], look);
                let wide: f32 = bits.iter().map(|b| b.wide).sum();
                let x = self.x - wide - size * 0.45;
                self.draw(&bits, x, self.y, wide, 0., tall);
            }
            Sign::Bullet(level) => {
                let r = size * 0.185;
                let area = Area::new(self.x - size * 0.95 - r, middle - r, r * 2., r * 2.);
                let color = theme.text.opacity(0.65);
                let mut mark = filled(area, if level % 3 == 2 { 0. } else { r }, color);
                if level % 3 == 1
                    && let Mark::Shape { fill, stroke, .. } = &mut mark
                {
                    (*fill, *stroke) = (None, Some((color, 0.7, false)));
                }
                self.marks.push(mark);
            }
            Sign::Box(ticked) => {
                let side = size * 0.92;
                let area = Area::new(self.x - side - size * 0.5, middle - side / 2., side, side);
                let round = side * 0.22;
                if !ticked {
                    let mut mark = filled(area, round, theme.text);
                    if let Mark::Shape { fill, stroke, .. } = &mut mark {
                        (*fill, *stroke) = (None, Some((theme.text.opacity(0.45), 0.8, false)));
                    }
                    return self.marks.push(mark);
                }
                self.marks.push(filled(area, round, theme.accent));
                let spot = |x: f32, y: f32| Spot {
                    x: area.x + x * side,
                    y: area.y + y * side,
                };
                self.marks.push(Mark::Shape {
                    steps: vec![
                        Step::Move(spot(0.25, 0.53)),
                        Step::Line(spot(0.43, 0.71)),
                        Step::Line(spot(0.76, 0.32)),
                    ],
                    fill: None,
                    stroke: Some((theme.background, side * 0.13, false)),
                });
            }
        }
    }

    // ---- blocks

    fn blocks(&mut self, blocks: &[Block]) {
        for (i, block) in blocks.iter().enumerate() {
            self.next = blocks[i + 1..].first().map_or(0., |next| self.least(next));
            self.block(block);
        }
    }

    /// How much of a block has to be on the page that its heading is on.
    fn least(&self, block: &Block) -> f32 {
        let line = self.line(self.size());
        match block {
            Block::Diagram(drawing, _) => drawing.tall * self.shrunk(drawing) + 10.,
            Block::Paragraph(runs) => runs.iter().fold(line * 2.6, |tall, run| match &run.what {
                What::Picture(picture) => {
                    let picture = self.picture(picture, self.wide, self.room());
                    picture.map_or(tall, |p| tall.max(p.2 + line))
                }
                _ => tall,
            }),
            Block::Code(_, text) => {
                let tall = text.split('\n').count() as f32 * 8.8 * self.scale * 1.5 + 24.;
                if tall < 160. { tall } else { line * 5. }
            }
            Block::Heading(..) => line * 5.,
            _ => line * 4.,
        }
    }

    /// How large a diagram is, of what it was drawn for.
    fn shrunk(&self, drawing: &Drawing) -> f32 {
        (self.wide / drawing.wide)
            .min(self.room() / drawing.tall)
            .min(0.75 * self.scale)
    }

    /// The most room that a picture can take from top to bottom.
    fn room(&self) -> f32 {
        (self.bottom - self.top) * 0.82
    }

    fn picture(&self, picture: &Picture, wide: f32, tall: f32) -> Option<(Rc<Media>, f32, f32)> {
        let media = picture.media.clone()?;
        let mut w = picture.width.unwrap_or(media.wide) * 0.75;
        let share = media.tall / media.wide;
        w = w.min(wide).min(tall / share);
        Some((media, w, w * share))
    }

    fn block(&mut self, block: &Block) {
        let theme = self.set.theme;
        let line = self.line(self.size());
        match block {
            Block::Paragraph(runs) => {
                self.space(7.5);
                self.begin(line);
                let bits = self.shape(runs, self.body());
                let lines = self.fill(bits, self.wide);
                self.lines(lines, line);
                self.space(7.5);
            }
            Block::Heading(level, runs) => {
                let sizes = [18.5, 14.8, 12.6, 11.2, 10.5, 10.5];
                let size = sizes[(*level as usize - 1).min(5)] * self.scale;
                let tall = size * 1.35;
                self.space(match level {
                    1 => 24.,
                    2 => 20.,
                    _ => 16.,
                });
                let look = Look {
                    family: Family::Heading,
                    size,
                    color: theme.text,
                    bold: true,
                };
                let bits = self.shape(runs, look);
                let lines = self.fill(bits, self.wide);
                // Never at the foot of a page, away from what it is over.
                self.begin(tall * lines.len() as f32 + 6. + self.next);
                let text = super::words(runs);
                let name = self.anchors.next(&text);
                self.headings.push(Heading {
                    level: *level,
                    text,
                    name,
                    page: self.pages.len(),
                    y: self.y,
                });
                self.lines(lines, tall);
                self.gap = 0.;
                self.space(5.5);
            }
            Block::Rule => {
                self.space(14.);
                self.begin(2.);
                let area = Area::new(self.x, self.y, self.wide, 0.9);
                self.marks.push(filled(area, 0., theme.text.opacity(0.16)));
                self.y += 1.;
                self.space(14.);
            }
            Block::Code(language, text) => self.code(language, text),
            Block::Quote(inside) => {
                self.space(8.);
                let frame = Frame {
                    bar: Some(theme.accent.opacity(0.45)),
                    ..Frame::none()
                };
                self.framed(frame, 13., |l| l.blocks(inside));
                self.space(9.);
            }
            Block::Callout(callout, title, inside) => {
                self.space(9.);
                let color = callout.color(theme);
                let frame = Frame {
                    fill: Some(color.opacity(0.09)),
                    pad: 8.,
                    round: 5.,
                    ..Frame::none()
                };
                self.framed(frame, 12., |l| {
                    let look = Look {
                        bold: true,
                        color,
                        ..l.body()
                    };
                    let bits = l.shape(title, look);
                    let lines = l.fill(bits, l.wide);
                    l.begin(line * 2.);
                    l.lines(lines, line);
                    l.y += 3.;
                    l.fresh = true;
                    l.blocks(inside);
                });
                self.space(10.);
            }
            Block::List(list) => self.list(list),
            Block::Table(table) => self.table(table),
            Block::Diagram(drawing, _) => self.diagram(drawing),
            Block::Middle(inside) => {
                let align = std::mem::replace(&mut self.align, 0.5);
                self.blocks(inside);
                self.align = align;
            }
        }
    }

    fn code(&mut self, language: &str, text: &str) {
        let theme = self.set.theme;
        let size = 8.8 * self.scale;
        let tall = size * 1.5;
        let tones = crate::code::tones(language, text.split('\n'));
        let mut lines = Vec::new();
        for (i, line) in text.split('\n').enumerate() {
            let mut bits = Vec::new();
            let mut put = |l: &mut Self, text: &str, color: Hsla, bold: bool, italic: bool| {
                let look = Look {
                    family: Family::Mono,
                    size,
                    color,
                    bold,
                };
                let run = Run::styled(
                    text,
                    Style {
                        italic,
                        ..Style::default()
                    },
                );
                bits.extend(l.shape(&[run], look));
            };
            let mut at = 0;
            for (range, tone) in tones.get(i).map_or(&[][..], |t| t) {
                put(self, &line[at..range.start], theme.text, false, false);
                let (color, bold, italic) = theme.look_of(*tone);
                put(self, &line[range.clone()], color, bold, italic);
                at = range.end;
            }
            put(self, &line[at..], theme.text, false, false);
            let mut own = self.fill(bits, self.wide - 20.);
            if own.is_empty() {
                own.push(Vec::new());
            }
            lines.extend(own);
        }
        self.space(9.);
        // A short one isn't divided.
        let whole = lines.len() as f32 * tall + 16.;
        self.begin(if whole < 150. { whole } else { tall * 4. });
        let frame = Frame {
            fill: Some(theme.text.opacity(0.045)),
            pad: 8.,
            round: 5.,
            ..Frame::none()
        };
        let align = std::mem::replace(&mut self.align, 0.);
        self.framed(frame, 10., |l| l.lines(lines, tall));
        self.align = align;
        self.space(10.);
    }

    fn list(&mut self, list: &List) {
        let gap: f32 = if list.tight { 2.5 } else { 6. };
        let last = list.start.unwrap_or(1) + list.items.len() as u64;
        let digits = last.to_string().len().max(2) as f32 - 2.;
        let indent = self.size() * (1.75 + digits * 0.6);
        self.level += 1;
        self.space(gap.max(4.));
        self.x += indent;
        self.wide -= indent;
        for (i, item) in list.items.iter().enumerate() {
            if i > 0 {
                self.gap = 0.;
                self.space(gap);
            }
            self.sign = Some(match (item.task, list.start) {
                (Some(ticked), _) => Sign::Box(ticked),
                (_, Some(start)) => Sign::Number(format!("{}.", start + i as u64)),
                _ => Sign::Bullet(self.level - 1),
            });
            for (n, block) in item.blocks.iter().enumerate() {
                // An item's first words are as near as the items are to each other.
                if n == 0 {
                    let before = self.gap;
                    match block {
                        Block::Paragraph(runs) => {
                            let line = self.line(self.size());
                            self.begin(line);
                            let bits = self.shape(runs, self.body());
                            let lines = self.fill(bits, self.wide);
                            self.lines(lines, line);
                            self.space(if list.tight { 2.5 } else { 7.5 });
                            continue;
                        }
                        _ => self.gap = before,
                    }
                }
                if list.tight {
                    self.gap = self.gap.min(2.5);
                }
                self.block(block);
            }
            if self.sign.is_some() {
                let line = self.line(self.size());
                self.begin(line);
                self.settle_sign();
                self.y += line;
            }
        }
        self.level -= 1;
        self.x -= indent;
        self.wide += indent;
        self.gap = 0.;
        self.space(8.);
    }

    fn diagram(&mut self, drawing: &Drawing) {
        let by = self.shrunk(drawing);
        let (wide, tall) = (drawing.wide * by, drawing.tall * by);
        self.space(10.);
        self.begin(tall);
        self.settle_sign();
        let (x, y) = (self.x + (self.wide - wide) / 2., self.y);
        let theme = self.set.theme;
        let ink = |ink: Ink| page::diagram::color(theme, ink);
        let spot = |s: &Spot| Spot {
            x: x + s.x * by,
            y: y + s.y * by,
        };
        let line = |s: &Option<diagram::Stroke>| s.map(|s| (ink(s.ink), s.width * by, s.dashed));
        for shape in &drawing.shapes {
            match shape {
                diagram::Shape::Rect {
                    area,
                    round,
                    fill,
                    stroke,
                } => {
                    let start = spot(&Spot {
                        x: area.x,
                        y: area.y,
                    });
                    let area = Area::new(start.x, start.y, area.w * by, area.h * by);
                    self.marks.push(Mark::Shape {
                        steps: rounded(area, round * by),
                        fill: fill.map(ink),
                        stroke: line(stroke),
                    });
                }
                diagram::Shape::Path {
                    steps,
                    fill,
                    stroke,
                } => {
                    let step = |step: &Step| match step {
                        Step::Move(a) => Step::Move(spot(a)),
                        Step::Line(a) => Step::Line(spot(a)),
                        Step::Curve(a, b, c) => Step::Curve(spot(a), spot(b), spot(c)),
                        Step::Close => Step::Close,
                    };
                    self.marks.push(Mark::Shape {
                        steps: steps.iter().map(step).collect(),
                        fill: fill.map(ink),
                        stroke: line(stroke),
                    });
                }
                diagram::Shape::Text {
                    at,
                    text,
                    size,
                    bold,
                    ink: Ink(hue, much),
                    align,
                } => {
                    let look = Look {
                        family: Family::Prose,
                        size: size * by,
                        color: ink(Ink(*hue, *much)),
                        bold: *bold,
                    };
                    let bits = self.shape(&[Run::text(text.as_str())], look);
                    let wide: f32 = bits.iter().map(|b| b.wide).sum();
                    let at = spot(at);
                    let tall = look.size * 1.5;
                    let left = at.x - wide * align;
                    self.draw(&bits, left, at.y - tall / 2., wide, 0., tall);
                }
            }
        }
        self.y += tall;
        self.space(12.);
    }

    fn table(&mut self, table: &Table) {
        const SIDE: f32 = 7.;
        const PAD: f32 = 4.5;
        let columns = table.aligns.len();
        if columns == 0 {
            return;
        }
        let theme = self.set.theme;
        let body = self.body();
        let size = self.size() * 0.95;
        let line = self.line(size);
        let mut cells: Vec<Vec<Vec<Bit>>> = Vec::new();
        for (i, row) in table.rows.iter().enumerate() {
            let look = Look {
                bold: i == 0,
                size,
                ..body
            };
            cells.push(row.iter().map(|c| self.shape(c, look)).collect());
        }
        // The least that each column can be, and what it would be with all the room.
        let mut widths = vec![(0f32, 0f32); columns];
        for row in &cells {
            for (cell, width) in row.iter().zip(&mut widths) {
                let (mut word, mut all) = (0., 0.);
                for bit in cell {
                    word += if bit.space { 0. } else { bit.wide };
                    all += bit.wide;
                    width.0 = width.0.max(word);
                    width.1 = width.1.max(all);
                    if bit.free {
                        word = 0.;
                    }
                    if matches!(bit.ink, Content::End) {
                        all = 0.;
                    }
                }
            }
        }
        let room = self.wide - SIDE * 2. * columns as f32;
        // The narrow ones have what they want, and the others share what is left.
        let (mut fixed, mut left, mut count) = (vec![false; columns], room, columns);
        while let Some(i) = (0..columns).find(|i| !fixed[*i] && widths[*i].1 <= left / count as f32)
        {
            fixed[i] = true;
            left -= widths[i].1;
            count -= 1;
            if count == 0 {
                break;
            }
        }
        let sum = |of: &dyn Fn(&(f32, f32)) -> f32| -> f32 {
            let others = widths.iter().zip(&fixed).filter(|(_, fixed)| !**fixed);
            others.map(|(w, _)| of(w)).sum()
        };
        let (least, most) = (sum(&|w| w.0), sum(&|w| w.1));
        let widths: Vec<f32> = widths
            .iter()
            .zip(&fixed)
            .map(|(w, fixed)| match fixed {
                true => w.1,
                false if least < left => {
                    w.0 + (w.1 - w.0) * ((left - least) / (most - least).max(0.01)).min(1.)
                }
                false => w.0 * left / least,
            })
            .collect();
        let whole = widths.iter().sum::<f32>() + SIDE * 2. * columns as f32;
        let left = self.x + (self.wide - whole) * self.align;
        let rows: Vec<Vec<Vec<Vec<Bit>>>> = cells
            .into_iter()
            .map(|row| {
                let fill = |(cell, wide): (Vec<Bit>, &f32)| self.fill(cell, *wide);
                row.into_iter().zip(&widths).map(fill).collect()
            })
            .collect();
        let tall = |l: &Self, row: &[Vec<Vec<Bit>>], i: usize| {
            let of = |cell: &Vec<Vec<Bit>>| cell.get(i).map_or(0., |b| l.height(b, line));
            row.iter().map(of).fold(0., f32::max)
        };
        let height = |l: &Self, row: &[Vec<Vec<Bit>>]| {
            let count = row.iter().map(Vec::len).max().unwrap_or(0).max(1);
            (0..count)
                .map(|i| tall(l, row, i).max(line * 0.6))
                .sum::<f32>()
                + PAD * 2.
        };
        self.space(8.);
        let first = height(self, &rows[0]);
        let second = rows.get(1).map_or(0., |r| height(self, r).min(200.));
        self.begin(first + second);
        self.settle_sign();
        for (i, row) in rows.iter().enumerate() {
            let own = height(self, row);
            let count = row.iter().map(Vec::len).max().unwrap_or(0).max(1);
            let notes: Vec<_> = row
                .iter()
                .flatten()
                .flat_map(|l| self.notes_of(l))
                .collect();
            let foot: f32 = notes.iter().map(|n| n.1).sum();
            let page = self.pages.len();
            self.need(own.min(self.room()) + foot + if foot > 0. { 14. } else { 0. });
            self.foot.extend(notes);
            let head = self.pages.len() > page && i > 1 && first < self.room() / 3.;
            let start = if head { 0 } else { i };
            for (i, row) in [start, i]
                .into_iter()
                .skip(!head as usize)
                .map(|i| (i, &rows[i]))
            {
                self.y += PAD;
                let count = if i == 0 {
                    row.iter().map(Vec::len).max().unwrap_or(1).max(1)
                } else {
                    count
                };
                for n in 0..count {
                    let tall = tall(self, row, n).max(line * 0.6);
                    self.need(tall);
                    let mut x = left;
                    for ((cell, wide), align) in row.iter().zip(&widths).zip(&table.aligns) {
                        let align = match align {
                            Align::None | Align::Left => 0.,
                            Align::Center => 0.5,
                            Align::Right => 1.,
                        };
                        if let Some(bits) = cell.get(n) {
                            self.draw(bits, x + SIDE, self.y, *wide, align, tall);
                        }
                        x += wide + SIDE * 2.;
                    }
                    self.y += tall;
                }
                self.y += PAD;
                let color = theme.text.opacity(if i == 0 { 0.34 } else { 0.13 });
                let area = Area::new(left, self.y - 0.6, whole, 0.6);
                self.marks.push(filled(area, 0., color));
            }
        }
        self.space(11.);
    }

    // ---- what is around the document

    fn contents(&mut self, before: usize) {
        self.y = self.top;
        (self.gap, self.fresh) = (0., true);
        let look = Look {
            family: Family::Heading,
            size: 18.5 * self.scale,
            bold: true,
            ..self.body()
        };
        let title = self.shape(&[Run::text(crate::lang::say!("Contents"))], look);
        self.lines(vec![title], 34. * self.scale);
        let headings = self.headings.clone();
        let least = headings.iter().map(|h| h.level).min().unwrap_or(1);
        let line = self.line(self.size()) * 1.12;
        for heading in headings.iter().filter(|h| h.level < least + 3) {
            let depth = heading.level - least;
            let indent = depth as f32 * 15.;
            let look = Look {
                bold: depth == 0,
                ..self.body()
            };
            let number = (heading.page + before + 1).to_string();
            let number = self.shape(&[Run::text(number)], self.body());
            let end: f32 = number.iter().map(|b| b.wide).sum();
            let bits = self.shape(&[Run::text(heading.text.trim())], look);
            let lines = self.fill(bits, self.wide - indent - 40.);
            self.need(line * lines.len() as f32);
            let top = self.y;
            for bits in &lines {
                self.draw(bits, self.x + indent, self.y, self.wide - indent, 0., line);
                self.y += line;
            }
            let last = lines.last().map_or(0., |l| l.iter().map(|b| b.wide).sum());
            let y = self.y - line;
            // Dots lead over to the number.
            let (from, to) = (self.x + indent + last + 6., self.x + self.wide - end - 6.);
            let color = self.set.theme.text.opacity(0.3);
            let mut x = (from / 5.).ceil() * 5.;
            while x < to {
                let area = Area::new(x, y + line / 2. + self.size() * 0.3, 0.9, 0.9);
                self.marks.push(filled(area, 0.45, color));
                x += 5.;
            }
            self.draw(&number, self.x, y, self.wide, 1., line);
            let area = Area::new(self.x, top, self.wide, self.y - top);
            let to = Rc::from(format!("#{}", heading.name));
            self.marks.push(Mark::Link(area, to));
        }
        self.turn();
    }

    /// The title over the pages, and their numbers under them.
    fn margins(&mut self) {
        let paper = self.set.paper;
        let look = Look {
            size: 8.5,
            color: self.set.theme.text.opacity(0.55),
            ..self.body()
        };
        let mut pages = std::mem::take(&mut self.pages);
        let title = self.shape(&[Run::text(self.doc.title.as_str())], look);
        let title = self.fill(title, self.wide * 0.8).into_iter().next();
        for (i, page) in pages.iter_mut().enumerate() {
            if self.set.header && i > 0 {
                let title = title.clone().unwrap_or_default();
                self.draw(&title, self.x, paper.margin / 2. - 7., self.wide, 0.5, 14.);
            }
            if self.set.numbers {
                let number = self.shape(&[Run::text((i + 1).to_string())], look);
                let y = paper.tall - paper.margin / 2. - 7.;
                self.draw(&number, self.x, y, self.wide, 0.5, 14.);
            }
            page.append(&mut self.marks);
        }
        self.pages = pages;
    }
}

/// Words set by the system: their picture, and its size.
fn picture_of(
    text: &str,
    size: f32,
    bold: bool,
    [r, g, b]: [u8; 3],
    decode: Decode,
) -> Option<(Rc<Media>, f32, f32)> {
    let (wide, tall) = (size * (text.chars().count() as f32 * 1.2 + 2.), size * 2.);
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{wide}\" height=\"{tall}\"><text \
         x=\"{size}\" y=\"{}\" font-size=\"{size}\" font-weight=\"{}\" \
         font-family=\"sans-serif\" fill=\"rgb({r},{g},{b})\">{}</text></svg>",
        size * 1.4,
        if bold { 700 } else { 400 },
        super::escaped(text)
    );
    let (w, h, pixels) = decode(&Media::new(svg.into_bytes())?)?;
    let (pixels, _) = pixels.as_chunks::<4>();
    let row = w as usize;
    let inked = |x: &usize| (0..h as usize).any(|y| pixels[y * row + x][3] > 8);
    let (first, last) = ((0..row).find(inked)?, (0..row).rfind(inked)?);
    let count = last + 1 - first;
    let mut own = Vec::with_capacity(count * h as usize * 4);
    for line in pixels.chunks_exact(row) {
        own.extend(line[first..=last].iter().flatten());
    }
    let media = Media {
        data: super::media::png(count as u32, h, &own),
        kind: "png",
        wide: count as f32,
        tall: h as f32,
        colors: None,
    };
    Some((Rc::new(media), count as f32 * wide / w as f32, tall))
}

impl Frame {
    fn none() -> Frame {
        Frame {
            at: 0,
            top: 0.,
            x: 0.,
            wide: 0.,
            fill: None,
            bar: None,
            pad: 0.,
            round: 0.,
        }
    }
}

fn filled(area: Area, round: f32, color: Hsla) -> Mark {
    Mark::Shape {
        steps: rounded(area, round),
        fill: Some(color),
        stroke: None,
    }
}

fn rounded(area: Area, round: f32) -> Vec<Step> {
    let spot = |x: f32, y: f32| Spot { x, y };
    let (x, y, r, b) = (area.x, area.y, area.x + area.w, area.y + area.h);
    let c = round.min(area.w / 2.).min(area.h / 2.).max(0.);
    if c < 0.05 {
        return vec![
            Step::Move(spot(x, y)),
            Step::Line(spot(r, y)),
            Step::Line(spot(r, b)),
            Step::Line(spot(x, b)),
            Step::Close,
        ];
    }
    let k = c * 0.4477;
    vec![
        Step::Move(spot(x + c, y)),
        Step::Line(spot(r - c, y)),
        Step::Curve(spot(r - k, y), spot(r, y + k), spot(r, y + c)),
        Step::Line(spot(r, b - c)),
        Step::Curve(spot(r, b - k), spot(r - k, b), spot(r - c, b)),
        Step::Line(spot(x + c, b)),
        Step::Curve(spot(x + k, b), spot(x, b - k), spot(x, b - c)),
        Step::Line(spot(x, y + c)),
        Step::Curve(spot(x, y + k), spot(x + k, y), spot(x + c, y)),
        Step::Close,
    ]
}

fn moved(mark: Mark, dx: f32, dy: f32) -> Mark {
    let spot = |s: Spot| Spot {
        x: s.x + dx,
        y: s.y + dy,
    };
    let area = |a: Area| Area {
        x: a.x + dx,
        y: a.y + dy,
        ..a
    };
    match mark {
        Mark::Text {
            face,
            size,
            color,
            x,
            y,
            glyphs,
        } => Mark::Text {
            face,
            size,
            color,
            x: x + dx,
            y: y + dy,
            glyphs,
        },
        Mark::Shape {
            steps,
            fill,
            stroke,
        } => {
            let step = |step| match step {
                Step::Move(a) => Step::Move(spot(a)),
                Step::Line(a) => Step::Line(spot(a)),
                Step::Curve(a, b, c) => Step::Curve(spot(a), spot(b), spot(c)),
                Step::Close => Step::Close,
            };
            Mark::Shape {
                steps: steps.into_iter().map(step).collect(),
                fill,
                stroke,
            }
        }
        Mark::Picture(media, a) => Mark::Picture(media, area(a)),
        Mark::Link(a, to) => Mark::Link(area(a), to),
    }
}

/// Cuts a word where it no longer fits: what does, and the rest. `all` takes at least a
/// letter, so that it goes on.
fn cut(bit: Bit, wide: f32, all: bool) -> (Option<Bit>, Option<Bit>) {
    let Content::Glyphs(face, glyphs) = &bit.ink else {
        return match all {
            true => (Some(bit), None),
            false => (None, Some(bit)),
        };
    };
    let fits = glyphs.iter().skip(1).take_while(|g| g.1 <= wide).count();
    let at = fits.max(all as usize);
    if at == 0 {
        return (None, Some(bit));
    }
    if at >= glyphs.len() {
        return (Some(bit), None);
    }
    let x = glyphs[at].1;
    let rest = glyphs[at..]
        .iter()
        .map(|(g, gx, c)| (*g, gx - x, *c))
        .collect();
    let first = Bit {
        ink: Content::Glyphs(*face, glyphs[..at].to_vec()),
        wide: x,
        ..bit.clone()
    };
    let rest = Bit {
        ink: Content::Glyphs(*face, rest),
        wide: bit.wide - x,
        ..bit
    };
    (Some(first), Some(rest))
}

/// What letters are to one who fills lines.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Space,
    Word,
    /// A line can end after any of these.
    Alone,
    /// Read from right to left.
    Back,
    /// How these look depends on those beside them.
    Shaped,
    /// Emoji.
    Sign,
}

impl Kind {
    fn of(c: char) -> Kind {
        match c as u32 {
            0x20 | 0x9 | 0x2000..=0x200A | 0x3000 => Kind::Space,
            0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFC => Kind::Back,
            0x900..=0xDFF | 0xE00..=0xFFF | 0x1000..=0x109F | 0x1780..=0x17FF => Kind::Shaped,
            0x1F000..=0x1FBFF | 0x2705 | 0x274C | 0x2728 | 0x2B50 | 0x26A1 | 0x2614 | 0x2615 => {
                Kind::Sign
            }
            0x2E80..=0x2FFF
            | 0x3001..=0xA4CF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF
            | 0x20000..=0x3FFFF => Kind::Alone,
            _ => Kind::Word,
        }
    }
}

/// Whether a line can end after a letter in a word.
fn ends_here(c: char) -> bool {
    matches!(c, '-' | '–' | '—' | '/' | '\u{200B}' | '\u{AD}')
}
