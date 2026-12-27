//! Diagrams written as text, in Mermaid's language: from their source to shapes. What
//! draws the shapes, on the screen or in a file, says how wide words are and what the
//! colors come out as.

mod chart;
mod class;
mod flow;
mod git;
mod graph;
mod mind;
mod sequence;
mod time;
pub use time::{DAYS, MONTHS, date, days, weekday};

/// How wide a text is, at a size, bold or not.
pub type Measure<'a> = &'a dyn Fn(&str, f32, bool) -> f32;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hue {
    Text,
    Muted,
    /// The page's own.
    Back,
    Accent,
    /// One of a row of colors that tell things apart.
    Series(usize),
    Rgb(u32),
}

/// A color, and how much of it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ink(pub Hue, pub f32);

pub const TEXT: Ink = Ink(Hue::Text, 1.);
pub const MUTED: Ink = Ink(Hue::Muted, 1.);
/// Lines between things.
pub const LINE: Ink = Ink(Hue::Text, 0.5);
const FAINT: Ink = Ink(Hue::Text, 0.14);

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
}

pub const fn at(x: f32, y: f32) -> Spot {
    Spot { x, y }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Area {
        Area { x, y, w, h }
    }

    fn around(middle: Spot, w: f32, h: f32) -> Area {
        Area::new(middle.x - w / 2., middle.y - h / 2., w, h)
    }

    fn middle(&self) -> Spot {
        at(self.x + self.w / 2., self.y + self.h / 2.)
    }

    fn right(&self) -> f32 {
        self.x + self.w
    }

    fn bottom(&self) -> f32 {
        self.y + self.h
    }

    #[cfg(test)]
    fn grown(&self, by: f32) -> Area {
        let twice = by * 2.;
        Area::new(self.x - by, self.y - by, self.w + twice, self.h + twice)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Move(Spot),
    Line(Spot),
    Curve(Spot, Spot, Spot),
    Close,
}

impl Step {
    pub fn spots(&self) -> Vec<Spot> {
        match *self {
            Step::Move(a) | Step::Line(a) => vec![a],
            Step::Curve(a, b, c) => vec![a, b, c],
            Step::Close => Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub ink: Ink,
    pub width: f32,
    pub dashed: bool,
}

pub fn line(ink: Ink, width: f32) -> Option<Stroke> {
    let dashed = false;
    Some(Stroke { ink, width, dashed })
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Rect {
        area: Area,
        round: f32,
        fill: Option<Ink>,
        stroke: Option<Stroke>,
    },
    Path {
        steps: Vec<Step>,
        fill: Option<Ink>,
        stroke: Option<Stroke>,
    },
    Text {
        /// The middle of the line's height, and across by `align`.
        at: Spot,
        text: String,
        size: f32,
        bold: bool,
        ink: Ink,
        /// 0 for text that starts there, 0.5 in the middle, 1 for text that ends there.
        align: f32,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawing {
    pub wide: f32,
    pub tall: f32,
    pub shapes: Vec<Shape>,
}

impl Drawing {
    /// Nothing in it is nowhere, or too far away to draw.
    fn is_sound(&self) -> bool {
        let fine = |v: f32| v.is_finite() && v.abs() < 1e6;
        let spot = |s: &Spot| fine(s.x) && fine(s.y);
        let shape = |shape: &Shape| match shape {
            Shape::Rect { area, .. } => [area.x, area.y, area.w, area.h].into_iter().all(fine),
            Shape::Text { at, .. } => spot(at),
            Shape::Path { steps, .. } => steps.iter().all(|step| match step {
                Step::Move(a) | Step::Line(a) => spot(a),
                Step::Curve(a, b, c) => spot(a) && spot(b) && spot(c),
                Step::Close => true,
            }),
        };
        fine(self.wide) && fine(self.tall) && self.shapes.iter().all(shape)
    }
}

/// Whether a code block with this language is a diagram.
pub fn is_diagram(language: &str) -> bool {
    language.eq_ignore_ascii_case("mermaid")
}

/// Draws a diagram, or says why it can't be.
pub fn draw(source: &str, measure: Measure) -> Result<Drawing, String> {
    let mut title = None;
    let mut rest = source;
    // Settings come before it, between lines of dashes.
    if let Some(inside) = source.trim_start().strip_prefix("---\n")
        && let Some(end) = inside.find("\n---")
    {
        let found = inside[..end].lines().find_map(|l| l.strip_prefix("title:"));
        title = found.map(|t| t.trim().trim_matches('"').to_owned());
        rest = inside[end + 4..].split_once('\n').map_or("", |(_, r)| r);
    }
    let lines = rest.lines().map(|line| match line.find("%%") {
        Some(at) => &line[..at],
        None => line,
    });
    let mut lines = lines.map(str::trim_end).filter(|l| !l.trim().is_empty());
    let first = lines.next().ok_or("There is nothing in this diagram")?;
    let lines: Vec<&str> = lines.collect();
    let kind = first.split([' ', ':', ';', '\t']).find(|w| !w.is_empty());
    let kind = kind.unwrap_or("");
    let first = first.trim();
    let mut pen = Pen::new(measure);
    match kind {
        "graph" | "flowchart" | "flowchart-elk" => flow::draw(first, &lines, &mut pen),
        "stateDiagram" | "stateDiagram-v2" => flow::states(&lines, &mut pen),
        "sequenceDiagram" => sequence::draw(&lines, &mut pen),
        "classDiagram" | "classDiagram-v2" => class::draw(&lines, &mut pen),
        "erDiagram" => class::entities(&lines, &mut pen),
        "requirementDiagram" => class::requirements(&lines, &mut pen),
        "pie" => chart::pie(first, &lines, &mut pen),
        "xychart-beta" | "xychart" => chart::xy(first, &lines, &mut pen),
        "quadrantChart" => chart::quadrants(&lines, &mut pen),
        "radar-beta" | "radar" => chart::radar(&lines, &mut pen),
        "sankey-beta" | "sankey" => chart::sankey(&lines, &mut pen),
        "gantt" => time::gantt(&lines, &mut pen),
        "timeline" => time::timeline(&lines, &mut pen),
        "journey" => time::journey(&lines, &mut pen),
        "gitGraph" => git::draw(first, &lines, &mut pen),
        "mindmap" => mind::draw(&lines, &mut pen),
        "kanban" => mind::kanban(&lines, &mut pen),
        "packet-beta" | "packet" => mind::packet(&lines, &mut pen),
        "" => return Err("There is nothing in this diagram".into()),
        kind => return Err(format!("annie doesn't draw {kind} diagrams")),
    }?;
    if pen.shapes.is_empty() {
        return Err("There is nothing in this diagram yet".into());
    }
    if let Some(title) = title {
        let middle = (pen.least.x + pen.most.x) / 2.;
        let above = pen.least.y - 24.;
        pen.text(at(middle, above), &title, 15., true, TEXT, 0.5);
    }
    let drawing = pen.finish();
    match drawing.is_sound() {
        true => Ok(drawing),
        false => Err("This diagram has numbers in it that can't be drawn".into()),
    }
}

/// The size of text in most things.
const SIZE: f32 = 14.;
const ROW: f32 = 20.;

/// Puts shapes down, and knows how far they go.
struct Pen<'a> {
    shapes: Vec<Shape>,
    measure: Measure<'a>,
    least: Spot,
    most: Spot,
}

/// What a line ends in.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum Tip {
    #[default]
    None,
    Arrow,
    /// An arrow of two lines.
    Open,
    Cross,
    Dot,
    /// An arrow with nothing in it, for what something is a kind of.
    Hollow,
    Diamond,
    HollowDiamond,
    Ring,
    /// How many, in entity diagrams.
    One,
    ZeroOrOne,
    Many,
    OneOrMany,
}

impl<'a> Pen<'a> {
    fn new(measure: Measure<'a>) -> Self {
        Pen {
            shapes: Vec::new(),
            measure,
            least: at(f32::MAX, f32::MAX),
            most: at(f32::MIN, f32::MIN),
        }
    }

    fn reach(&mut self, spot: Spot) {
        self.least = at(self.least.x.min(spot.x), self.least.y.min(spot.y));
        self.most = at(self.most.x.max(spot.x), self.most.y.max(spot.y));
    }

    fn finish(mut self) -> Drawing {
        let by = at(2. - self.least.x, 2. - self.least.y);
        let moved = |spot: &mut Spot| *spot = at(spot.x + by.x, spot.y + by.y);
        for shape in &mut self.shapes {
            match shape {
                Shape::Rect { area, .. } => (area.x, area.y) = (area.x + by.x, area.y + by.y),
                Shape::Text { at, .. } => moved(at),
                Shape::Path { steps, .. } => steps.iter_mut().for_each(|step| match step {
                    Step::Move(a) | Step::Line(a) => moved(a),
                    Step::Curve(a, b, c) => [a, b, c].into_iter().for_each(moved),
                    Step::Close => {}
                }),
            }
        }
        Drawing {
            wide: self.most.x + by.x + 2.,
            tall: self.most.y + by.y + 2.,
            shapes: self.shapes,
        }
    }

    fn wide(&self, text: &str, size: f32, bold: bool) -> f32 {
        (self.measure)(text, size, bold)
    }

    fn rect(&mut self, area: Area, round: f32, fill: Option<Ink>, stroke: Option<Stroke>) {
        self.reach(at(area.x, area.y));
        self.reach(at(area.right(), area.bottom()));
        self.shapes.push(Shape::Rect {
            area,
            round,
            fill,
            stroke,
        });
    }

    fn path(&mut self, steps: Vec<Step>, fill: Option<Ink>, stroke: Option<Stroke>) {
        for step in &steps {
            match step {
                Step::Move(a) | Step::Line(a) => self.reach(*a),
                Step::Curve(a, b, c) => [a, b, c].into_iter().for_each(|s| self.reach(*s)),
                Step::Close => {}
            }
        }
        self.shapes.push(Shape::Path {
            steps,
            fill,
            stroke,
        });
    }

    fn shape(&mut self, spots: &[Spot], fill: Option<Ink>, stroke: Option<Stroke>) {
        let first = spots.iter().take(1).map(|s| Step::Move(*s));
        let rest = spots.iter().skip(1).map(|s| Step::Line(*s));
        self.path(
            first.chain(rest).chain([Step::Close]).collect(),
            fill,
            stroke,
        );
    }

    fn line(&mut self, from: Spot, to: Spot, stroke: Option<Stroke>) {
        self.path(vec![Step::Move(from), Step::Line(to)], None, stroke);
    }

    fn ellipse(
        &mut self,
        middle: Spot,
        rx: f32,
        ry: f32,
        fill: Option<Ink>,
        stroke: Option<Stroke>,
    ) {
        if rx == ry {
            return self.rect(Area::around(middle, rx * 2., ry * 2.), rx, fill, stroke);
        }
        self.path(ellipse(middle, rx, ry), fill, stroke);
    }

    fn text(&mut self, spot: Spot, text: &str, size: f32, bold: bool, ink: Ink, align: f32) {
        let wide = self.wide(text, size, bold);
        let left = spot.x - wide * align;
        self.reach(at(left, spot.y - size * 0.7));
        self.reach(at(left + wide, spot.y + size * 0.7));
        self.shapes.push(Shape::Text {
            at: spot,
            text: text.to_owned(),
            size,
            bold,
            ink,
            align,
        });
    }

    /// Lines of text around a middle.
    fn words(&mut self, middle: Spot, lines: &[String], size: f32, bold: bool, ink: Ink) {
        let row = size * ROW / SIZE;
        let top = middle.y - row * (lines.len() as f32 - 1.) / 2.;
        for (i, line) in lines.iter().enumerate() {
            self.text(
                at(middle.x, top + row * i as f32),
                line,
                size,
                bold,
                ink,
                0.5,
            );
        }
    }

    /// Words with a box of the page's color behind them, on top of a line.
    fn label(&mut self, middle: Spot, lines: &[String], size: f32) {
        if lines.is_empty() {
            return;
        }
        let (w, h) = self.extent(lines, size, false);
        let area = Area::around(middle, w + 8., h + 2.);
        self.rect(area, 4., Some(Ink(Hue::Back, 0.9)), None);
        self.words(middle, lines, size, false, Ink(Hue::Text, 0.85));
    }

    /// How large lines of text are.
    fn extent(&self, lines: &[String], size: f32, bold: bool) -> (f32, f32) {
        let wide = lines.iter().map(|l| self.wide(l, size, bold));
        let row = size * ROW / SIZE;
        (wide.fold(0., f32::max), row * lines.len() as f32)
    }

    /// Breaks text into lines no wider than this, where it can.
    fn wrap(&self, text: &str, size: f32, most: f32) -> Vec<String> {
        let mut out = Vec::new();
        for line in plain(text) {
            let mut row = String::new();
            for word in line.split(' ').filter(|w| !w.is_empty()) {
                let longer = match row.is_empty() {
                    true => word.to_owned(),
                    false => format!("{row} {word}"),
                };
                if !row.is_empty() && self.wide(&longer, size, false) > most {
                    out.push(std::mem::replace(&mut row, word.to_owned()));
                } else {
                    row = longer;
                }
            }
            out.push(row);
        }
        while out.last().is_some_and(String::is_empty) {
            out.pop();
        }
        out
    }

    /// A line's end at a place, coming from another. Gives how much of the line it covers.
    fn tip(&mut self, tip: Tip, to: Spot, from: Spot, stroke: Stroke) {
        let long = ((to.x - from.x).powi(2) + (to.y - from.y).powi(2))
            .sqrt()
            .max(0.01);
        let (dx, dy) = ((to.x - from.x) / long, (to.y - from.y) / long);
        // `back` along the line from its end, and `side` beside it.
        let spot =
            |back: f32, side: f32| at(to.x - dx * back - dy * side, to.y - dy * back + dx * side);
        let solid = Ink(stroke.ink.0, stroke.ink.1.max(0.7));
        let thin = line(solid, 1.3);
        let page = Some(Ink(Hue::Back, 1.));
        match tip {
            Tip::None => {}
            Tip::Arrow => {
                let spots = [spot(0., 0.), spot(9., 4.6), spot(7.4, 0.), spot(9., -4.6)];
                self.shape(&spots, Some(solid), None);
            }
            Tip::Open => {
                let steps = [
                    Step::Move(spot(8., 5.)),
                    Step::Line(to),
                    Step::Line(spot(8., -5.)),
                ];
                self.path(steps.to_vec(), None, thin);
            }
            Tip::Cross => {
                self.line(spot(1., 4.), spot(9., -4.), thin);
                self.line(spot(1., -4.), spot(9., 4.), thin);
            }
            Tip::Dot => self.ellipse(spot(4., 0.), 4., 4., Some(solid), None),
            Tip::Ring => self.ellipse(spot(4.5, 0.), 4.5, 4.5, page, thin),
            Tip::Hollow => self.shape(&[to, spot(12., 7.), spot(12., -7.)], page, thin),
            Tip::Diamond | Tip::HollowDiamond => {
                let fill = if tip == Tip::Diamond {
                    Some(solid)
                } else {
                    page
                };
                let spots = [to, spot(8., 5.), spot(16., 0.), spot(8., -5.)];
                self.shape(&spots, fill, thin);
            }
            Tip::One | Tip::ZeroOrOne => {
                self.line(spot(7., 6.), spot(7., -6.), thin);
                match tip {
                    Tip::One => self.line(spot(12., 6.), spot(12., -6.), thin),
                    _ => self.ellipse(spot(15., 0.), 4.5, 4.5, page, thin),
                }
            }
            Tip::Many | Tip::OneOrMany => {
                self.line(spot(10., 0.), spot(0., 6.5), thin);
                self.line(spot(10., 0.), spot(0., -6.5), thin);
                match tip {
                    Tip::OneOrMany => self.line(spot(13., 6.), spot(13., -6.), thin),
                    _ => self.ellipse(spot(15.5, 0.), 4.5, 4.5, page, thin),
                }
            }
        }
    }
}

/// A box with round corners as a path.
pub fn rounded(a: &Area, r: f32) -> Vec<Step> {
    let r = r.min(a.w / 2.).min(a.h / 2.);
    let k = r * (1. - ARC);
    let (x, y, right, low) = (a.x, a.y, a.right(), a.bottom());
    vec![
        Step::Move(at(x + r, y)),
        Step::Line(at(right - r, y)),
        Step::Curve(at(right - k, y), at(right, y + k), at(right, y + r)),
        Step::Line(at(right, low - r)),
        Step::Curve(at(right, low - k), at(right - k, low), at(right - r, low)),
        Step::Line(at(x + r, low)),
        Step::Curve(at(x + k, low), at(x, low - k), at(x, low - r)),
        Step::Line(at(x, y + r)),
        Step::Curve(at(x, y + k), at(x + k, y), at(x + r, y)),
        Step::Close,
    ]
}

/// How far a circle's curves reach, for a quarter of it each.
const ARC: f32 = 0.5523;

fn ellipse(m: Spot, rx: f32, ry: f32) -> Vec<Step> {
    let (cx, cy) = (rx * ARC, ry * ARC);
    let curve = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| {
        let spot = |(x, y): (f32, f32)| at(m.x + x, m.y + y);
        Step::Curve(spot(a), spot(b), spot(c))
    };
    vec![
        Step::Move(at(m.x + rx, m.y)),
        curve((rx, cy), (cx, ry), (0., ry)),
        curve((-cx, ry), (-rx, cy), (-rx, 0.)),
        curve((-rx, -cy), (-cx, -ry), (0., -ry)),
        curve((cx, -ry), (rx, -cy), (rx, 0.)),
        Step::Close,
    ]
}

/// The curves of an arc around a middle, from its start.
fn arc(m: Spot, r: f32, from: f32, to: f32) -> Vec<Step> {
    let parts = ((to - from).abs() / std::f32::consts::FRAC_PI_4)
        .ceil()
        .max(1.);
    let each = (to - from) / parts;
    let reach = 4. / 3. * (each / 4.).tan() * r;
    let spot = |a: f32| at(m.x + r * a.cos(), m.y + r * a.sin());
    let mut out = Vec::new();
    for i in 0..parts as usize {
        let (a, b) = (from + each * i as f32, from + each * (i + 1) as f32);
        let (p, q) = (spot(a), spot(b));
        out.push(Step::Curve(
            at(p.x - reach * a.sin(), p.y + reach * a.cos()),
            at(q.x + reach * b.sin(), q.y - reach * b.cos()),
            q,
        ));
    }
    out
}

/// The words of a label: its lines, without the marks that only style it.
fn plain(text: &str) -> Vec<String> {
    let mut text = text.trim();
    if text.len() > 1 && text.starts_with('"') && text.ends_with('"') {
        text = &text[1..text.len() - 1];
    }
    let mut marked = false;
    if text.len() > 1 && text.starts_with('`') && text.ends_with('`') {
        text = &text[1..text.len() - 1];
        marked = true;
    }
    let mut out = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '<'
            && let Some(tag) = crate::markup::Tag::read(rest)
        {
            if tag.name == "br" {
                out.push('\n');
            }
            rest = &rest[tag.len..];
            continue;
        }
        if let Some(after) = rest.strip_prefix("\\n") {
            out.push('\n');
            rest = after;
            continue;
        }
        // `#35;` and `#quot;`, or the same as in HTML.
        if (c == '#' || c == '&')
            && let Some(end) = rest[1..].find(';').filter(|e| (1..10).contains(e))
        {
            let name = &rest[1..end + 1];
            let number = name.bytes().all(|b| b.is_ascii_digit());
            let entity = match (c, number) {
                ('#', true) => format!("&#{name};"),
                _ => format!("&{name};"),
            };
            if let Some((_, letter)) = crate::md::entity(&entity) {
                out += &letter;
                rest = &rest[end + 2..];
                continue;
            }
        }
        rest = &rest[c.len_utf8()..];
        if !(marked && matches!(c, '*' | '_')) {
            out.push(c);
        }
    }
    let words = |line: &str| {
        // Pictures of a font that isn't here.
        let words = line.split_whitespace();
        let words = words.filter(|w| !w.contains(":fa-"));
        words.collect::<Vec<_>>().join(" ")
    };
    out.lines().map(words).collect()
}

/// A color as CSS has it.
fn color(text: &str) -> Option<Hue> {
    let text = text.trim().trim_end_matches(';').to_lowercase();
    if let Some(hex) = text.strip_prefix('#') {
        let long = match hex.len() {
            3 | 4 => hex.chars().take(3).flat_map(|c| [c, c]).collect(),
            6 | 8 => hex[..6].to_owned(),
            _ => return None,
        };
        return u32::from_str_radix(&long, 16).ok().map(Hue::Rgb);
    }
    if let Some(parts) = text.strip_prefix("rgb") {
        let inside = parts.trim_start_matches('a').trim();
        let inside = inside.strip_prefix('(')?.strip_suffix(')')?;
        let mut parts = inside.split([',', ' ']).filter(|p| !p.is_empty());
        let mut part = || parts.next()?.trim().parse::<f32>().ok();
        let (r, g, b) = (part()?, part()?, part()?);
        return Some(Hue::Rgb((r as u32) << 16 | (g as u32) << 8 | b as u32));
    }
    let known = [
        ("black", 0x000000),
        ("white", 0xffffff),
        ("red", 0xff0000),
        ("green", 0x008000),
        ("blue", 0x0000ff),
        ("yellow", 0xffff00),
        ("orange", 0xffa500),
        ("purple", 0x800080),
        ("pink", 0xffc0cb),
        ("gray", 0x808080),
        ("grey", 0x808080),
        ("lightgray", 0xd3d3d3),
        ("lightgrey", 0xd3d3d3),
        ("darkgray", 0xa9a9a9),
        ("cyan", 0x00ffff),
        ("magenta", 0xff00ff),
        ("lime", 0x00ff00),
        ("teal", 0x008080),
        ("navy", 0x000080),
        ("maroon", 0x800000),
        ("olive", 0x808000),
        ("brown", 0xa52a2a),
        ("gold", 0xffd700),
        ("lightblue", 0xadd8e6),
        ("lightgreen", 0x90ee90),
        ("lightyellow", 0xffffe0),
        ("steelblue", 0x4682b4),
        ("tomato", 0xff6347),
        ("salmon", 0xfa8072),
        ("coral", 0xff7f50),
        ("skyblue", 0x87ceeb),
        ("beige", 0xf5f5dc),
        ("aqua", 0x00ffff),
        ("violet", 0xee82ee),
        ("indigo", 0x4b0082),
        ("khaki", 0xf0e68c),
        ("lavender", 0xe6e6fa),
        ("crimson", 0xdc143c),
        ("silver", 0xc0c0c0),
    ];
    let found = known.iter().find(|(name, _)| *name == text);
    found.map(|(_, rgb)| Hue::Rgb(*rgb))
}

/// What someone asked something to look like.
#[derive(Clone, Default, Debug)]
struct Wish {
    fill: Option<Hue>,
    stroke: Option<Hue>,
    color: Option<Hue>,
    width: Option<f32>,
    dashed: bool,
    /// Classes that weren't known yet when they were put on it.
    later: Vec<String>,
}

impl Wish {
    /// Takes over what it doesn't have yet.
    fn add(&mut self, other: &Wish) {
        self.fill = self.fill.or(other.fill);
        self.stroke = self.stroke.or(other.stroke);
        self.color = self.color.or(other.color);
        self.width = self.width.or(other.width);
        self.dashed |= other.dashed;
    }

    /// `fill:#f9f,stroke:#333,stroke-width:4px`.
    fn read(&mut self, text: &str) {
        // Commas within brackets are a color's own.
        let mut depth = 0;
        let parts = text.split(|c| {
            depth += (c == '(') as i32 - (c == ')') as i32;
            depth == 0 && (c == ',' || c == ';')
        });
        for part in parts {
            let Some((name, value)) = part.split_once(':') else {
                continue;
            };
            let number = || {
                let digits = value.trim().trim_end_matches(|c: char| !c.is_ascii_digit());
                digits.parse::<f32>().ok()
            };
            match name.trim() {
                "fill" | "background" => self.fill = color(value).or(self.fill),
                "stroke" => self.stroke = color(value).or(self.stroke),
                "color" => self.color = color(value).or(self.color),
                "stroke-width" => self.width = number().or(self.width),
                "stroke-dasharray" => self.dashed = value.trim() != "0",
                _ => {}
            }
        }
    }

    /// What words are drawn in on the fill it asks for.
    fn ink(&self) -> Ink {
        match (self.color, self.fill) {
            (Some(color), _) => Ink(color, 1.),
            (None, Some(Hue::Rgb(rgb))) => {
                let part = |by: u32| (rgb >> by & 0xff) as f32 / 255.;
                let light = part(16) * 0.3 + part(8) * 0.59 + part(0) * 0.11;
                Ink(Hue::Rgb(if light > 0.55 { 0x1b1b1b } else { 0xffffff }), 1.)
            }
            _ => TEXT,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every kind is drawn, and none ever fails for being cut off in the middle, as it is
    /// while someone types it.
    #[test]
    fn half_a_diagram_is_no_trouble() {
        let measure = |text: &str, size: f32, _: bool| text.chars().count() as f32 * size * 0.55;
        let all = include_str!("../samples/diagrams.md")
            .split("```mermaid\n")
            .skip(1);
        for (n, part) in all.enumerate() {
            let source = part.split("\n```").next().unwrap();
            let drawing = draw(source, &measure).unwrap_or_else(|e| panic!("{n}: {e}"));
            assert!(
                drawing.wide > 100. && drawing.tall > 60.,
                "{n}: {drawing:?}"
            );
            for (end, _) in source.char_indices() {
                let _ = draw(&source[..end], &measure);
                // And with a piece taken out.
                let _ = draw(&(source[..end / 2].to_owned() + &source[end..]), &measure);
            }
        }
        let odd = [
            "graph TD\na-->a\na-->a",
            "graph LR\nsubgraph x\nend\nx-->x",
            "graph\nsubgraph a\nsubgraph b\nend\nend\na-->b",
            "pie\n\"a\": 0",
            "xychart\nbar [0]",
            "sankey\na,b,1\nb,a,1",
            "gantt\na : 1d\nb: 2014-01-01, 0d",
            "packet\n0-1000000: x\n5-1: y",
            "erDiagram\nA ||--|| A : x",
            "sequenceDiagram\nend\nloop\nA->>A: x\ncreate participant B\ndestroy A",
        ];
        for source in odd {
            let _ = draw(source, &measure);
        }
    }

    #[test]
    fn words_and_colors() {
        assert_eq!(plain("\"a<br/>b #quot;c#quot; #35;\""), ["a", "b \"c\" #"]);
        assert_eq!(plain("\"`**bold** x`\""), ["bold x"]);
        assert_eq!(color("#f9c"), Some(Hue::Rgb(0xff99cc)));
        assert_eq!(color("rgb(1, 2,3)"), Some(Hue::Rgb(0x010203)));
        let mut wish = Wish::default();
        wish.read("fill:rgb(1,2,3),stroke:#333,stroke-width:4px");
        assert_eq!(
            (wish.fill, wish.width),
            (Some(Hue::Rgb(0x010203)), Some(4.))
        );
    }
}
