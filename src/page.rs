//! The document as a column of items: a line each in source mode, and a block or a line of
//! code each on the rendered page. Every line of the document belongs to one item, so any
//! place in it is somewhere on the page.

pub mod diagram;
mod embed;
mod form;
mod html;
mod slide;

pub use form::Field;
pub use slide::{Slide, lay as lay_slide, slides};

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, Bounds, ContentMask, Corners, FontStyle, FontWeight, Hsla, ImageAssetLoader, Pixels,
    Point, RenderImage, Resource, SharedString, TransformationMatrix, UnderlineStyle, Window, fill,
    point, size,
};

use crate::buffer::Edit;
use crate::code::Tones;
use crate::colors;
use crate::embed::{Embed, Found};
use crate::file::Stamp;
use crate::lang::{say, text, word};
use crate::md::{
    Align, Block, Flow, Inline, Kind, Line, Markdown, Notes, Span as Mark, cells, inlines,
};
use crate::text::{Content, Look, Span, TextLayout, shape};
use crate::theme::{self, Theme, px};

/// How a view shows its document.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Source,
    /// The rendered page, where the markdown shows only around the cursor.
    Live,
    /// The rendered page, with no cursor.
    Reading,
}

/// The height of a line of source.
pub fn source_line() -> Pixels {
    theme::line(25.)
}
/// The thinnest line there is, at any size of the text.
const HAIR: Pixels = gpui::px(1.);
const SOURCE: f32 = 14.5;
const PROSE: f32 = 16.5;
const PROSE_LINE: f32 = 27.;
const CODE: f32 = 14.;
const CODE_LINE: f32 = 22.;
/// Between blocks: what a blank line is on the page.
const BLANK: f32 = 19.;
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
    bars: Vec<Bar>,
    markers: Vec<Marker>,
    above: f32,
    quoted: bool,
}

