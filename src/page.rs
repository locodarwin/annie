//! The document as a column of items: a line each in source mode, and a block or a line of
//! code each on the rendered page. Every line of the document belongs to one item, so any
//! place in it is somewhere on the page.

use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, Bounds, ContentMask, Corners, FontStyle, FontWeight, Hsla, Pixels, Point, SharedString,
    UnderlineStyle, Window, fill, point, px, size,
};

use crate::buffer::Edit;
use crate::md::{Align, Block, Flow, Inline, Kind, Line, Markdown, Span as Mark, cells, inlines};
use crate::text::{Content, Look, Span, TextLayout, shape};
use crate::theme::{self, Theme};

/// How a view shows its document.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Source,
    /// The rendered page, where the markdown shows only around the cursor.
    Live,
    /// The rendered page, with no cursor.
    Reading,
}

pub const LINE: Pixels = px(25.);
const SOURCE: Pixels = px(14.5);
const PROSE: Pixels = px(16.5);
const PROSE_LINE: Pixels = px(27.);
const CODE: Pixels = px(14.);
const CODE_LINE: Pixels = px(22.);
/// Between blocks: what a blank line is on the page.
const BLANK: Pixels = px(19.);
/// How far a list or a quote stands in.
const STEP: f32 = 27.;

pub struct Item {
    pub src: Range<usize>,
    /// As laid out, or a guess.
    pub height: Pixels,
    pub laid: Option<Rc<Laid>>,
    pub leaf: Option<Rc<Leaf>>,
}

/// What is known of an item on the rendered page before it is laid out.
pub struct Leaf {
    kind: LeafKind,
    /// The block, with places from the start of its top-level block, which is this far
    /// before the item. (After it, if the item starts with space.)
    block: Option<Rc<Block>>,
    base: isize,
    indent: f32,
    /// Where the bars of quotes are, and whether each begins here.
    bars: Vec<(f32, bool)>,
    markers: Vec<Marker>,
    above: f32,
    quoted: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum LeafKind {
    Blank,
    Flow,
    Rule,
    Fence,
    FenceEnd,
    /// A line of code: which one, and whether it is the first or the last with no fence.
    Code {
        line: usize,
        first: bool,
        last: bool,
    },
    Table,
    /// Source that shows as it is, dimmed.
    Raw,
    /// The line that front matter folds up behind.
    Front {
        open: bool,
    },
    Hidden,
}

#[derive(Clone)]
struct Marker {
    /// In the document.
    src: Range<usize>,
    x: f32,
    what: Sign,
}

#[derive(Clone)]
enum Sign {
    Bullet(usize),
    Number(String),
    Check { src: Range<usize>, ticked: bool },
    Note(String),
}

/// What a click on something that isn't text does.
#[derive(Clone, Debug, PartialEq)]
pub enum Hot {
    /// A checkbox; the place of its brackets, from the item's start.
    Check {
        src: Range<usize>,
        ticked: bool,
    },
    FrontMatter,
}

pub struct Part {
    pub at: Point<Pixels>,
    pub text: TextLayout,
    /// Whether it is the document's text, rather than a label.
    own: bool,
}

struct Quad {
    area: Bounds<Pixels>,
    color: Hsla,
    corners: Corners<Pixels>,
    border: Option<Hsla>,
}

/// An item as it is on the screen, from its own top left. Places are from the item's
/// start, so that it keeps when the document changes before it.
pub struct Laid {
    pub height: Pixels,
    pub width: Pixels,
    /// How much of a wide block doesn't fit.
    pub over: Pixels,
    parts: Vec<Part>,
    quads: Vec<Quad>,
    pub hot: Vec<(Bounds<Pixels>, Hot)>,
    pub links: Vec<(Range<usize>, String)>,
    /// It scrolls sideways within this area, together with what has the same number.
    pub wide: Option<(Bounds<Pixels>, isize)>,
}

impl Laid {
    /// Where the wide block it is of starts, for an item that starts here.
    pub fn block(&self, start: usize) -> usize {
        self.wide
            .map_or(start, |(_, block)| (start as isize + block) as usize)
    }

    fn own(&self) -> impl Iterator<Item = &Part> {
        self.parts.iter().filter(|p| p.own)
    }

    fn part(&self, offset: usize) -> Option<&Part> {
        let before = self.own().filter(|p| p.text.src.start <= offset).last();
        before.or(self.own().next())
    }

    pub fn caret(&self, offset: usize) -> (Point<Pixels>, Pixels) {
        match self.part(offset) {
            Some(part) => {
                let (at, tall) = part.text.caret(offset);
                (part.at + at, tall)
            }
            None => (point(px(0.), px(0.)), self.height.min(LINE)),
        }
    }

    pub fn shows(&self, offset: usize) -> bool {
        self.own().any(|p| p.text.shows(offset))
    }

    pub fn row_start(&self, offset: usize) -> usize {
        self.part(offset).map_or(0, |p| p.text.row_start(offset))
    }

    pub fn row_end(&self, offset: usize) -> usize {
        self.part(offset).map_or(offset, |p| p.text.row_end(offset))
    }

    pub fn hit(&self, at: Point<Pixels>) -> usize {
        let away =
            |at: Pixels, from: Pixels, to: Pixels| f32::from((from - at).max(at - to).max(px(0.)));
        let far = |p: &&Part| {
            let y = away(at.y, p.at.y, p.at.y + p.text.height);
            let x = away(at.x, p.at.x, p.at.x + p.text.width);
            y * 1000. + x
        };
        let near = self.own().min_by(|a, b| far(a).total_cmp(&far(b)));
        near.map_or(0, |p| p.text.hit(at - p.at))
    }

    /// The link under a point.
    pub fn link_at(&self, at: Point<Pixels>) -> Option<&str> {
        let offset = self.own().find_map(|p| p.text.under(at - p.at))?;
        let link = self.links.iter().find(|(src, _)| src.contains(&offset));
        link.map(|(_, url)| url.as_str())
    }

