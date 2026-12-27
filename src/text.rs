//! Lays out styled text in rows, and knows which byte of the document each letter came
//! from. Every mode shows its text through this: a cursor, a click and a selection only
//! ever deal in places in the document.

use std::ops::Range;

use gpui::{
    App, Bounds, Font, FontWeight, Hsla, Pixels, Point, ShapedLine, SharedString, Size,
    StrikethroughStyle, TextAlign, TextRun, UnderlineStyle, Window, point, px, size,
};

use crate::theme;
use crate::unicode;

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub font: Font,
    pub size: Pixels,
    pub color: Hsla,
    /// A box behind it, as inline code has.
    pub back: Option<Hsla>,
    pub underline: Option<UnderlineStyle>,
    pub strike: bool,
    /// How far above the line it sits, as a footnote's number does.
    pub raise: Pixels,
}

impl Look {
    pub fn bold(mut self) -> Self {
        self.font.weight = FontWeight::SEMIBOLD;
        self
    }
}

#[derive(Clone, Debug)]
pub enum Content {
    /// The document's own bytes, as they are.
    Text(SharedString),
    /// Something shown in place of what the document says, such as `&` for `&amp;`. The
    /// cursor goes before it or after it.
    Instead(SharedString),
    /// Room with nothing in it.
    Room(Pixels),
    /// A color, shown beside where it is written.
    Swatch(Hsla),
    /// Something that stands on the line, and its number.
    Thing(Size<Pixels>, usize),
    Tab,
    /// A new row, whatever room is left.
    Break,
}

#[derive(Clone, Debug)]
pub struct Span {
    pub content: Content,
    pub src: Range<usize>,
    pub look: Look,
}

/// A piece of one row.
pub struct Piece {
    pub x: Pixels,
    pub width: Pixels,
    pub src: Range<usize>,
    /// Where each byte of the text starts, from the piece's left, when they are the
    /// document's bytes.
    at: Vec<f32>,
    line: Option<ShapedLine>,
    swatch: Option<Hsla>,
    back: Option<Hsla>,
    rise: Pixels,
}

pub struct Row {
    pub y: Pixels,
    pub height: Pixels,
    pub pieces: Vec<Piece>,
    pub src: Range<usize>,
    /// Where the End key goes: before the space the row was broken at.
    end: usize,
}

pub struct TextLayout {
    pub rows: Vec<Row>,
    pub src: Range<usize>,
    pub width: Pixels,
    pub height: Pixels,
    line_height: Pixels,
    /// Where the things in it are.
    pub things: Vec<(usize, Bounds<Pixels>)>,
}

/// Longer spans are shaped in parts of about this many bytes, so that a letter typed into
/// a very long line doesn't shape all of it again.
const PART: usize = 512;

struct Shaped {
    line: ShapedLine,
    text: SharedString,
    at: Vec<f32>,
    span: usize,
    /// Where it starts in the span's text.
    from: usize,
}

/// A stretch with no place to break inside it.
struct Atom {
    shaped: usize,
    range: Range<usize>,
    width: f32,
    /// How much of the width is space at its end.
    space: f32,
}

fn wide(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x2FFF | 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0x1F300..=0x1FAFF)
}

/// Whether a row may end between `a` and `b`.
fn breaks(a: char, b: char) -> bool {
    match (a, b) {
        (_, ' ' | '\u{3000}') => false,
        (' ' | '\u{200B}' | '\u{3000}', _) => true,
        (_, '、' | '。' | '，' | '」' | '』' | '）' | '！' | '？' | '\u{200D}' | '\u{FE0F}') => {
            false
        }
        ('\u{200D}' | '「' | '『' | '（', _) => false,
        ('-' | '–' | '—' | '/', b) => b.is_alphanumeric(),
        (a, b) => wide(a) || wide(b),
    }
}

/// Where each byte of a shaped line starts. Letters shaped as one, such as `fi`, share
/// its width between them.
fn places(line: &ShapedLine, text: &str) -> Vec<f32> {
    let mut at = vec![f32::NAN; text.len() + 1];
    for run in &line.runs {
        for glyph in run.glyphs.iter() {
            let x = f32::from(glyph.position.x);
            let place = &mut at[glyph.index];
            *place = if place.is_nan() { x } else { place.min(x) };
        }
    }
    if !text.is_empty() && at[0].is_nan() {
        at[0] = 0.;
    }
    at[text.len()] = f32::from(line.width);
    let mut from = 0;
    while from < text.len() {
        let mut to = from + 1;
        while at[to].is_nan() {
            to += 1;
        }
        if to - from > 1 {
            let letters = text[from..to].chars().count().max(1) as f32;
            let step = (at[to] - at[from]) / letters;
            for (n, (i, c)) in text[from..to].char_indices().enumerate() {
                for byte in i..i + c.len_utf8() {
                    at[from + byte] = at[from] + step * n as f32;
                }
            }
        }
        from = to;
    }
    at
}