/// The bar beside a quote, or the box around a callout, which is a quote too.
#[derive(Clone, Copy)]
struct Bar {
    x: f32,
    begins: bool,
    ends: bool,
    callout: Option<Callout>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Callout {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

impl Callout {
    pub const ALL: [Callout; 5] = [
        Callout::Note,
        Callout::Tip,
        Callout::Important,
        Callout::Warning,
        Callout::Caution,
    ];

    /// In small letters.
    pub fn name(self) -> &'static str {
        ["note", "tip", "important", "warning", "caution"][self as usize]
    }

    /// What `[!NOTE] A title` begins, and how long the part in brackets is.
    pub fn of(line: &str) -> Option<(Callout, usize)> {
        let name = line.strip_prefix("[!")?;
        let len = name.find(']')?;
        let callout = match name[..len].to_lowercase().as_str() {
            "tip" | "hint" | "success" | "check" | "done" => Callout::Tip,
            "important" | "example" | "abstract" | "summary" => Callout::Important,
            "warning" | "attention" | "question" | "help" | "faq" => Callout::Warning,
            "caution" | "danger" | "error" | "bug" | "fail" | "failure" => Callout::Caution,
            name if name.chars().all(|c| c.is_alphanumeric() || c == '-') && len > 0 => {
                Callout::Note
            }
            _ => return None,
        };
        // Whether it folds, elsewhere.
        let sign = name[len + 1..].starts_with(['+', '-']) as usize;
        Some((callout, len + 3 + sign))
    }

    pub fn color(self, theme: &Theme) -> Hsla {
        match self {
            Callout::Note => theme.blue,
            Callout::Tip => theme.green,
            Callout::Important => theme.magenta,
            Callout::Warning => theme.yellow,
            Callout::Caution => theme.red,
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Callout::Note => "icons/note.svg",
            Callout::Tip => "icons/tip.svg",
            Callout::Important => "icons/important.svg",
            Callout::Warning => "icons/warning.svg",
            Callout::Caution => "icons/caution.svg",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum LeafKind {
    Blank,
    Flow,
    /// The first line of a callout.
    Title(Callout),
    Rule,
    /// The line above the footnotes at the end.
    Notes,
    Fence,
    FenceEnd,
    /// A line of code: which one, and whether it is the first or the last with no fence.
    Code {
        line: usize,
        first: bool,
        last: bool,
    },
    Table,
    /// Code that says what to draw.
    Diagram,
    /// Drawn, but for where the cursor is in it.
    Html,
    /// Source that shows as it is, dimmed.
    Raw,
    /// The line that front matter folds up behind.
    Front {
        open: bool,
    },
    /// A line of front matter in the form it unfolds to, and the one after them.
    Field,
    FieldEnd,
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
    /// A field of front matter that is true or false, by the place of what it says.
    Flip {
        src: Range<usize>,
        on: bool,
    },
    AddField,
    /// Copies the code under it.
    Copy,
    /// Goes back to where a footnote is used.
    Back(String),
    /// A link in a document that is embedded here.
    Link(String),
}

pub struct Part {
    pub at: Point<Pixels>,
    pub text: TextLayout,
    /// Whether it is the document's text, rather than a label.
    own: bool,
    /// Nothing of it shows outside this.
    clip: Option<Bounds<Pixels>>,
}

struct Quad {
    area: Bounds<Pixels>,
    color: Hsla,
    corners: Corners<Pixels>,
    border: Option<Hsla>,
}

/// A picture on the page.
#[derive(Clone)]
pub struct Shown {
    pub area: Bounds<Pixels>,
    pub picture: Arc<RenderImage>,
    pub url: String,
    /// What it is in the source, from the item's start, if it is this document's own.
    pub src: Option<Range<usize>>,
    /// Where it leads.
    pub link: Option<String>,
    /// How much of the room beside it is before it.
    pub share: f32,
    /// It is in a table that can scroll sideways.
    slides: bool,
}

impl Shown {
    fn paint(&self, origin: Point<Pixels>, window: &mut Window) {
        let area = Bounds::new(self.area.origin + origin, self.area.size);
        // Small ones, as in a line of text, are hardly round.
        let round = Corners::all(px(6.).min(area.size.height / 10.));
        let _ = window.paint_image(area, area, round, self.picture.clone(), 0, false);
    }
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
    icons: Vec<(Bounds<Pixels>, &'static str, Hsla)>,
    pub pictures: Vec<Shown>,
    pub drawings: Vec<diagram::Drawn>,
    pub hot: Vec<(Bounds<Pixels>, Hot)>,
    pub links: Vec<(Range<usize>, String)>,
    /// The cursor has no place to show in it.
    pub blind: bool,
    /// It scrolls sideways within this area, together with what has the same number.
    pub wide: Option<(Bounds<Pixels>, isize)>,
}

impl Laid {
    /// One that isn't shown.
    pub fn nothing() -> Self {
        Laid {
            height: px(0.),
            width: px(0.),
            over: px(0.),
            parts: Vec::new(),
            quads: Vec::new(),
            icons: Vec::new(),
            pictures: Vec::new(),
            drawings: Vec::new(),
            hot: Vec::new(),
            links: Vec::new(),
            wide: None,
            blind: false,
        }
    }

    /// How far left its text begins.
    pub fn edge(&self) -> Pixels {
        let lefts = self.own().map(|p| p.at.x);
        lefts.reduce(Pixels::min).unwrap_or(px(0.))
    }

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
            None => (point(px(0.), px(0.)), self.height.min(source_line())),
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

    /// The link under a point, and the point in it. The number of a footnote is so small
    /// that beside it is near enough.
    fn link(&self, at: Point<Pixels>) -> Option<(Point<Pixels>, &(Range<usize>, String))> {
        [0., -4., 4.].into_iter().find_map(|by| {
            let at = at + point(px(by), px(0.));
            let offset = self.own().find_map(|p| p.text.under(at - p.at))?;
            let link = self.links.iter().find(|(src, _)| src.contains(&offset))?;
            (by == 0. || link.1.starts_with("[^")).then_some((at, link))
        })
    }

    /// The place in the text right under a point.
    pub fn offset_at(&self, at: Point<Pixels>) -> Option<usize> {
        self.own().find_map(|p| p.text.under(at - p.at))
    }

    /// The link under a point.
    pub fn link_at(&self, at: Point<Pixels>) -> Option<&str> {
        self.link(at).map(|(_, (_, url))| url.as_str())
    }

    /// The part of a link that is under a point.
    pub fn link_box(&self, at: Point<Pixels>) -> Option<Bounds<Pixels>> {
        let (at, (src, _)) = self.link(at)?;
        self.boxes(src).into_iter().find(|area| area.contains(&at))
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

    pub fn paint_under(&self, origin: Point<Pixels>, window: &mut Window, cx: &App) {
        for quad in &self.quads {
            let mut area = quad.area;
            area.origin += origin;
            let mut shape = fill(area, quad.color).corner_radii(quad.corners);
            if let Some(color) = quad.border {
                shape = shape.border_widths(px(1.5).max(HAIR)).border_color(color);
            }
            window.paint_quad(shape);
        }
        for (area, icon, color) in &self.icons {
            let area = Bounds::new(area.origin + origin, area.size);
            let still = TransformationMatrix::unit();
            let _ = window.paint_svg(area, (*icon).into(), None, still, *color, cx);
        }
        let still = self.pictures.iter().filter(|p| !p.slides);
        still.for_each(|p| p.paint(origin, window));
    }

    pub fn paint(
        &self,
        origin: Point<Pixels>,
        aside: Pixels,
        clip: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some((mut area, _)) = self.wide {
            area.origin += origin;
            let bounds = area.intersect(&clip);
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                let at = origin - point(aside, px(0.));
                let slide = self.pictures.iter().filter(|p| p.slides);
                slide.for_each(|p| p.paint(at, window));
            });
        }
        self.drawings
            .iter()
            .for_each(|d| d.paint(origin, window, cx));
        for part in &self.parts {
            match self.wide.filter(|_| part.own) {
                None => match part.clip {
                    None => part.text.paint(origin + part.at, clip, window, cx),
                    Some(mut area) => {
                        area.origin += origin;
                        let bounds = area.intersect(&clip);
                        window.with_content_mask(Some(ContentMask { bounds }), |window| {
                            part.text.paint(origin + part.at, clip, window, cx)
                        });
                    }
                },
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

/// The pictures a view shows, read from files as they come up. One on the web is never
/// fetched.
#[derive(Default)]
pub struct Pictures {
    /// The folder that paths are from.
    pub folder: Option<PathBuf>,
    ready: HashMap<String, Arc<RenderImage>>,
    wanted: RefCell<Vec<String>>,
    /// Documents shown in place, by what the link says.
    pub embeds: HashMap<String, Embed>,
    embeds_wanted: RefCell<Vec<String>>,
    /// The files they come from, as they were.
    stamps: Vec<(PathBuf, Stamp)>,
}

impl Pictures {
    fn get(&self, url: &str) -> Option<Arc<RenderImage>> {
        if let Some(picture) = self.ready.get(url) {
            return Some(picture.clone());
        }
        let known = [
            ".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".svg", ".tif", ".tiff", ".ico",
            ".avif",
        ];
        let name = url.to_lowercase();
        let mut wanted = self.wanted.borrow_mut();
        if !url.contains("://")
            && known.iter().any(|k| name.ends_with(k))
            && !wanted.iter().any(|w| w == url)
        {
            wanted.push(url.to_owned());
        }
        None
    }

    /// Asks for a document to embed.
    fn want(&self, target: &str) {
        let mut wanted = self.embeds_wanted.borrow_mut();
        if !wanted.iter().any(|w| w == target) {
            wanted.push(target.to_owned());
        }
    }

    /// The documents to embed that aren't read yet.
    pub fn wanted(&self) -> Vec<String> {
        self.embeds_wanted.take()
    }

    pub fn take_in(&mut self, target: String, found: Found) {
        let embed = found.parse(&mut self.stamps);
        self.embeds.insert(target, embed);
    }

    /// The files that are embedded, as they were read.
    pub fn stamps(&self) -> Vec<(PathBuf, Stamp)> {
        self.stamps.clone()
    }

    /// What is embedded, to read it again.
    pub fn renew(&mut self) -> Vec<String> {
        self.stamps.clear();
        self.embeds.keys().cloned().collect()
    }

    pub fn path(&self, url: &str) -> PathBuf {
        let path = crate::file::from_link(url);
        self.folder.as_deref().unwrap_or(Path::new("")).join(path)
    }

    /// Reads what laying out asked for, away from the window's thread. True once more is
    /// there to show.
    pub fn read(&mut self, window: &mut Window, cx: &mut App) -> bool {
        let mut wanted = std::mem::take(self.wanted.get_mut());
        let before = self.ready.len();
        wanted.retain(|url| {
            let file = Resource::Path(self.path(url).into());
            match window.use_asset::<ImageAssetLoader>(&file, cx) {
                Some(Ok(picture)) => {
                    self.ready.insert(url.clone(), picture);
                    false
                }
                // One that can't be read stays on the list, and isn't tried again.
                _ => true,
            }
        });
        *self.wanted.get_mut() = wanted;
        self.ready.len() > before
    }
}

// ---- from blocks to items

struct Frame {
    src: Range<usize>,
    indent: f32,
    bar: Option<(f32, Option<Callout>)>,
}

/// How large a heading is, and its line.
fn heading(level: u8) -> (f32, f32) {
    match level {
        1 => (29., 39.),
        2 => (23., 32.),
        3 => (19.5, 28.),
        4 => (17., 27.),
        _ => (15., 25.),
    }
}

/// The name of a callout as its title.
pub fn named(name: &str) -> String {
    let own = [
        text!("Note"),
        text!("Tip"),
        text!("Important"),
        text!("Warning"),
        text!("Caution"),
    ];
    if let Some(own) = own.into_iter().find(|own| own.eq_ignore_ascii_case(name)) {
        return word(own).to_owned();
    }
    let mut name = name.to_lowercase();
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    name
}

/// Whether a tag is `<br>`, however it is written.
fn is_break(tag: &str) -> bool {
    let name = tag
        .trim_start_matches('<')
        .trim_end_matches(['>', '/', ' ']);
    name.eq_ignore_ascii_case("br")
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
    /// These are the footnotes, at the document's end.
    notes: bool,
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
        notes: false,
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

/// The footnotes, in the order they come up, to go after a page that is only read.
pub fn notes(text: &str, markdown: &Markdown, notes: &Notes, column: Pixels) -> Vec<Item> {
    let mut order: Vec<_> = notes.iter().collect();
    order.sort_by_key(|(_, (number, _))| *number);
    let mut out = Vec::new();
    for (label, _) in order {
        let Some((base, block)) = markdown.note(text, label) else {
            continue;
        };
        let start = base + block.src.start;
        let mut flatten = Flatten {
            text,
            out: Vec::new(),
            at: text[..start].rfind('\n').map_or(0, |i| i + 1),
            base,
            frames: Vec::new(),
            markers: Vec::new(),
            reading: true,
            notes: true,
            front: false,
            column: column.into(),
        };
        if out.is_empty() {
            flatten.item(LeafKind::Notes, None, 0., start);
            flatten.at = flatten.out[0].src.start;
        }
        flatten.block(block, 0., 0);
        out.append(&mut flatten.out);
    }
    out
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
            .map(|mut marker| {
                // From here on it moves with the item.
                if let Sign::Check { src, .. } = &mut marker.what {
                    *src = src.start - start..src.end - start;
                }
                marker
            })
            .collect();
        let bars = self
            .frames
            .iter()
            .filter(|f| f.src.start <= end && start < f.src.end);
        let bars: Vec<Bar> = bars
            .filter_map(|f| {
                let (x, callout) = f.bar?;
                Some(Bar {
                    x,
                    begins: f.src.start >= start,
                    ends: false,
                    callout,
                })
            })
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
            LeafKind::Title(_)
            | LeafKind::Fence
            | LeafKind::Table
            | LeafKind::Diagram
            | LeafKind::Code { first: true, .. } => 10.,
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
            quoted: bars.last().is_some_and(|b| b.callout.is_none()),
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

    fn frame(
        &mut self,
        block: &Block,
        indent: f32,
        bar: Option<(f32, Option<Callout>)>,
        depth: usize,
    ) {
        let src = self.base + block.src.start..self.base + block.src.end;
        self.frames.push(Frame {
            src: src.clone(),
            indent,
            bar,
        });
        let callout = bar.and_then(|(_, callout)| callout);
        for (i, child) in block.children.iter().enumerate() {
            match callout.filter(|_| i == 0) {
                Some(callout) => self.titled(child, callout, indent),
                None => self.block(child, indent, depth),
            }
        }
        // With nothing in it, it is its marks alone.
        self.up_to(src.start);
        if self.at <= src.start {
            self.blank();
        }
        self.frames.pop();
        let last = self.out.last_mut().and_then(|i| i.leaf.as_mut());
        let bars = last.and_then(Rc::get_mut).map(|leaf| &mut leaf.bars);
        if let Some(last) =
            bars.and_then(|b| b.get_mut(self.frames.iter().filter(|f| f.bar.is_some()).count()))
        {
            last.ends = bar.is_some();
        }
    }

    /// A callout's first paragraph: its title is a line of its own.
    fn titled(&mut self, block: &Block, callout: Callout, indent: f32) {
        self.up_to(self.base + block.src.start);
        let (first, rest) = block.lines.split_at(1);
        let part = |lines: &[Line]| {
            let mut part = block.clone();
            part.src = lines[0].src.start..lines[lines.len() - 1].src.end;
            part.lines = lines.to_vec();
            Some(Rc::new(part))
        };
        let end = |lines: &[Line]| self.base + lines[lines.len() - 1].src.end;
        let ends = end(first);
        self.item(LeafKind::Title(callout), part(first), indent, ends);
        if !rest.is_empty() {
            let ends = self.base + rest[rest.len() - 1].src.end;
            self.item(LeafKind::Flow, part(rest), indent, ends);
        }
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
                let name = info
                    .as_ref()
                    .map(|i| &self.text[self.base + i.start..self.base + i.end]);
                let name = name.and_then(|n| n.split_whitespace().next());
                if name.is_some_and(crate::diagram::is_diagram) && block.lines.len() > 2 {
                    self.up_to(start);
                    let last = block.lines.last().map_or(end, |l| self.base + l.src.end);
                    return self.item(LeafKind::Diagram, leaf(), indent, last);
                }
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
                let src = self.base + block.src.start..self.base + block.src.end;
                let html = self.text[src].trim();
                let comment = html.starts_with("<!--")
                    && html.find("-->").is_some_and(|at| at + 3 == html.len());
                let hide = self.reading && (comment || block.kind == Kind::Definition);
                if !comment && block.kind == Kind::Html {
                    self.up_to(start);
                    let last = block.lines.last().map_or(end, |l| self.base + l.src.end);
                    return self.item(LeafKind::Html, leaf(), indent, last);
                }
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
                        _ if self.front && i + 1 == block.lines.len() => LeafKind::FieldEnd,
                        _ if self.front => LeafKind::Field,
                        _ => LeafKind::Hidden,
                    };
                    self.item(kind, None, indent, self.base + line.src.start);
                }
            }
            Kind::Quote => {
                let first = block.children.first().filter(|b| b.kind == Kind::Paragraph);
                let line = first.map(|b| &b.lines[0].src);
                let callout = line.and_then(|line| {
                    Callout::of(&self.text[self.base + line.start..self.base + line.end])
                });
                let bar = Some((indent, callout.map(|(callout, _)| callout)));
                self.frame(block, indent + 22., bar, depth)
            }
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
            Kind::Footnote { .. } if self.reading && !self.notes => {
                self.up_to(start);
                while self.at <= end {
                    self.item(LeafKind::Hidden, None, indent, self.at);
                }
            }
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

/// How something looks on the map.
#[derive(Clone, Copy, PartialEq)]
pub enum Sort {
    Nothing,
    Text,
    Heading,
    Code,
    Picture,
}

impl Item {
    /// About how tall it will be on the page.
    pub fn guess(&self, column: Pixels) -> Pixels {
        let leaf = self.leaf.as_ref();
        leaf.map_or(px(0.), |leaf| leaf.guess(self.src.len(), column.into()))
    }

    pub fn sort(&self, text: &str) -> Sort {
        let src = &text[self.src.clone()];
        match &self.leaf {
            _ if src.trim().is_empty() => Sort::Nothing,
            None if src.starts_with('#') => Sort::Heading,
            None => Sort::Text,
            Some(leaf) => match leaf.kind {
                LeafKind::Hidden | LeafKind::Blank | LeafKind::FenceEnd => Sort::Nothing,
                LeafKind::Code { .. } | LeafKind::Fence => Sort::Code,
                LeafKind::Diagram => Sort::Picture,
                LeafKind::Html if src.contains("<img") => Sort::Picture,
                LeafKind::Flow if src.trim_start().starts_with("![") => Sort::Picture,
                _ => match leaf.block.as_ref().map(|b| &b.kind) {
                    Some(Kind::Heading { .. }) => Sort::Heading,
                    _ => Sort::Text,
                },
            },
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
                LeafKind::Blank if self.markers.is_empty() => px(BLANK),
                LeafKind::Blank => theme::line(PROSE_LINE),
                LeafKind::Flow => theme::line(PROSE_LINE) * rows(8.2),
                LeafKind::Title(_) => theme::line(PROSE_LINE) + px(10.),
                LeafKind::Rule => px(30.),
                LeafKind::Notes => px(50.),
                LeafKind::Fence => px(28.),
                LeafKind::FenceEnd => px(12.),
                LeafKind::Code { .. } => theme::line(CODE_LINE),
                LeafKind::Table => {
                    let lines = self.block.as_ref().map_or(2, |b| b.lines.len());
                    px(38.) * (lines - 1) as f32
                }
                LeafKind::Diagram => px(280.),
                LeafKind::Html => px(24.) * (len as f32 / 60.).ceil().max(1.),
                LeafKind::Raw | LeafKind::Front { .. } => px(21.),
                LeafKind::Field | LeafKind::FieldEnd => px(31.),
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
    pub notes: &'a Notes,
    /// The item whose code was just copied, by where it starts.
    pub copied: Option<usize>,
    pub pictures: &'a Pictures,
    /// The page is only read.
    pub reading: bool,
    pub embeds: &'a HashMap<String, Embed>,
    /// The folder of a document that is embedded in the one that is open.
    pub folder: Option<&'a Path>,
    /// A picture whose corner is dragged, by where it starts, and its width now.
    pub dragged: Option<(usize, Pixels)>,
    /// The colors of this line, in a file that is code.
    pub tones: Option<&'a Tones>,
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
            laid: Laid::nothing(),
            within: Vec::new(),
            beneath: false,
        };
        match &item.leaf {
            None => page.source(item.src.clone()),
            Some(leaf) => page.leaf(leaf, item.src.clone()),
        }
        let slides = page.laid.wide.is_some();
        for part in &mut page.laid.parts {
            for (number, mut area) in std::mem::take(&mut part.text.things) {
                area.origin += part.at;
                page.laid.pictures.push(Shown {
                    area,
                    slides,
                    ..page.within[number].clone()
                });
            }
        }
        page.laid
    }
}

struct Layout<'a> {
    set: &'a Setting<'a>,
    start: usize,
    open: Option<usize>,
    laid: Laid,
    /// The pictures in lines of text.
    within: Vec<Shown>,
    /// The pictures of this text are under it, so its lines only have their source.
    beneath: bool,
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

    /// Code, with a square before each of the colors that are written in it.
    fn colored(
        &self,
        src: Range<usize>,
        colors: &[(usize, Hsla)],
        look: &Look,
        out: &mut Vec<Span>,
    ) {
        let mut from = src.start;
        for (at, color) in colors.iter().filter(|(at, _)| src.contains(at)) {
            self.plain(from..*at, look, out);
            out.push(Span {
                content: Content::Swatch(*color),
                src: at - self.start..at - self.start,
                look: look.clone(),
            });
            from = *at;
        }
        self.plain(from..src.end, look, out);
    }

    /// The colors in a line of code, by where they begin.
    fn colors(&self, src: Range<usize>, alone: bool) -> Vec<(usize, Hsla)> {
        let found = colors::within(&self.set.text[src.clone()], alone);
        let found = found.into_iter();
        found
            .map(|(at, color)| (src.start + at.start, color))
            .collect()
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
            clip: None,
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
            clip: None,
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
        let look = set.look(theme::mono(), px(SOURCE), set.theme.text);
        let styles = match set.tones {
            None => Colors::of(set, src.clone()),
            Some(tones) => tones
                .iter()
                .map(|(r, tone)| {
                    let tone: Change = Box::new(set.theme.tone(*tone));
                    (src.start + r.start..src.start + r.end, tone)
                })
                .collect(),
        };
        let mut ends: Vec<usize> = styles.iter().flat_map(|(r, _)| [r.start, r.end]).collect();
        ends.push(src.end);
        ends.sort_unstable();
        ends.dedup();
        // Source of another kind than markdown is all code.
        let colors = match set.tones {
            Some(_) => self.colors(src.clone(), false),
            None => Vec::new(),
        };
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
            self.colored(from..to, &colors, &look, &mut spans);
            from = to;
        }
        let width = set.wrap.then_some(set.column);
        self.laid.height = self.part(
            &spans,
            src,
            &look,
            source_line(),
            width,
            point(px(0.), px(0.)),
        );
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
            LeafKind::Title(callout) => self.title(leaf, callout, base, src),
            LeafKind::Notes => {
                let area = Bounds::new(point(x, px(30.)), size(px(120.), HAIR));
                self.quad(area, set.theme.text.opacity(0.2), Corners::default());
                px(46.)
            }
            LeafKind::Rule => match self.open {
                Some(_) => self.raw(src, x, above, theme::line(PROSE_LINE)),
                None => {
                    let middle = above + px(13.);
                    let area =
                        Bounds::new(point(x, middle), size(set.column - x, px(1.5).max(HAIR)));
                    self.quad(area, set.theme.text.opacity(0.16), Corners::default());
                    theme::line(PROSE_LINE)
                }
            },
            LeafKind::Fence | LeafKind::FenceEnd | LeafKind::Code { .. } => {
                self.code(leaf, base, src)
            }
            LeafKind::Table => self.table(leaf, base),
            LeafKind::Diagram => {
                let height = self.diagram(leaf, base, src);
                self.laid.height = above + height;
                height
            }
            LeafKind::Html => {
                let block = leaf.block.as_ref().expect("HTML has a block");
                let drawn = match self.open {
                    None => self.html(block, base, x, above),
                    Some(_) => None,
                };
                match drawn {
                    Some(height) => {
                        // Where the cursor goes, if there are only pictures.
                        if self.laid.own().next().is_none() {
                            self.stand_in(src, x, above, height);
                        }
                        height
                    }
                    None if self.set.reading => return,
                    None => self.raw(src, x, above, px(21.)),
                }
            }
            LeafKind::Raw => self.raw(src, x, above, px(21.)),
            LeafKind::Field => self.field(src, x, above),
            LeafKind::FieldEnd => self.add_field(src, x, above),
            LeafKind::Front { open } => {
                let look = set.look(theme::prose(), px(12.), set.theme.muted);
                if self.open.is_some() {
                    self.raw(src, x, above, px(22.));
                } else {
                    let sign = if open { "▾" } else { "▸" };
                    self.label(
                        &say!("{sign}  Front matter", sign),
                        &look,
                        px(22.),
                        x,
                        false,
                        above,
                    );
                    let area = Bounds::new(point(x, above), size(px(120.), px(22.)));
                    self.laid.hot.push((area, Hot::FrontMatter));
                }
                px(if open { 30. } else { 22. })
            }
        };
        self.laid.height = above + height;
        for bar in &leaf.bars {
            let from = if bar.begins { above } else { px(0.) };
            let Some(callout) = bar.callout else {
                let area = Bounds::new(
                    point(px(bar.x), from),
                    size(px(3.), self.laid.height - from),
                );
                self.quad(area, set.theme.accent.opacity(0.45), Corners::default());
                continue;
            };
            if bar.ends {
                self.laid.height += px(11.);
            }
            let color = callout.color(set.theme);
            let round = |on: bool| if on { px(8.) } else { px(0.) };
            let area = Bounds::new(
                point(px(bar.x), from),
                size(set.column - px(bar.x), self.laid.height - from),
            );
            // Under whatever the item draws itself.
            let quad = Quad {
                area,
                color: color.opacity(0.09),
                corners: Corners {
                    top_left: round(bar.begins),
                    top_right: round(bar.begins),
                    bottom_left: round(bar.ends),
                    bottom_right: round(bar.ends),
                },
                border: None,
            };
            self.laid.quads.insert(0, quad);
        }
    }

    /// Source that shows as it is, but stands back.
    /// Lines of the source as they are.
    fn lines(&self, src: Range<usize>, look: &Look, spans: &mut Vec<Span>) {
        let mut at = src.start;
        for part in self.set.text[src.clone()].split_inclusive('\n') {
            let end = at + part.trim_end_matches(['\n', '\r']).len();
            self.plain(at..end, look, spans);
            at += part.len();
            if end < at {
                self.line_break(&(end..at), look, spans);
            }
        }
    }

    fn raw(&mut self, src: Range<usize>, x: Pixels, y: Pixels, line: Pixels) -> Pixels {
        let look = self.set.look(theme::mono(), px(13.), self.set.theme.muted);
        let mut spans = Vec::new();
        self.lines(src.clone(), &look, &mut spans);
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
            clip: None,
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
                    let look = self.set.look(theme::prose(), px(PROSE), theme.muted);
                    self.label(text, &look, line, x - px(8.), true, y);
                }
                Sign::Note(name) => {
                    let look = self.set.look(theme::prose(), px(12.5), theme.accent);
                    let label = crate::md::fold(name);
                    let number = self.set.notes.get(&label).map(|(n, _)| format!("{n}."));
                    let shown = number.as_ref().unwrap_or(name);
                    self.label(shown, &look, line, x - px(8.), true, y);
                    let area = Bounds::new(point(x - px(30.), y), size(px(26.), line));
                    self.laid.hot.push((area, Hot::Back(label)));
                }
                Sign::Check { src, ticked } => {
                    let wide = px(16.);
                    let at = point(x - px(23.), middle - wide / 2.);
                    let area = Bounds::new(at, size(wide, wide));
                    self.check(area, *ticked);
                    let hot = Hot::Check {
                        src: src.clone(),
                        ticked: *ticked,
                    };
                    self.laid.hot.push((area.dilate(px(4.)), hot));
                }
            }
        }
    }

    /// A checkbox.
    fn check(&mut self, area: Bounds<Pixels>, ticked: bool) {
        let theme = self.set.theme;
        let round = Corners::all(px(4.5));
        if !ticked {
            return self.laid.quads.push(Quad {
                area,
                color: theme.background,
                corners: round,
                border: Some(theme.text.opacity(0.35)),
            });
        }
        self.quad(area, theme.accent, round);
        let mut look = self.set.look(theme::prose(), px(11.5), theme.background);
        look.font.weight = FontWeight::SEMIBOLD;
        let wide = area.size.width;
        let check = shape("✓".into(), &look, self.set.window);
        let left = area.left() + (wide - check.width) / 2.;
        self.label("✓", &look, wide, left, false, area.top());
    }

    fn blank(&mut self, leaf: &Leaf, src: Range<usize>) -> Pixels {
        let look = self
            .set
            .look(theme::prose(), px(PROSE), self.set.theme.text);
        let line = if leaf.markers.is_empty() {
            px(BLANK)
        } else {
            theme::line(PROSE_LINE)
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

    /// A callout's first line: its icon, and its title or its kind.
    fn title(&mut self, leaf: &Leaf, callout: Callout, base: usize, src: Range<usize>) -> Pixels {
        let set = self.set;
        let block = leaf.block.as_ref().expect("a title has a block");
        let line = base + block.lines[0].src.start..base + block.lines[0].src.end;
        let first = &set.text[line.clone()];
        let (_, len) = Callout::of(first).expect("it is a callout");
        let name = first[2..].split(']').next().unwrap_or("");
        let gap = first[len..].len() - first[len..].trim_start().len();
        let text = line.start + len + gap;
        let mut look = set
            .look(theme::prose(), px(15.), callout.color(set.theme))
            .bold();
        look.color = look.color.blend(set.theme.text.opacity(0.15));
        let (x, y) = (px(leaf.indent + 6.), px(leaf.above) + px(10.));
        let wide = px(17.);
        let shown = self.open.is_some();
        if !shown {
            let at = point(
                px(leaf.indent - 6.),
                y + (theme::line(PROSE_LINE) - wide) / 2.,
            );
            let icon = (
                Bounds::new(at, size(wide, wide)),
                callout.icon(),
                look.color,
            );
            self.laid.icons.push(icon);
        }
        let own = Line {
            src: text.min(line.end) - base..line.end - base,
            pad: 0,
        };
        let flow = Flow::new(set.text, base, &[own]);
        let mut spans = Vec::new();
        let from = if shown { line.start } else { text };
        if shown {
            let mark = self.mark(&look);
            self.plain(line.start..text, &mark, &mut spans);
        } else if text >= line.end {
            self.instead(named(name), &(line.start..line.end), &look, &mut spans);
        }
        self.inlines(&inlines(&flow, &set.markdown.refs), &look, &mut spans);
        self.plain(line.end..src.end, &look, &mut spans);
        let from = if text >= line.end { line.start } else { from };
        let width = Some(set.column - x - px(14.));
        let x = if shown { px(leaf.indent) } else { x + px(12.) };
        px(12.)
            + self.part(
                &spans,
                from..src.end,
                &look,
                theme::line(PROSE_LINE),
                width,
                point(x, y),
            )
    }

    /// The pictures of a paragraph that has nothing else in it, one under the other. None
    /// if it isn't one, or one of them can't be shown.
    fn pictures(&mut self, nodes: &[Inline], x: Pixels, y: Pixels) -> Option<Pixels> {
        enum Put {
            Picture(Shown),
            Note(String),
        }
        let room = self.set.column - x;
        let mut all = Vec::new();
        let mut line = nodes.iter().collect::<std::collections::VecDeque<_>>();
        let mut link = None;
        while let Some(node) = line.pop_front() {
            let source = &self.set.text[node.src.clone()];
            let shown = match &node.span {
                Mark::Image(target) => {
                    let alt = &self.set.text[node.open..node.close];
                    self.shown(&target.url, html::width_after(alt), node.src.clone())?
                }
                Mark::Link(target) if node.children.len() == 1 => {
                    link = Some((node.src.end, target.url.clone()));
                    line.push_front(&node.children[0]);
                    continue;
                }
                Mark::Wiki {
                    target,
                    embed: true,
                } if crate::embed::is_note(target) => {
                    all.push(Put::Note(target.clone()));
                    continue;
                }
                Mark::Wiki {
                    target,
                    embed: true,
                } => {
                    let width = html::width_after(source.trim_end_matches(']'));
                    self.shown(target, width, node.src.clone())?
                }
                Mark::Html if is_break(source) => continue,
                Mark::Html => self.tag_picture(node, room)?,
                Mark::Break { .. } => continue,
                Mark::Text if source.trim().is_empty() => continue,
                _ => return None,
            };
            let link = link.as_ref().filter(|(end, _)| node.src.end <= *end);
            all.push(Put::Picture(Shown {
                link: link.map(|(_, url)| url.clone()),
                ..shown
            }));
        }
        let mut height = px(0.);
        for put in all {
            if height > px(0.) {
                height += px(10.);
            }
            match put {
                Put::Picture(mut shown) => {
                    shown.area.origin = point(x, y + height);
                    height += shown.area.size.height;
                    self.laid.pictures.push(shown);
                }
                Put::Note(target) => height += self.embed(&target, x, y + height)?,
            }
        }
        (height > px(0.)).then_some(height)
    }

    /// A picture as large as it goes on the page: as wide as was asked for, or as it is.
    fn shown(&self, url: &str, width: Option<Pixels>, src: Range<usize>) -> Option<Shown> {
        let full;
        let url = match self.set.folder {
            Some(folder) if !url.contains("://") => {
                let path = folder.join(crate::file::from_link(url));
                full = crate::file::to_link(&path.to_string_lossy());
                &full
            }
            _ => url,
        };
        let picture = self.set.pictures.get(url)?;
        let own = picture.size(0).map(|side| gpui::px(i32::from(side) as f32));
        let dragged = self.set.dragged.filter(|(at, _)| *at == src.start);
        let width = dragged
            .map(|(_, w)| w)
            .or(width)
            .unwrap_or(px(f32::from(own.width)));
        let width = width.min(self.set.column).max(gpui::px(8.));
        let height = own.height * (width / own.width.max(HAIR));
        Some(Shown {
            area: Bounds::new(point(HAIR * 0., HAIR * 0.), size(width, height)),
            picture,
            url: url.to_owned(),
            src: Some(src.start - self.start..src.end - self.start),
            link: None,
            share: 0.,
            slides: false,
        })
    }

    /// Nothing to see, for the cursor to go before and after.
    fn stand_in(&mut self, src: Range<usize>, x: Pixels, y: Pixels, line: Pixels) {
        let look = self
            .set
            .look(theme::prose(), px(PROSE), self.set.theme.text);
        let spans = [Span {
            content: Content::Room(HAIR),
            src: src.start - self.start..src.end - self.start,
            look: look.clone(),
        }];
        self.part(&spans, src, &look, line, None, point(x, y));
        self.laid.blind = true;
    }

    fn flow(&mut self, leaf: &Leaf, base: usize, src: Range<usize>) -> Pixels {
        let set = self.set;
        let block = leaf.block.as_ref().expect("text has a block");
        let mut look = set.look(theme::prose(), px(PROSE), set.theme.text);
        let mut line = theme::line(PROSE_LINE);
        let mut lines: &[Line] = &block.lines;
        if let Kind::Heading { level, underlined } = block.kind {
            let (tall, space) = heading(level);
            look.font = theme::heading();
            (look.size, line) = (px(tall), theme::line(space));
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
        let nodes = inlines(&flow, &set.markdown.refs);
        let source = if self.open.is_some() {
            line + px(6.)
        } else {
            px(0.)
        };
        let pictures = self.pictures(&nodes, x, y + source);
        if let Some(height) = pictures.filter(|_| self.open.is_none()) {
            self.stand_in(text..src.end, x, y, height.max(line));
            return height;
        }
        self.beneath = pictures.is_some();
        self.inlines(&nodes, &look, &mut spans);
        self.beneath = false;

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
        let height = self.part(&spans, text..src.end, &look, line, width, point(x, y));
        match pictures {
            Some(under) => height.max(source) + under,
            None => height,
        }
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
        let mut at = 0;
        while at < nodes.len() {
            match self.tagged(&nodes[at..], look, out) {
                Some(passed) => at += passed,
                None => {
                    self.inline(&nodes[at], look, out);
                    at += 1;
                }
            }
        }
    }

    /// A picture in a line of text.
    fn stand(&mut self, shown: Shown, look: &Look, out: &mut Vec<Span>) {
        if self.beneath {
            return;
        }
        out.push(Span {
            content: Content::Thing(shown.area.size, self.within.len()),
            src: shown.src.clone().unwrap_or_default(),
            look: look.clone(),
        });
        self.within.push(shown);
    }

    fn room(&self, at: usize, look: &Look, out: &mut Vec<Span>) {
        out.push(Span {
            content: Content::Room(px(3.)),
            src: at - self.start..at - self.start,
            look: look.clone(),
        });
    }

    fn line_break(&self, src: &Range<usize>, look: &Look, out: &mut Vec<Span>) {
        out.push(Span {
            content: Content::Break,
            src: src.start - self.start..src.end - self.start,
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
            .is_some_and(|o| (node.src.start..=node.src.end).contains(&o))
            || self.beneath && matches!(node.span, Mark::Image(_) | Mark::Html);
        let mark = self.mark(look);
        let mut inner = look.clone();
        let mut link = None;
        match &node.span {
            Mark::Text => return self.plain(node.src.clone(), look, out),
            Mark::Instead(_) if shown => return self.plain(node.src.clone(), &mark, out),
            Mark::Instead(text) => return self.instead(text.clone(), &node.src, look, out),
            Mark::Break { hard: false } => return self.instead(" ", &node.src, look, out),
            Mark::Break { hard: true } => return self.line_break(&node.src, look, out),
            Mark::Html if is_break(&self.set.text[node.src.clone()]) => {
                return self.line_break(&node.src, look, out);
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
            Mark::Html
                if !shown
                    && self.set.reading
                    && self.set.text[node.src.clone()].starts_with("<!--") =>
            {
                return;
            }
            Mark::Html if self.tag_words(node).is_some() => {
                if shown {
                    self.plain(node.src.clone(), &mark, out);
                }
                if let Some(picture) = self.tag_picture(node, self.set.column) {
                    return self.stand(picture, look, out);
                } else if shown {
                    return;
                }
                let words = self.tag_words(node).unwrap_or_default();
                inner.color = theme.muted;
                inner.back = Some(theme.text.opacity(0.06));
                return self.instead(say!("Picture: {words}", words), &node.src, &inner, out);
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
                let alt = &self.set.text[node.open..node.close];
                let width = html::width_after(alt);
                if let Some(picture) = self.shown(&target.url, width, node.src.clone()) {
                    if shown {
                        self.plain(node.src.clone(), &mark, out);
                    }
                    return self.stand(picture, look, out);
                }
                if !shown {
                    let mut words = String::new();
                    crate::html::words(self.set.text, &node.children, &mut words);
                    let name = match html::unsized_words(&words) {
                        "" => &target.url,
                        name => name,
                    };
                    return self.instead(say!("Picture: {name}", name), &node.src, &inner, out);
                }
            }
            Mark::Note(label) => {
                inner.color = theme.accent;
                if !shown {
                    inner.size = look.size * 0.72;
                    inner.raise = look.size * 0.36;
                    let number = self.set.notes.get(label).map(|(n, _)| n.to_string());
                    let src = node.src.start - self.start..node.src.end - self.start;
                    self.laid.links.push((src, format!("[^{label}]")));
                    return self.instead(number.unwrap_or(label.clone()), &node.src, &inner, out);
                }
                return self.plain(node.src.clone(), &inner, out);
            }
        }
        if let Some(url) = link {
            self.link_look(&mut inner);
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
        if node.span == Mark::Code
            && let Some((at, color)) = self.colors(node.open..node.close, true).first()
        {
            out.push(Span {
                content: Content::Swatch(*color),
                src: at - self.start..at - self.start,
                look: inner.clone(),
            });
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
                } else {
                    let look = set.look(theme::prose(), px(11.5), set.theme.muted);
                    let name = info.split_whitespace().next().unwrap_or("").to_owned();
                    self.label(&name, &look, px(28.), inside, false, y);
                    let wide = px(15.);
                    let at = point(set.column - px(13.) - wide, y + px(8.));
                    let area = Bounds::new(at, size(wide, wide));
                    let copied = set.copied == Some(self.start);
                    let (icon, color) = match copied {
                        true => ("icons/check.svg", set.theme.green),
                        false => ("icons/copy.svg", set.theme.text.opacity(0.4)),
                    };
                    self.laid.icons.push((area, icon, color));
                    self.laid.hot.push((area.dilate(px(6.)), Hot::Copy));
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
                let tones = block.tones(set.text, base, line);
                let line = &block.lines[line];
                let text = base + line.src.start;
                let look = set.look(theme::mono(), px(CODE), set.theme.text);
                let mut spans = Vec::new();
                if line.pad > 0 {
                    self.instead(" ".repeat(line.pad), &(text..text), &look, &mut spans);
                }
                let colors = self.colors(text..src.end, false);
                let mut from = text;
                for (range, tone) in tones {
                    let (start, end) = (text + range.start, text + range.end);
                    if start < from || end > src.end {
                        break;
                    }
                    self.colored(from..start, &colors, &look, &mut spans);
                    let mut toned = look.clone();
                    set.theme.tone(*tone)(&mut toned);
                    self.colored(start..end, &colors, &toned, &mut spans);
                    from = end;
                }
                self.colored(from..src.end, &colors, &look, &mut spans);
                let pad = if first { px(12.) } else { px(0.) };
                let at = point(inside, y + pad);
                self.part(
                    &spans,
                    text..src.end,
                    &look,
                    theme::line(CODE_LINE),
                    None,
                    at,
                );
                let area = Bounds::new(
                    point(x + HAIR, y),
                    size(set.column - x - px(2.), theme::line(CODE_LINE) + pad),
                );
                let group = leaf.base + block.src.start as isize;
                self.laid.over = (self.laid.width + px(16.) - set.column).max(px(0.));
                self.laid.wide = Some((area, group));
                theme::line(CODE_LINE) + pad + if last { px(12.) } else { px(0.) }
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
        let look = set.look(theme::prose(), px(15.), set.theme.text);

        // Every cell's text, and how wide it would like to be.
        let mut rows: Vec<Vec<(Range<usize>, Vec<Span>)>> = Vec::new();
        for (i, row) in block.lines.iter().enumerate().filter(|(i, _)| *i != 1) {
            let at = base + row.src.start;
            let text = &set.text[at..base + row.src.end];
            let look = if i == 0 {
                look.clone().bold()
            } else {
                look.clone()
            };
            let mut out = Vec::new();
            for cell in cells(text).into_iter().take(aligns.len()) {
                let src = at + cell.start..at + cell.end;
                let flow = Flow::cell(set.text, src.clone());
                let mut spans = Vec::new();
                self.inlines(&inlines(&flow, &set.markdown.refs), &look, &mut spans);
                out.push((src, spans));
            }
            rows.push(out);
        }

        let block = leaf.base + block.src.start as isize;
        let end = self.grid(rows, aligns, true, block, px(leaf.indent), px(leaf.above));
        end - px(leaf.above)
    }

    /// Rows of cells under each other, the first of them maybe a head, and where they end.
    /// `block` is where the table starts, from the item.
    fn grid(
        &mut self,
        rows: Vec<Vec<(Range<usize>, Vec<Span>)>>,
        aligns: &[Align],
        head: bool,
        block: isize,
        left: Pixels,
        mut y: Pixels,
    ) -> Pixels {
        let set = self.set;
        let (beside, over) = (px(13.), px(7.));
        let look = set.look(theme::prose(), px(15.), set.theme.text);
        let line = px(23.);
        let mut wants = vec![56f32; aligns.len()];
        for row in &rows {
            for (want, (src, spans)) in wants.iter_mut().zip(row) {
                let own = src.start - self.start..src.end - self.start;
                let whole = TextLayout::new(spans, own, &look, line, None, set.window);
                *want = want.max(f32::from(whole.width) + 1.);
            }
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
        let whole = Pixels::from(whole);

        let top = y;
        let count = rows.len();
        for (i, row) in rows.into_iter().enumerate() {
            let mut x = left;
            let mut tall = line;
            for (column, (src, spans)) in row.into_iter().enumerate() {
                let width = Pixels::from(widths[column]);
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
                let shade = if i == 0 && head { 0.28 } else { 0.1 };
                let shown = whole.min(set.column - left);
                let area = Bounds::new(point(left, y), size(shown, HAIR));
                self.quad(area, set.theme.text.opacity(shade), Corners::default());
                y += HAIR;
            }
        }
        self.laid.over = (whole - (set.column - left)).max(px(0.));
        if self.laid.over > px(0.) {
            let area = Bounds::new(point(left, top), size(set.column - left, y - top));
            self.laid.wide = Some((area, block));
        }
        y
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
                if fence || info.is_none() {
                    let ink = if fence { muted } else { theme.green };
                    return self.add(whole, color(ink));
                }
                let Some(line) = here else { return };
                let text = base + block.lines[line].src.start;
                for (range, tone) in block.tones(self.set.text, base, line) {
                    self.add(
                        text + range.start..text + range.end,
                        Box::new(theme.tone(*tone)),
                    );
                }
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