    pub fn hot_at(&self, at: Point<Pixels>) -> Option<&Hot> {
        self.hot
            .iter()
            .find(|(area, _)| area.contains(&at))
            .map(|(_, hot)| hot)
    }

    pub fn boxes(&self, range: &Range<usize>) -> Vec<Bounds<Pixels>> {
        let mut boxes = Vec::new();
        for part in self.own() {
            for mut area in part.text.boxes(range) {
                area.origin += part.at;
                boxes.push(area);
            }
        }
        boxes
    }

    pub fn paint_under(&self, origin: Point<Pixels>, window: &mut Window) {
        for quad in &self.quads {
            let mut area = quad.area;
            area.origin += origin;
            let mut shape = fill(area, quad.color).corner_radii(quad.corners);
            if let Some(color) = quad.border {
                shape = shape.border_widths(px(1.5)).border_color(color);
            }
            window.paint_quad(shape);
        }
    }

    pub fn paint(
        &self,
        origin: Point<Pixels>,
        aside: Pixels,
        clip: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for part in &self.parts {
            match self.wide.filter(|_| part.own) {
                None => part.text.paint(origin + part.at, clip, window, cx),
                Some((mut area, _)) => {
                    area.origin += origin;
                    let at = origin + part.at - point(aside, px(0.));
                    let mask = ContentMask {
                        bounds: area.intersect(&clip),
                    };
                    window.with_content_mask(Some(mask), |window| {
                        part.text.paint(at, clip, window, cx)
                    });
                }
            }
        }
    }
}

// ---- from blocks to items

struct Frame {
    src: Range<usize>,
    indent: f32,
    bar: Option<f32>,
}

struct Flatten<'a> {
    text: &'a str,
    out: Vec<Item>,
    /// The start of the first line that is in no item yet.
    at: usize,
    base: usize,
    frames: Vec<Frame>,
    markers: Vec<Marker>,
    reading: bool,
    front: bool,
    column: f32,
}

/// The items for what is between `from` and `to`, which are starts of top-level blocks or
/// the document's ends.
pub fn items(
    text: &str,
    markdown: &Markdown,
    region: Range<usize>,
    mode: Mode,
    front: bool,
    column: Pixels,
) -> Vec<Item> {
    let mut flatten = Flatten {
        text,
        out: Vec::new(),
        at: region.start,
        base: region.start,
        frames: Vec::new(),
        markers: Vec::new(),
        reading: mode == Mode::Reading,
        front,
        column: column.into(),
    };
    let first = markdown.tops.partition_point(|t| t.start < region.start);
    for top in markdown.tops[first..]
        .iter()
        .take_while(|t| t.start < region.end)
    {
        flatten.base = top.start;
        flatten.block(&top.block, 0., 0);
    }
    flatten.base = flatten.at;
    let last = region.end == text.len();
    while flatten.at < region.end || last && flatten.at <= text.len() {
        flatten.blank();
    }
    flatten.out
}