pub fn shape(text: SharedString, look: &Look, window: &Window) -> ShapedLine {
    let run = TextRun {
        len: text.len(),
        font: look.font.clone(),
        color: look.color,
        background_color: None,
        underline: look.underline,
        strikethrough: look.strike.then(|| StrikethroughStyle {
            thickness: px(1.),
            color: Some(look.color.opacity(0.7)),
        }),
    };
    window
        .text_system()
        .shape_line(text, look.size, &[run], None)
}

/// A piece of the row being filled.
enum Part {
    Text {
        shaped: usize,
        range: Range<usize>,
        x: f32,
    },
    Other(Piece),
}

struct Builder<'a> {
    spans: &'a [Span],
    shaped: Vec<Shaped>,
    line_height: Pixels,
    /// How far below the top of a row its letters stand.
    level: Pixels,
    limit: f32,
    x: f32,
    parts: Vec<Part>,
    word: Vec<Atom>,
    start: usize,
    rows: Vec<Row>,
    width: f32,
    height: Pixels,
    /// The ones in the row so far, by where each starts.
    standing: Vec<(usize, f32, Size<Pixels>)>,
    things: Vec<(usize, Bounds<Pixels>)>,
}

fn baseline(line: &ShapedLine, line_height: Pixels) -> Pixels {
    (line_height - line.ascent - line.descent) / 2. + line.ascent
}

impl Builder<'_> {
    /// The bytes of the document that part of a shaped text stands for.
    fn source(&self, shaped: usize, range: &Range<usize>) -> Range<usize> {
        let s = &self.shaped[shaped];
        let span = &self.spans[s.span];
        match span.content {
            Content::Text(_) => {
                let from = span.src.start + s.from;
                from + range.start..from + range.end
            }
            _ => span.src.clone(),
        }
    }

    fn piece(&self, part: Part) -> Piece {
        let (shaped, range, x) = match part {
            Part::Text { shaped, range, x } => (shaped, range, x),
            Part::Other(piece) => return piece,
        };
        let s = &self.shaped[shaped];
        let look = &self.spans[s.span].look;
        let line = match range == (0..s.text.len()) {
            true => s.line.clone(),
            false => s.line.split_at(range.end).0.split_at(range.start).1,
        };
        let left = s.at[range.start];
        let own = matches!(self.spans[s.span].content, Content::Text(_));
        Piece {
            x: px(x),
            width: px(s.at[range.end] - left),
            src: self.source(shaped, &range),
            at: match own {
                true => s.at[range.start..=range.end]
                    .iter()
                    .map(|p| p - left)
                    .collect(),
                false => Vec::new(),
            },
            rise: self.level - baseline(&line, self.line_height) - look.raise,
            line: Some(line),
            back: look.back,
            swatch: None,
        }
    }

    /// Ends the row; the next one starts with `next`.
    fn finish(&mut self, next: usize, end: usize) {
        let parts = std::mem::take(&mut self.parts);
        let pieces: Vec<Piece> = parts.into_iter().map(|p| self.piece(p)).collect();
        let mut height = self.line_height;
        let under = self.line_height - self.level;
        for (_, _, thing) in &self.standing {
            height = height.max(thing.height + under + px(4.));
        }
        for (number, x, thing) in self.standing.drain(..) {
            let y = self.height + height - under - thing.height;
            self.things
                .push((number, Bounds::new(point(px(x), y), thing)));
        }
        self.rows.push(Row {
            y: self.height,
            height,
            pieces,
            src: self.start..next,
            end,
        });
        self.height += height;
        self.width = self.width.max(self.x);
        (self.x, self.start) = (0., next);
    }

    fn push(&mut self, shaped: usize, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        let at = &self.shaped[shaped].at;
        let width = at[range.end] - at[range.start];
        match self.parts.last_mut() {
            Some(Part::Text {
                shaped: s,
                range: last,
                ..
            }) if *s == shaped && last.end == range.start => last.end = range.end,
            _ => self.parts.push(Part::Text {
                shaped,
                range,
                x: self.x,
            }),
        }
        self.x += width;
    }

    /// Puts the word so far in this row, or in the next if it doesn't fit.
    fn place(&mut self) {
        let whole: f32 = self.word.iter().map(|a| a.width).sum();
        let ink = whole - self.word.last().map_or(0., |a| a.space);
        if self.x + ink > self.limit
            && self.x > 0.
            && let Some(first) = self.word.first()
        {
            let at = self.source(first.shaped, &first.range).start;
            // End goes before the space the row was broken at.
            let space = match self.parts.last() {
                Some(Part::Text { shaped, range, .. }) => {
                    let own = self.source(*shaped, range).end == at;
                    own && self.shaped[*shaped].text[..range.end].ends_with(' ')
                }
                _ => false,
            };
            self.finish(at, at - space as usize);
        }
        for atom in std::mem::take(&mut self.word) {
            let mut range = atom.range.clone();
            // A word wider than a whole row is cut where the row ends.
            loop {
                let s = &self.shaped[atom.shaped];
                let from = s.at[range.start];
                if self.x + s.at[range.end] - from - atom.space <= self.limit {
                    break;
                }
                let mut cut = range.start;
                loop {
                    let next = unicode::next(&s.text, cut).min(range.end);
                    if self.x + s.at[next] - from > self.limit || next == range.end {
                        break;
                    }
                    cut = next;
                }
                if cut == range.start {
                    if self.x > 0. {
                        let at = self.source(atom.shaped, &range).start;
                        self.finish(at, at);
                        continue;
                    }
                    cut = unicode::next(&s.text, cut).min(range.end);
                }
                if cut == range.end {
                    break;
                }
                let last = cut - unicode::prev(&s.text, cut);
                self.push(atom.shaped, range.start..cut);
                let at = self.source(atom.shaped, &(cut..range.end)).start;
                let own = self.source(atom.shaped, &(range.start..cut)).end == at;
                self.finish(at, if own { at - last } else { at });
                range.start = cut;
            }
            self.push(atom.shaped, range);
        }
    }

    /// One that is wider than the row gets smaller.
    fn thing(&mut self, mut thing: Size<Pixels>, number: usize, src: Range<usize>) {
        if self.x > 0. && self.x + f32::from(thing.width) > self.limit {
            self.finish(src.start, src.start);
        }
        if f32::from(thing.width) > self.limit {
            thing.height *= self.limit / f32::from(thing.width);
            thing.width = px(self.limit);
        }
        self.standing.push((number, self.x, thing));
        self.room(thing.width.into(), src);
    }

    fn room(&mut self, width: f32, src: Range<usize>) {
        self.parts.push(Part::Other(Piece {
            x: px(self.x),
            width: px(width),
            src,
            at: Vec::new(),
            line: None,
            swatch: None,
            back: None,
            rise: px(0.),
        }));
        self.x += width;
    }
}