impl Flatten<'_> {
    /// Where the line that a place is in ends, and where the next one starts. There is one
    /// after the last, past the end.
    fn line(&self, at: usize) -> (usize, usize) {
        let newline = self.text[at..].find('\n').map(|i| at + i);
        let end = newline.unwrap_or(self.text.len());
        let end = end - self.text[at..end].ends_with('\r') as usize;
        (end, newline.map_or(self.text.len() + 1, |i| i + 1))
    }

    fn item(&mut self, kind: LeafKind, block: Option<Rc<Block>>, indent: f32, until: usize) {
        let start = self.at;
        let (end, next) = self.line(until.max(start));
        self.at = next;
        let markers: Vec<Marker> = self
            .markers
            .extract_if(.., |m| m.src.start <= end)
            .collect();
        let bars = self
            .frames
            .iter()
            .filter(|f| f.src.start <= end && start < f.src.end);
        let bars: Vec<(f32, bool)> = bars
            .filter_map(|f| Some((f.bar?, f.src.start >= start)))
            .collect();
        let before = self.out.last().and_then(|i| i.leaf.as_ref());
        let apart = before.is_none_or(|l| matches!(l.kind, LeafKind::Blank | LeafKind::Hidden));
        let level = match block.as_ref().map(|b| &b.kind) {
            Some(Kind::Heading { level, .. }) => *level,
            _ => 0,
        };
        let after_heading = before
            .and_then(|l| l.block.as_ref())
            .is_some_and(|b| matches!(b.kind, Kind::Heading { .. }));
        let above = match kind {
            LeafKind::Flow if level > 0 && (start > 0) => match level {
                1 | 2 => 16.,
                _ => 8.,
            },
            _ if apart => 0.,
            LeafKind::Flow if after_heading => 6.,
            LeafKind::Flow if !markers.is_empty() => 5.,
            LeafKind::Flow => 9.,
            LeafKind::Fence | LeafKind::Table | LeafKind::Code { first: true, .. } => 10.,
            _ => 0.,
        };
        // A run of blank lines is one on the page.
        let kind = match kind {
            LeafKind::Blank if self.reading && markers.is_empty() && (apart || start == 0) => {
                LeafKind::Hidden
            }
            kind => kind,
        };
        let leaf = Leaf {
            kind,
            block,
            base: self.base as isize - start as isize,
            indent,
            quoted: !bars.is_empty(),
            bars,
            markers,
            above,
        };
        self.out.push(Item {
            src: start..end,
            height: leaf.guess(end - start, self.column),
            laid: None,
            leaf: Some(Rc::new(leaf)),
        });
    }

    fn blank(&mut self) {
        let start = self.at;
        let (end, _) = self.line(start);
        let frame = self
            .frames
            .iter()
            .rfind(|f| f.src.start <= end && start < f.src.end);
        let indent = frame.map_or(0., |f| f.indent);
        self.item(LeafKind::Blank, None, indent, start);
    }

    /// Makes items of the lines before the one that a place is in.
    fn up_to(&mut self, at: usize) {
        while self.at <= self.text.len() && self.line(self.at).1 <= at {
            self.blank();
        }
    }

    fn frame(&mut self, block: &Block, indent: f32, bar: Option<f32>, depth: usize) {
        let src = self.base + block.src.start..self.base + block.src.end;
        self.frames.push(Frame {
            src: src.clone(),
            indent,
            bar,
        });
        for child in &block.children {
            self.block(child, indent, depth);
        }
        // With nothing in it, it is its marks alone.
        self.up_to(src.start);
        if self.at <= src.start {
            self.blank();
        }
        self.frames.pop();
    }

    fn block(&mut self, block: &Block, indent: f32, depth: usize) {
        let start = self.base + block.src.start;
        let leaf = || Some(Rc::new(block.clone()));
        let end = self.base + block.src.end;
        match &block.kind {
            Kind::Paragraph | Kind::Heading { .. } => {
                self.up_to(start);
                self.item(LeafKind::Flow, leaf(), indent, end);
            }
            Kind::Rule => {
                self.up_to(start);
                self.item(LeafKind::Rule, None, indent, start);
            }
            Kind::Table { .. } => {
                self.up_to(start);
                self.item(LeafKind::Table, leaf(), indent, end);
            }
            Kind::Code { info, closed } => {
                let shared = leaf();
                let count = block.lines.len();
                for (i, line) in block.lines.iter().enumerate() {
                    let at = self.base + line.src.start;
                    self.up_to(at);
                    let kind = match info {
                        Some(_) if i == 0 => LeafKind::Fence,
                        Some(_) if *closed && i + 1 == count => LeafKind::FenceEnd,
                        _ => LeafKind::Code {
                            line: i,
                            first: i == 0,
                            last: i + 1 == count,
                        },
                    };
                    self.item(kind, shared.clone(), indent, at);
                }
            }
            Kind::Html | Kind::Definition => {
                let hide = self.reading && block.kind == Kind::Definition;
                for line in &block.lines {
                    let at = self.base + line.src.start;
                    self.up_to(at);
                    let kind = if hide {
                        LeafKind::Hidden
                    } else {
                        LeafKind::Raw
                    };
                    self.item(kind, None, indent, at);
                }
            }
            Kind::FrontMatter => {
                for (i, line) in block.lines.iter().enumerate() {
                    let kind = match i {
                        0 => LeafKind::Front { open: self.front },
                        _ if self.front => LeafKind::Raw,
                        _ => LeafKind::Hidden,
                    };
                    self.item(kind, None, indent, self.base + line.src.start);
                }
            }
            Kind::Quote => self.frame(block, indent + 22., Some(indent), depth),
            Kind::List { start, .. } => {
                for (i, item) in block.children.iter().enumerate() {
                    let Kind::Item { mark, task } = &item.kind else {
                        continue;
                    };
                    let at = |r: &Range<usize>| self.base + r.start..self.base + r.end;
                    let what = match (task, start) {
                        (Some((src, ticked)), _) => Sign::Check {
                            src: at(src),
                            ticked: *ticked,
                        },
                        (None, Some(n)) => {
                            let sign = self.text[at(mark)].chars().next_back().unwrap_or('.');
                            Sign::Number(format!("{}{sign}", n + i as u64))
                        }
                        (None, None) => Sign::Bullet(depth),
                    };
                    let x = indent + STEP;
                    self.markers.push(Marker {
                        src: at(mark),
                        x,
                        what,
                    });
                    self.frame(item, x, None, depth + 1);
                }
            }
            Kind::Item { .. } => {}
            Kind::Footnote { label } => {
                let src = self.base + label.start..self.base + label.end;
                let name = self.text[src.start + 2..src.end - 1].to_owned();
                let x = indent + STEP;
                self.markers.push(Marker {
                    src,
                    x,
                    what: Sign::Note(name),
                });
                self.frame(block, x, None, depth);
            }
        }
    }
}

impl Leaf {
    /// About how tall it will be.
    fn guess(&self, len: usize, column: f32) -> Pixels {
        let room = (column - self.indent).max(80.);
        let rows = |each: f32| (len as f32 * each / room).ceil().max(1.);
        px(self.above)
            + match self.kind {
                LeafKind::Blank if self.markers.is_empty() => BLANK,
                LeafKind::Blank => PROSE_LINE,
                LeafKind::Flow => PROSE_LINE * rows(8.2),
                LeafKind::Rule => px(30.),
                LeafKind::Fence => px(28.),
                LeafKind::FenceEnd => px(12.),
                LeafKind::Code { .. } => CODE_LINE,
                LeafKind::Table => {
                    let lines = self.block.as_ref().map_or(2, |b| b.lines.len());
                    px(38.) * (lines - 1) as f32
                }
                LeafKind::Raw | LeafKind::Front { .. } => px(21.),
                LeafKind::Hidden => px(0.),
            }
    }
}

// ---- from items to what is painted

/// What laying out an item needs to know besides the item.
pub struct Setting<'a> {
    pub text: &'a str,
    pub markdown: &'a Markdown,
    pub theme: &'a Theme,
    pub column: Pixels,
    /// Source lines wrap.
    pub wrap: bool,
    /// Where the cursor is, if markdown shows around it.
    pub open: Option<usize>,
    pub window: &'a Window,
}

impl Setting<'_> {
    fn look(&self, font: gpui::Font, size: Pixels, color: Hsla) -> Look {
        Look {
            font,
            size,
            color,
            back: None,
            underline: None,
            strike: false,
            raise: px(0.),
        }
    }

    pub fn lay(&self, item: &Item) -> Laid {
        let mut page = Layout {
            set: self,
            start: item.src.start,
            open: self
                .open
                .filter(|o| (item.src.start..=item.src.end).contains(o)),
            laid: Laid {
                height: px(0.),
                width: px(0.),
                over: px(0.),
                parts: Vec::new(),
                quads: Vec::new(),
                hot: Vec::new(),
                links: Vec::new(),
                wide: None,
            },
        };
        match &item.leaf {
            None => page.source(item.src.clone()),
            Some(leaf) => page.leaf(leaf, item.src.clone()),
        }
        page.laid
    }
}

struct Layout<'a> {
    set: &'a Setting<'a>,
    start: usize,
    open: Option<usize>,
    laid: Laid,
}

impl Layout<'_> {
    /// A stretch of the document as spans, from the item's start.
    fn plain(&self, src: Range<usize>, look: &Look, out: &mut Vec<Span>) {
        let mut at = src.start - self.start;
        for (i, part) in self.set.text[src].split('\t').enumerate() {
            if i > 0 {
                out.push(Span {
                    content: Content::Tab,
                    src: at..at + 1,
                    look: look.clone(),
                });
                at += 1;
            }
            if !part.is_empty() {
                out.push(Span {
                    content: Content::Text(part.to_owned().into()),
                    src: at..at + part.len(),
                    look: look.clone(),
                });
                at += part.len();
            }
        }
    }

    fn part(
        &mut self,
        spans: &[Span],
        src: Range<usize>,
        look: &Look,
        line: Pixels,
        width: Option<Pixels>,
        at: Point<Pixels>,
    ) -> Pixels {
        let src = src.start - self.start..src.end - self.start;
        let text = TextLayout::new(spans, src, look, line, width, self.set.window);
        let height = text.height;
        self.laid.width = self.laid.width.max(at.x + text.width);
        self.laid.parts.push(Part {
            at,
            text,
            own: true,
        });
        height
    }

    /// Something said on the page that isn't in the document, with its right edge at `x`
    /// or its left.
    fn label(&mut self, text: &str, look: &Look, line: Pixels, x: Pixels, right: bool, y: Pixels) {
        let spans = [Span {
            content: Content::Instead(text.to_owned().into()),
            src: 0..0,
            look: look.clone(),
        }];
        let text = TextLayout::new(&spans, 0..0, look, line, None, self.set.window);
        let x = if right { x - text.width } else { x };
        self.laid.parts.push(Part {
            at: point(x, y),
            text,
            own: false,
        });
    }

    fn quad(&mut self, area: Bounds<Pixels>, color: Hsla, corners: Corners<Pixels>) {
        self.laid.quads.push(Quad {
            area,
            color,
            corners,
            border: None,
        });
    }

    fn source(&mut self, src: Range<usize>) {
        let set = self.set;
        let look = set.look(theme::mono(), SOURCE, set.theme.text);
        let styles = Colors::of(set, src.clone());
        let mut ends: Vec<usize> = styles.iter().flat_map(|(r, _)| [r.start, r.end]).collect();
        ends.push(src.end);
        ends.sort_unstable();
        ends.dedup();
        let mut spans = Vec::new();
        let mut from = src.start;
        for to in ends {
            if to <= from || to > src.end {
                continue;
            }
            let mut look = look.clone();
            for (_, change) in styles
                .iter()
                .filter(|(r, _)| r.start <= from && r.end >= to)
            {
                change(&mut look);
            }
            self.plain(from..to, &look, &mut spans);
            from = to;
        }
        let width = set.wrap.then_some(set.column);
        self.laid.height = self.part(&spans, src, &look, LINE, width, point(px(0.), px(0.)));
    }

    fn leaf(&mut self, leaf: &Leaf, src: Range<usize>) {
        let set = self.set;
        let base = (self.start as isize + leaf.base) as usize;
        let above = px(leaf.above);
        let x = px(leaf.indent);
        let height = match leaf.kind {
            LeafKind::Hidden => return,
            LeafKind::Blank => self.blank(leaf, src),
            LeafKind::Flow => self.flow(leaf, base, src),
            LeafKind::Rule => match self.open {
                Some(_) => self.raw(src, x, above, PROSE_LINE),
                None => {
                    let middle = above + px(13.);
                    let area = Bounds::new(point(x, middle), size(set.column - x, px(1.5)));
                    self.quad(area, set.theme.text.opacity(0.16), Corners::default());
                    PROSE_LINE
                }
            },
            LeafKind::Fence | LeafKind::FenceEnd | LeafKind::Code { .. } => {
                self.code(leaf, base, src)
            }
            LeafKind::Table => self.table(leaf, base),
            LeafKind::Raw => self.raw(src, x, above, px(21.)),
            LeafKind::Front { open } => {
                let look = set.look(theme::prose(), px(12.), set.theme.muted);
                if self.open.is_some() {
                    self.raw(src, x, above, px(22.));
                } else {
                    let sign = if open { "▾" } else { "▸" };
                    self.label(
                        &format!("{sign}  Front matter"),
                        &look,
                        px(22.),
                        x,
                        false,
                        above,
                    );
                    let area = Bounds::new(point(x, above), size(px(120.), px(22.)));
                    self.laid.hot.push((area, Hot::FrontMatter));
                }
                px(22.)
            }
        };
        self.laid.height = above + height;
        for (bar, begins) in &leaf.bars {
            let from = if *begins { above } else { px(0.) };
            let tall = self.laid.height - from;
            let area = Bounds::new(point(px(*bar), from), size(px(3.), tall));
            let color = set.theme.accent.opacity(0.45);
            self.quad(area, color, Corners::default());
        }
    }

    /// Source that shows as it is, but stands back.
    fn raw(&mut self, src: Range<usize>, x: Pixels, y: Pixels, line: Pixels) -> Pixels {
        let look = self.set.look(theme::mono(), px(13.), self.set.theme.muted);
        let mut spans = Vec::new();
        self.plain(src.clone(), &look, &mut spans);
        let width = Some(self.set.column - x);
        self.part(&spans, src, &look, line, width, point(x, y))
    }

    /// The marks before a line's text, out to its left, while the cursor is there. False if
    /// there is nothing to show.
    fn prefix(
        &mut self,
        src: Range<usize>,
        base: &Look,
        line: Pixels,
        x: Pixels,
        y: Pixels,
    ) -> bool {
        if self.open.is_none() || self.set.text[src.clone()].trim().is_empty() {
            return false;
        }
        let look = self.set.look(theme::mono(), px(13.), self.set.theme.muted);
        let mut spans = Vec::new();
        self.plain(src.clone(), &look, &mut spans);
        let own = src.start - self.start..src.end - self.start;
        let text = TextLayout::new(&spans, own, base, line, None, self.set.window);
        let at = point(x - text.width, y);
        self.laid.parts.push(Part {
            at,
            text,
            own: true,
        });
        true
    }

    fn markers(&mut self, leaf: &Leaf, line: Pixels, y: Pixels) {
        let theme = self.set.theme;
        for marker in &leaf.markers {
            let x = px(marker.x);
            let middle = y + line / 2.;
            match &marker.what {
                Sign::Bullet(depth) => {
                    let wide = px(if *depth == 0 { 6. } else { 5. });
                    let at = point(x - px(15.), (middle - wide / 2.).round());
                    let area = Bounds::new(at, size(wide, wide));
                    let color = theme.text.opacity(0.55);
                    let round = Corners::all(if depth % 3 == 2 { px(1.) } else { wide / 2. });
                    match depth % 3 {
                        1 => self.laid.quads.push(Quad {
                            area,
                            color: theme.background.opacity(0.),
                            corners: round,
                            border: Some(color),
                        }),
                        _ => self.quad(area, color, round),
                    }
                }
                Sign::Number(text) => {
                    let look = self.set.look(theme::prose(), PROSE, theme.muted);
                    self.label(text, &look, line, x - px(8.), true, y);
                }
                Sign::Note(name) => {
                    let look = self.set.look(theme::prose(), px(12.5), theme.accent);
                    self.label(name, &look, line, x - px(8.), true, y);
                }
                Sign::Check { src, ticked } => {
                    let wide = px(16.);
                    let at = point(x - px(23.), middle - wide / 2.);
                    let area = Bounds::new(at, size(wide, wide));
                    let round = Corners::all(px(4.5));
                    match ticked {
                        true => {
                            self.quad(area, theme.accent, round);
                            let mut look =
                                self.set.look(theme::prose(), px(11.5), theme.background);
                            look.font.weight = FontWeight::SEMIBOLD;
                            let check = shape("✓".into(), &look, self.set.window);
                            let left = at.x + (wide - check.width) / 2.;
                            self.label("✓", &look, wide, left, false, at.y);
                        }
                        false => self.laid.quads.push(Quad {
                            area,
                            color: theme.background,
                            corners: round,
                            border: Some(theme.text.opacity(0.35)),
                        }),
                    }
                    let src = src.start - self.start..src.end - self.start;
                    let hot = Hot::Check {
                        src,
                        ticked: *ticked,
                    };
                    self.laid.hot.push((area.dilate(px(4.)), hot));
                }
            }
        }
    }

    fn blank(&mut self, leaf: &Leaf, src: Range<usize>) -> Pixels {
        let look = self.set.look(theme::prose(), PROSE, self.set.theme.text);
        let line = if leaf.markers.is_empty() {
            BLANK
        } else {
            PROSE_LINE
        };
        let (x, y) = (px(leaf.indent), px(leaf.above));
        // The marks end at the last thing that isn't space, and one space after it.
        let text = &self.set.text[src.clone()];
        let mut marks = text.trim_end_matches([' ', '\t']).len();
        marks += text[marks..].starts_with(' ') as usize * (marks > 0) as usize;
        let middle = src.start + marks;
        let line = match marks > 0 && self.open.is_some() {
            true => line.max(px(22.)),
            false => line,
        };
        if !self.prefix(src.start..middle, &look, line, x, y) {
            self.markers(leaf, line, y);
        }
        let mut spans = Vec::new();
        self.plain(middle..src.end, &look, &mut spans);
        let width = Some(self.set.column - x);
        self.part(&spans, middle..src.end, &look, line, width, point(x, y))
    }

    fn flow(&mut self, leaf: &Leaf, base: usize, src: Range<usize>) -> Pixels {
        let set = self.set;
        let block = leaf.block.as_ref().expect("text has a block");
        let mut look = set.look(theme::prose(), PROSE, set.theme.text);
        let mut line = PROSE_LINE;
        let mut lines: &[Line] = &block.lines;
        if let Kind::Heading { level, underlined } = block.kind {
            let (tall, space) = match level {
                1 => (29., 39.),
                2 => (23., 32.),
                3 => (19.5, 28.),
                4 => (17., 27.),
                _ => (15., 25.),
            };
            (look.size, line) = (px(tall), px(space));
            look = look.bold();
            if level >= 5 {
                look.color = set.theme.muted;
            }
            lines = &lines[..lines.len() - underlined as usize];
        } else if leaf.quoted {
            look.color = set.theme.text.opacity(0.78);
        }
        let ticked = |m: &Marker| matches!(m.what, Sign::Check { ticked: true, .. });
        if leaf.markers.last().is_some_and(ticked) {
            look.color = set.theme.muted;
        }

        let text = base + lines[0].src.start;
        let (x, y) = (px(leaf.indent), px(leaf.above));
        if !self.prefix(src.start..text, &look, line, x, y) {
            self.markers(leaf, line, y);
        }
        let flow = Flow::new(set.text, base, lines);
        let mut spans = Vec::new();
        self.inlines(&inlines(&flow, &set.markdown.refs), &look, &mut spans);

        // What is after the text: the space being typed, or a heading's closing marks.
        let end = flow.src(flow.text.len()).max(text);
        let last = base + lines[lines.len() - 1].src.end;
        let last = set.text[last..]
            .find('\n')
            .map_or(set.text.len(), |i| last + i)
            .min(src.end);
        if end < last {
            let rest = &set.text[end..last];
            let marks = self.open.is_some() && !rest.trim().is_empty();
            if marks || rest.trim().is_empty() {
                let look = if marks {
                    self.mark(&look)
                } else {
                    look.clone()
                };
                self.plain(end..last, &look, &mut spans);
            }
        }
        if last < src.end && self.open.is_some() {
            let look = self.mark(&look);
            let under = set.text[last..].find('\n').map_or(last, |i| last + i + 1);
            spans.push(Span {
                content: Content::Break,
                src: last - self.start..under - self.start,
                look: look.clone(),
            });
            self.plain(under..src.end, &look, &mut spans);
        }
        let width = Some(set.column - x);
        self.part(&spans, text..src.end, &look, line, width, point(x, y))
    }

    /// How the marks around text look, where they show.
    fn mark(&self, look: &Look) -> Look {
        Look {
            color: self.set.theme.text.opacity(0.42),
            back: None,
            underline: None,
            strike: false,
            ..look.clone()
        }
    }

    fn inlines(&mut self, nodes: &[Inline], look: &Look, out: &mut Vec<Span>) {
        nodes.iter().for_each(|n| self.inline(n, look, out));
    }

    fn room(&self, at: usize, look: &Look, out: &mut Vec<Span>) {
        out.push(Span {
            content: Content::Room(px(3.)),
            src: at - self.start..at - self.start,
            look: look.clone(),
        });
    }

    /// Text in place of a stretch of the document.
    fn instead(
        &self,
        text: impl Into<SharedString>,
        src: &Range<usize>,
        look: &Look,
        out: &mut Vec<Span>,
    ) {
        out.push(Span {
            content: Content::Instead(text.into()),
            src: src.start - self.start..src.end - self.start,
            look: look.clone(),
        });
    }

    fn inline(&mut self, node: &Inline, look: &Look, out: &mut Vec<Span>) {
        let theme = self.set.theme;
        let shown = self
            .open
            .is_some_and(|o| (node.src.start..=node.src.end).contains(&o));
        let mark = self.mark(look);
        let mut inner = look.clone();
        let mut link = None;
        match &node.span {
            Mark::Text => return self.plain(node.src.clone(), look, out),
            Mark::Instead(_) if shown => return self.plain(node.src.clone(), &mark, out),
            Mark::Instead(text) => return self.instead(text.clone(), &node.src, look, out),
            Mark::Break { hard: false } => return self.instead(" ", &node.src, look, out),
            Mark::Break { hard: true } => {
                out.push(Span {
                    content: Content::Break,
                    src: node.src.start - self.start..node.src.end - self.start,
                    look: look.clone(),
                });
                return;
            }
            Mark::Emphasis => inner.font.style = FontStyle::Italic,
            Mark::Strong => inner = inner.bold(),
            Mark::Strike => inner.strike = true,
            Mark::Code | Mark::Math { .. } => {
                inner.font = theme::mono();
                inner.size = look.size * 0.88;
                inner.font.weight = look.font.weight;
                match node.span {
                    Mark::Code => inner.back = Some(theme.text.opacity(0.07)),
                    _ => inner.color = theme.magenta,
                }
            }
            Mark::Html => {
                inner.font = theme::mono();
                inner.size = look.size * 0.85;
                inner.color = theme.muted;
            }
            Mark::Link(target) => link = Some(target.url.clone()),
            Mark::Auto(url) => link = Some(url.clone()),
            Mark::Wiki { target, .. } => link = Some(target.clone()),
            Mark::Image(target) => {
                inner.color = theme.muted;
                inner.back = Some(theme.text.opacity(0.06));
                if !shown {
                    let mut words = String::new();
                    crate::html::words(self.set.text, &node.children, &mut words);
                    let name = if words.is_empty() {
                        &target.url
                    } else {
                        &words
                    };
                    return self.instead(format!("Picture: {name}"), &node.src, &inner, out);
                }
            }
            Mark::Note(label) => {
                inner.color = theme.accent;
                if !shown {
                    inner.size = look.size * 0.72;
                    inner.raise = look.size * 0.36;
                    return self.instead(label.clone(), &node.src, &inner, out);
                }
                return self.plain(node.src.clone(), &inner, out);
            }
        }
        if let Some(url) = link {
            inner.color = theme.accent;
            inner.underline = Some(UnderlineStyle {
                thickness: px(1.),
                color: Some(theme.accent.opacity(0.4)),
                wavy: false,
            });
            let src = node.src.start - self.start..node.src.end - self.start;
            // With no words for it, it shows where it leads.
            if node.open == node.close && !shown {
                self.instead(url.clone(), &node.src, &inner, out);
            }
            self.laid.links.push((src, url));
        }
        if shown {
            self.plain(node.src.start..node.open, &mark, out);
        }
        // The box around code stands clear of the words beside it.
        let boxed = inner.back.is_some();
        if boxed {
            self.room(node.open, look, out);
        }
        match node.children.is_empty() {
            true if node.open < node.close => self.plain(node.open..node.close, &inner, out),
            _ => self.inlines(&node.children, &inner, out),
        }
        if boxed {
            self.room(node.close, look, out);
        }
        if shown {
            self.plain(node.close..node.src.end, &mark, out);
        }
    }

    fn code(&mut self, leaf: &Leaf, base: usize, src: Range<usize>) -> Pixels {
        let set = self.set;
        let block = leaf.block.as_ref().expect("code has a block");
        let (x, y) = (px(leaf.indent), px(leaf.above));
        let inside = x + px(16.);
        let muted = set.look(theme::mono(), px(12.5), set.theme.muted);
        let (mut top, mut bottom) = (false, false);
        let height = match leaf.kind {
            LeafKind::Fence => {
                top = true;
                bottom = block.lines.len() == 1;
                let info = match &block.kind {
                    Kind::Code {
                        info: Some(info), ..
                    } => &set.text[base + info.start..base + info.end],
                    _ => "",
                };
                let text = base + block.lines[0].src.start;
                if self.open.is_some() {
                    let mut spans = Vec::new();
                    self.plain(text..src.end, &muted, &mut spans);
                    self.part(
                        &spans,
                        text..src.end,
                        &muted,
                        px(28.),
                        None,
                        point(inside, y),
                    );
                    px(28.)
                } else if info.is_empty() {
                    px(14.)
                } else {
                    let look = set.look(theme::prose(), px(11.5), set.theme.muted);
                    let name = info.split_whitespace().next().unwrap_or("").to_owned();
                    self.label(&name, &look, px(28.), inside, false, y);
                    px(28.)
                }
            }
            LeafKind::FenceEnd => {
                bottom = true;
                if self.open.is_some() {
                    let text = base + block.lines[block.lines.len() - 1].src.start;
                    let mut spans = Vec::new();
                    self.plain(text..src.end, &muted, &mut spans);
                    self.part(
                        &spans,
                        text..src.end,
                        &muted,
                        px(26.),
                        None,
                        point(inside, y),
                    );
                    px(26.)
                } else {
                    px(14.)
                }
            }
            LeafKind::Code { line, first, last } => {
                (top, bottom) = (first, last);
                let line = &block.lines[line];
                let text = base + line.src.start;
                let look = set.look(theme::mono(), CODE, set.theme.text);
                let mut spans = Vec::new();
                if line.pad > 0 {
                    self.instead(" ".repeat(line.pad), &(text..text), &look, &mut spans);
                }
                self.plain(text..src.end, &look, &mut spans);
                let pad = if first { px(12.) } else { px(0.) };
                let at = point(inside, y + pad);
                self.part(&spans, text..src.end, &look, CODE_LINE, None, at);
                let area = Bounds::new(
                    point(x + px(1.), y),
                    size(set.column - x - px(2.), CODE_LINE + pad),
                );
                let group = leaf.base + block.src.start as isize;
                self.laid.over = (self.laid.width + px(16.) - set.column).max(px(0.));
                self.laid.wide = Some((area, group));
                CODE_LINE + pad + if last { px(12.) } else { px(0.) }
            }
            _ => px(0.),
        };
        let round = |on: bool| if on { px(8.) } else { px(0.) };
        let corners = Corners {
            top_left: round(top),
            top_right: round(top),
            bottom_left: round(bottom),
            bottom_right: round(bottom),
        };
        let area = Bounds::new(point(x, y), size(set.column - x, height));
        self.quad(area, set.theme.panel, corners);
        height
    }

    fn table(&mut self, leaf: &Leaf, base: usize) -> Pixels {
        let set = self.set;
        let block = leaf.block.as_ref().expect("a table has a block");
        let Kind::Table { aligns } = &block.kind else {
            return px(0.);
        };
        let (left, mut y) = (px(leaf.indent), px(leaf.above));
        let (beside, over) = (px(13.), px(7.));
        let look = set.look(theme::prose(), px(15.), set.theme.text);
        let line = px(23.);

        // Every cell's text, and how wide it would like to be.
        let mut rows: Vec<Vec<(Range<usize>, Vec<Span>)>> = Vec::new();
        let mut wants = vec![40f32; aligns.len()];
        for (i, row) in block.lines.iter().enumerate().filter(|(i, _)| *i != 1) {
            let at = base + row.src.start;
            let text = &set.text[at..base + row.src.end];
            let look = if i == 0 {
                look.clone().bold()
            } else {
                look.clone()
            };
            let mut out = Vec::new();
            for (column, cell) in cells(text).into_iter().take(aligns.len()).enumerate() {
                let src = at + cell.start..at + cell.end;
                let flow = Flow::cell(set.text, src.clone());
                let mut spans = Vec::new();
                self.inlines(&inlines(&flow, &set.markdown.refs), &look, &mut spans);
                let own = src.start - self.start..src.end - self.start;
                let whole = TextLayout::new(&spans, own, &look, line, None, set.window);
                wants[column] = wants[column].max(f32::from(whole.width) + 1.);
                out.push((src, spans));
            }
            rows.push(out);
        }

        // Wide columns give way until all of them fit, down to a width that still reads.
        let room = f32::from(set.column - left) - f32::from(beside) * 2. * aligns.len() as f32;
        let mut widths = wants.clone();
        if wants.iter().sum::<f32>() > room {
            let (mut most, mut few) = (room, wants.len() as f32);
            let mut sorted = wants.clone();
            sorted.sort_by(f32::total_cmp);
            for want in sorted {
                if want > most / few {
                    break;
                }
                most -= want;
                few -= 1.;
            }
            let share = (most / few.max(1.)).max(110.);
            widths.iter_mut().for_each(|w| *w = w.min(share));
        }
        let whole = widths.iter().sum::<f32>() + f32::from(beside) * 2. * aligns.len() as f32;
        let whole = px(whole);

        let top = y;
        let count = rows.len();
        for (i, row) in rows.into_iter().enumerate() {
            let mut x = left;
            let mut tall = line;
            for (column, (src, spans)) in row.into_iter().enumerate() {
                let width = px(widths[column]);
                let look = if i == 0 {
                    look.clone().bold()
                } else {
                    look.clone()
                };
                let at = point(x + beside, y + over);
                let height = self.part(&spans, src, &look, line, Some(width), at);
                let part = self
                    .laid
                    .parts
                    .last_mut()
                    .expect("the cell was just laid out");
                let spare = width - part.text.width;
                part.at.x += match aligns[column] {
                    Align::Right => spare,
                    Align::Center => spare / 2.,
                    _ => px(0.),
                };
                tall = tall.max(height);
                x += width + beside * 2.;
            }
            y += tall + over * 2.;
            if i + 1 < count {
                let shade = if i == 0 { 0.28 } else { 0.1 };
                let shown = whole.min(set.column - left);
                let area = Bounds::new(point(left, y), size(shown, px(1.)));
                self.quad(area, set.theme.text.opacity(shade), Corners::default());
                y += px(1.);
            }
        }
        self.laid.over = (whole - (set.column - left)).max(px(0.));
        if self.laid.over > px(0.) {
            let area = Bounds::new(point(left, top), size(set.column - left, y - top));
            self.laid.wide = Some((area, leaf.base + block.src.start as isize));
        }
        y - px(leaf.above)
    }
}