impl TextLayout {
    /// `src` is the whole stretch of the document this stands for, and `base` how plain
    /// text looks here, which sets where the letters of a row stand.
    pub fn new(
        spans: &[Span],
        src: Range<usize>,
        base: &Look,
        line_height: Pixels,
        width: Option<Pixels>,
        window: &Window,
    ) -> TextLayout {
        let mut shaped: Vec<Shaped> = Vec::new();
        for (index, span) in spans.iter().enumerate() {
            let (Content::Text(text) | Content::Instead(text)) = &span.content else {
                continue;
            };
            let mut from = 0;
            while from < text.len() {
                let mut to = text.len();
                if to - from > PART * 3 / 2 {
                    let near = text.floor_char_boundary(from + PART);
                    to = text[from..near].rfind(' ').map_or(near, |i| from + i + 1);
                }
                let part: SharedString = match to - from == text.len() {
                    true => text.clone(),
                    false => text[from..to].to_owned().into(),
                };
                let line = shape(part.clone(), &span.look, window);
                shaped.push(Shaped {
                    at: places(&line, &part),
                    line,
                    text: part,
                    span: index,
                    from,
                });
                from = to;
            }
        }
        let mut b = Builder {
            spans,
            shaped,
            line_height,
            level: baseline(&shape("x".into(), base, window), line_height),
            limit: width.map_or(f32::INFINITY, |w| f32::from(w).max(40.)),
            x: 0.,
            parts: Vec::new(),
            word: Vec::new(),
            start: src.start,
            rows: Vec::new(),
            width: 0.,
            height: px(0.),
            standing: Vec::new(),
            things: Vec::new(),
        };

        let (mut next, mut last) = (0, ' ');
        for (index, span) in spans.iter().enumerate() {
            match &span.content {
                Content::Text(_) | Content::Instead(_) => {
                    while b.shaped.get(next).is_some_and(|s| s.span == index) {
                        let text = b.shaped[next].text.clone();
                        let mut from = 0;
                        for (i, c) in text.char_indices() {
                            if breaks(last, c) {
                                if i > from {
                                    b.word.push(atom(&b.shaped[next], next, from..i));
                                    from = i;
                                }
                                b.place();
                            }
                            last = c;
                        }
                        if from < text.len() {
                            b.word.push(atom(&b.shaped[next], next, from..text.len()));
                        }
                        next += 1;
                    }
                    continue;
                }
                Content::Room(width) => {
                    b.place();
                    b.room((*width).into(), span.src.clone());
                }
                Content::Thing(size, number) => {
                    b.place();
                    b.thing(*size, *number, span.src.clone());
                }
                Content::Swatch(color) => {
                    b.place();
                    b.room(f32::from(span.look.size) * SWATCH, span.src.clone());
                    if let Some(Part::Other(piece)) = b.parts.last_mut() {
                        (piece.swatch, piece.back) = (Some(*color), span.look.back);
                    }
                }
                Content::Tab => {
                    b.place();
                    let stop =
                        f32::from(shape(" ".repeat(theme::tab()).into(), &span.look, window).width)
                            .max(1.);
                    let to = ((b.x / stop + 0.05).floor() + 1.) * stop;
                    b.room(to - b.x, span.src.clone());
                }
                Content::Break => {
                    b.place();
                    b.finish(span.src.end, span.src.start);
                }
            }
            last = ' ';
        }
        b.place();
        b.finish(src.end, src.end);
        TextLayout {
            rows: b.rows,
            src,
            width: px(b.width),
            height: b.height,
            line_height,
            things: b.things,
        }
    }