/// Which of a view's items are of a stretch that was parsed again. `last` is whether that
/// goes to the document's end, where there can be a line with nothing in it.
pub fn replaced(items: &[Item], region: Edit, last: bool) -> Range<usize> {
    let first = items.partition_point(|i| i.src.start < region.at);
    let end = items.partition_point(|i| i.src.start < region.at + region.old);
    first..if last { items.len() } else { end }
}

// ---- the colors of source

type Change = Box<dyn Fn(&mut Look)>;

/// What makes one line of source look like what it says.
struct Colors<'a> {
    set: &'a Setting<'a>,
    line: Range<usize>,
    out: Vec<(Range<usize>, Change)>,
}

fn color(color: Hsla) -> Change {
    Box::new(move |look| look.color = color)
}

impl Colors<'_> {
    fn of(set: &Setting, line: Range<usize>) -> Vec<(Range<usize>, Change)> {
        let mut colors = Colors {
            set,
            line: line.clone(),
            out: Vec::new(),
        };
        if let Some(top) = set.markdown.tops.get(set.markdown.top_at(line.start)) {
            colors.block(&top.block, top.start);
        }
        colors.out
    }

    fn add(&mut self, src: Range<usize>, change: Change) {
        if src.start < self.line.end && src.end > self.line.start {
            self.out.push((src, change));
        }
    }

    fn block(&mut self, block: &Block, base: usize) {
        let theme = self.set.theme;
        let muted = theme.muted;
        let src = base + block.src.start..base + block.src.end;
        if src.start > self.line.end || src.end < self.line.start {
            return;
        }
        let whole = self.line.clone();
        let here = block.lines.iter().position(|l| {
            let at = base + l.src.start;
            whole.contains(&at) || at == whole.end
        });
        // What is before the text on its line are the marks of what it is in.
        if let Some(line) = here {
            let text = base + block.lines[line].src.start;
            self.add(whole.start..text, color(theme.accent));
        }
        match &block.kind {
            Kind::Paragraph => self.flow(&block.lines, base),
            Kind::Heading { .. } => {
                let ink = theme.accent;
                self.add(
                    whole.clone(),
                    Box::new(move |look| {
                        look.color = ink;
                        look.font.weight = FontWeight::BOLD;
                    }),
                );
                self.flow(&block.lines, base);
            }
            Kind::Rule => self.add(src, color(theme.accent)),
            Kind::Code { info, .. } => {
                let fence = here.is_some_and(|i| {
                    let own = block.code();
                    info.is_some() && !own.iter().any(|l| *l == block.lines[i])
                });
                let ink = if fence { muted } else { theme.green };
                self.add(whole, color(ink));
            }
            Kind::Html => self.add(whole, color(theme.cyan)),
            Kind::FrontMatter => self.add(whole, color(muted)),
            Kind::Definition => self.add(whole, color(theme.blue)),
            Kind::Table { .. } => {
                let Some(row) = here else { return };
                let text = &self.set.text[whole.clone()];
                if row == 1 {
                    return self.add(whole, color(muted));
                }
                for (i, _) in text.match_indices('|') {
                    let at = whole.start + i;
                    self.add(at..at + 1, color(muted));
                }
                let from = base + block.lines[row].src.start;
                let to = base + block.lines[row].src.end;
                for cell in cells(&self.set.text[from..to]) {
                    let flow = Flow::cell(self.set.text, from + cell.start..from + cell.end);
                    self.inlines(&inlines(&flow, &self.set.markdown.refs));
                }
            }
            Kind::Item { mark, .. } => {
                let mark = base + mark.start..base + mark.end;
                self.add(mark, color(theme.accent));
                block.children.iter().for_each(|b| self.block(b, base));
            }
            Kind::Footnote { label } => {
                let label = base + label.start..base + label.end + 1;
                self.add(label, color(theme.accent));
                block.children.iter().for_each(|b| self.block(b, base));
            }
            Kind::Quote | Kind::List { .. } => {
                let text = &self.set.text[whole.clone()];
                if text.trim_start().starts_with('>') {
                    let mark = whole.start + text.len() - text.trim_start().len();
                    self.add(mark..mark + 1, color(theme.accent));
                }
                block.children.iter().for_each(|b| self.block(b, base))
            }
        }
    }

    fn flow(&mut self, lines: &[Line], base: usize) {
        let flow = Flow::new(self.set.text, base, lines);
        self.inlines(&inlines(&flow, &self.set.markdown.refs));
    }

    fn inlines(&mut self, nodes: &[Inline]) {
        let theme = self.set.theme;
        for node in nodes {
            if node.src.end <= self.line.start {
                continue;
            }
            if node.src.start >= self.line.end {
                break;
            }
            let change: Change = match &node.span {
                Mark::Text | Mark::Break { hard: false } => continue,
                Mark::Instead(_) | Mark::Break { .. } => color(theme.orange),
                Mark::Code => color(theme.green),
                Mark::Math { .. } => color(theme.magenta),
                Mark::Html => color(theme.cyan),
                Mark::Emphasis => Box::new(|look| look.font.style = FontStyle::Italic),
                Mark::Strong => Box::new(|look| look.font.weight = FontWeight::BOLD),
                Mark::Strike => Box::new(|look| look.strike = true),
                Mark::Link(_) | Mark::Image(_) | Mark::Auto(_) | Mark::Wiki { .. } => {
                    color(theme.blue)
                }
                Mark::Note(_) => color(theme.accent),
            };
            self.add(node.src.clone(), change);
            if node.open > node.src.start {
                let marks = color(theme.muted);
                self.add(node.src.start..node.open, marks);
            }
            if node.close < node.src.end {
                self.add(node.close..node.src.end, color(theme.muted));
            }
            self.inlines(&node.children);
        }
    }
}