    /// Moves each row to the middle or the right of this width: a half or all of the room
    /// beside it goes before it.
    pub fn align(&mut self, width: Pixels, share: f32) {
        for row in &mut self.rows {
            let end = row.pieces.last().map_or(px(0.), |p| p.x + p.width);
            let by = ((width - end) * share).max(px(0.));
            row.pieces.iter_mut().for_each(|p| p.x += by);
            let own = |y: Pixels| y >= row.y && y < row.y + row.height;
            let things = self.things.iter_mut().filter(|(_, t)| own(t.origin.y));
            things.for_each(|(_, thing)| thing.origin.x += by);
        }
    }

    /// Where the cursor is drawn for a place in the document: its top, and its height.
    pub fn caret(&self, offset: usize) -> (Point<Pixels>, Pixels) {
        let mut best = None;
        'rows: for row in &self.rows {
            if best.is_some() && row.src.start > offset {
                break;
            }
            for piece in &row.pieces {
                if piece.src.start > offset {
                    // Hidden, just before this.
                    if best.is_none() || row.src.start <= offset {
                        best = best.or(Some((row, piece.x)));
                    }
                    break 'rows;
                }
                let x = match piece.at.get(offset - piece.src.start) {
                    Some(x) if offset <= piece.src.end => piece.x + px(*x),
                    None if offset == piece.src.start => piece.x,
                    _ => piece.x + piece.width,
                };
                best = Some((row, x));
                if piece.src.contains(&offset) {
                    break 'rows;
                }
            }
            if row.pieces.is_empty() && row.src.start <= offset {
                best = Some((row, px(0.)));
            }
        }
        let (row, x) = best.unwrap_or((&self.rows[0], px(0.)));
        let y = row.y + row.height - self.line_height;
        (point(x, y), self.line_height)
    }

    /// The place in the document nearest to a point.
    pub fn hit(&self, at: Point<Pixels>) -> usize {
        let row = self.rows.iter().find(|row| at.y < row.y + row.height);
        let row = row.or(self.rows.last()).expect("there is always a row");
        for piece in &row.pieces {
            if at.x >= piece.x + piece.width {
                continue;
            }
            let x = f32::from(at.x - piece.x);
            let Some(line) = piece.line.as_ref().filter(|_| !piece.at.is_empty()) else {
                return match x < f32::from(piece.width) / 2. {
                    true => piece.src.start,
                    false => piece.src.end,
                };
            };
            let (text, mut from) = (&line.text, 0);
            while from < text.len() {
                let to = unicode::next(text, from);
                if x < (piece.at[from] + piece.at[to]) / 2. {
                    break;
                }
                from = to;
            }
            return (piece.src.start + from).min(row.end.max(piece.src.start));
        }
        row.end
    }

    /// Whether the cursor shows at just this place, and not at one beside it.
    pub fn shows(&self, offset: usize) -> bool {
        let shows = |p: &Piece| match p.at.is_empty() {
            true => p.src.start == offset || p.src.end == offset,
            false => (p.src.start..=p.src.end).contains(&offset),
        };
        self.rows.iter().any(|row| match row.pieces.is_empty() {
            true => row.src.start == offset,
            false => row.pieces.iter().any(shows),
        })
    }

    /// The place of the letter right under a point, if there is one.
    pub fn under(&self, at: Point<Pixels>) -> Option<usize> {
        let row = self
            .rows
            .iter()
            .find(|r| at.y >= r.y && at.y < r.y + r.height)?;
        let piece = row
            .pieces
            .iter()
            .find(|p| at.x >= p.x && at.x < p.x + p.width)?;
        let x = f32::from(at.x - piece.x);
        let i = piece.at.iter().rposition(|p| *p <= x).unwrap_or(0);
        Some((piece.src.start + i).min(piece.src.end.saturating_sub(1)))
    }

    fn row_of(&self, offset: usize) -> &Row {
        let row = self.rows.iter().rev().find(|r| r.src.start <= offset);
        row.unwrap_or(&self.rows[0])
    }

    pub fn row_start(&self, offset: usize) -> usize {
        let row = self.row_of(offset);
        row.pieces.first().map_or(row.src.start, |p| p.src.start)
    }

    pub fn row_end(&self, offset: usize) -> usize {
        self.row_of(offset).end
    }

    /// The boxes that cover a stretch of the document.
    pub fn boxes(&self, range: &Range<usize>) -> Vec<Bounds<Pixels>> {
        let mut boxes: Vec<Bounds<Pixels>> = Vec::new();
        for row in &self.rows {
            let mut ends: Option<(Pixels, Pixels)> = None;
            for piece in &row.pieces {
                if piece.src.end <= range.start || piece.src.start >= range.end {
                    continue;
                }
                let x = |offset: usize| match piece.at.get(offset.saturating_sub(piece.src.start)) {
                    Some(x) if offset > piece.src.start => piece.x + px(*x),
                    None if offset > piece.src.start => piece.x + piece.width,
                    _ => piece.x,
                };
                let right = match range.end >= piece.src.end {
                    true => piece.x + piece.width,
                    false => x(range.end),
                };
                let left = x(range.start.max(piece.src.start));
                ends = Some(ends.map_or((left, right), |(l, r)| (l.min(left), r.max(right))));
            }
            if let Some((left, right)) = ends {
                boxes.push(Bounds::new(
                    point(left, row.y),
                    size(right - left, row.height),
                ));
            }
        }
        boxes
    }

    pub fn paint(
        &self,
        origin: Point<Pixels>,
        clip: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for row in &self.rows {
            let y = origin.y + row.y;
            if y > clip.bottom() || y + row.height < clip.top() {
                continue;
            }
            // Boxes behind text go around neighbors together.
            let mut i = 0;
            while i < row.pieces.len() {
                let Some(back) = row.pieces[i].back else {
                    i += 1;
                    continue;
                };
                let left = row.pieces[i].x;
                let mut right = left;
                while i < row.pieces.len() && row.pieces[i].back == Some(back) {
                    right = row.pieces[i].x + row.pieces[i].width;
                    i += 1;
                }
                let tall = self.line_height * 0.76;
                let top = y + row.height - self.line_height + (self.line_height - tall) / 2.;
                let area = Bounds::new(
                    point(origin.x + left - px(3.), top),
                    size(right - left + px(6.), tall),
                );
                window.paint_quad(gpui::fill(area, back).corner_radii(px(4.)));
            }
            for piece in &row.pieces {
                if let Some(color) = piece.swatch {
                    let wide = piece.width * 0.72;
                    let top = y + row.height - self.line_height + (self.line_height - wide) / 2.;
                    let area = Bounds::new(point(origin.x + piece.x, top), size(wide, wide));
                    // Seen even where it is the color of the page.
                    let edge = gpui::hsla(0., 0., 0.5, 0.45);
                    let quad = gpui::fill(area, color).corner_radii(wide * 0.22);
                    window.paint_quad(quad.border_widths(px(1.)).border_color(edge));
                }
                let Some(line) = &piece.line else { continue };
                let at = point(
                    origin.x + piece.x,
                    y + row.height - self.line_height + piece.rise,
                );
                let _ = line.paint(at, self.line_height, TextAlign::Left, None, window, cx);
            }
        }
    }
}

/// How wide a color's square is with the room after it, of the letters' size.
const SWATCH: f32 = 1.05;

fn atom(s: &Shaped, shaped: usize, range: Range<usize>) -> Atom {
    let ink = range.start + s.text[range.clone()].trim_end_matches(' ').len();
    Atom {
        shaped,
        width: s.at[range.end] - s.at[range.start],
        space: s.at[range.end] - s.at[ink],
        range,
    }
}
