//! Flowcharts, and states, which are drawn alike.

use std::collections::HashMap;

use super::graph::{Edge, End, Graph, Group, Link, Node, Route, Way};
use super::{
    ARC, Area, FAINT, Hue, Ink, LINE, MUTED, Pen, ROW, SIZE, Spot, Step, Stroke, TEXT, Tip, Wish,
    at, line,
};

/// The outline of a box.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum Form {
    #[default]
    Box,
    Round,
    Pill,
    Double,
    Cylinder,
    Circle,
    DoubleCircle,
    Flag,
    Diamond,
    Hexagon,
    /// Slanted sides: both to the right or the left, or in and out.
    Slant,
    SlantBack,
    Narrow,
    Wide,
    Document,
    /// Only words.
    Bare,
    /// Where states start and end, and where they part and meet.
    Start,
    Stop,
    Bar,
    Note,
}

#[derive(Clone, Default, Debug)]
struct Item {
    name: String,
    words: String,
    form: Form,
    wish: Wish,
    group: Option<usize>,
    /// Lines under the name of a state.
    more: Vec<String>,
}

#[derive(Clone, Debug)]
struct Line {
    from: End,
    to: End,
    words: String,
    start: Tip,
    end: Tip,
    thick: bool,
    dashed: bool,
    hidden: bool,
    long: usize,
    wish: Wish,
}

#[derive(Default, Debug)]
struct Cluster {
    name: String,
    title: String,
    parent: Option<usize>,
    way: Option<Way>,
    wish: Wish,
    /// Beside others like it in one state.
    region: bool,
}

#[derive(Default)]
struct Chart {
    way: Way,
    items: Vec<Item>,
    clusters: Vec<Cluster>,
    lines: Vec<Line>,
    classes: HashMap<String, Wish>,
}

const FORMS: &[(&str, &str, Form)] = &[
    ("(((", ")))", Form::DoubleCircle),
    ("((", "))", Form::Circle),
    ("([", "])", Form::Pill),
    ("[[", "]]", Form::Double),
    ("[(", ")]", Form::Cylinder),
    ("{{", "}}", Form::Hexagon),
    ("[/", "/]", Form::Slant),
    ("[/", "\\]", Form::Narrow),
    ("[\\", "\\]", Form::SlantBack),
    ("[\\", "/]", Form::Wide),
    ("(", ")", Form::Round),
    ("[", "]", Form::Box),
    ("{", "}", Form::Diamond),
    (">", "]", Form::Flag),
];

/// The forms that have names.
fn named(name: &str) -> Form {
    match name {
        "rounded" | "event" => Form::Round,
        "stadium" | "pill" | "terminal" => Form::Pill,
        "subproc" | "fr-rect" | "subprocess" | "subroutine" | "framed-rectangle" => Form::Double,
        "cyl" | "cylinder" | "database" | "db" | "h-cyl" | "das" | "lin-cyl" | "disk" => {
            Form::Cylinder
        }
        "circle" | "circ" => Form::Circle,
        "dbl-circ" | "double-circle" => Form::DoubleCircle,
        "odd" => Form::Flag,
        "diam" | "diamond" | "decision" | "question" => Form::Diamond,
        "hex" | "hexagon" | "prepare" => Form::Hexagon,
        "lean-r" | "lean-right" | "in-out" => Form::Slant,
        "lean-l" | "lean-left" | "out-in" => Form::SlantBack,
        "trap-b" | "trapezoid" | "priority" | "trapezoid-bottom" => Form::Narrow,
        "trap-t" | "inv-trapezoid" | "manual" | "trapezoid-top" => Form::Wide,
        "doc" | "document" | "docs" | "documents" | "st-doc" | "lin-doc" => Form::Document,
        "text" => Form::Bare,
        "sm-circ" | "small-circle" | "start" => Form::Start,
        "fr-circ" | "framed-circle" | "stop" => Form::Stop,
        "fork" | "join" => Form::Bar,
        _ => Form::Box,
    }
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(
            c,
            '_' | '.' | '*' | '+' | '!' | '#' | '$' | '\'' | '?' | '`'
        )
}

impl Chart {
    fn item(&mut self, name: &str, group: Option<usize>) -> usize {
        if let Some(found) = self.items.iter().position(|i| i.name == name) {
            return found;
        }
        self.items.push(Item {
            name: name.to_owned(),
            words: name.to_owned(),
            group,
            ..Item::default()
        });
        self.items.len() - 1
    }

    fn end(&mut self, name: &str, group: Option<usize>) -> End {
        match self.clusters.iter().position(|c| c.name == name) {
            Some(cluster) => End::Group(cluster),
            None => End::Node(self.item(name, group)),
        }
    }

    /// The boxes at the start of a statement, with `&` between, and what is after them.
    fn boxes<'t>(
        &mut self,
        mut rest: &'t str,
        group: Option<usize>,
    ) -> Option<(Vec<End>, &'t str)> {
        let mut out = Vec::new();
        loop {
            rest = rest.trim_start();
            let mut len = 0;
            for (i, c) in rest.char_indices() {
                // A line can come right after a name, and a name can have one dash in it.
                let next = rest[i + c.len_utf8()..].chars().next();
                let dash = c == '-' && i > 0 && next.is_some_and(is_name);
                let slash = c == '/' && next.is_some_and(is_name);
                if !(is_name(c) || dash || slash) {
                    break;
                }
                len = i + c.len_utf8();
            }
            if len == 0 {
                return None;
            }
            let name = &rest[..len];
            rest = &rest[len..];
            let end = self.end(name, group);
            if let Some(inside) = rest.strip_prefix("@{") {
                let close = inside.find('}')?;
                if let End::Node(item) = end {
                    self.about(item, &inside[..close]);
                }
                rest = &inside[close + 1..];
            }
            for (open, close, form) in FORMS {
                let Some(inside) = rest.strip_prefix(open) else {
                    continue;
                };
                // Quoted words can have brackets in them.
                let from = match inside.trim_start().starts_with('"') {
                    true => {
                        let first = inside.find('"')? + 1;
                        first + inside[first..].find('"')? + 1
                    }
                    false => 0,
                };
                let Some(len) = inside[from..].find(close).map(|i| from + i) else {
                    continue;
                };
                // `[/a\]` isn't `[/a/]` with more after it.
                if inside[..len].contains(']') && !inside.trim_start().starts_with('"') {
                    continue;
                }
                if let End::Node(item) = end {
                    self.items[item].words = inside[..len].to_owned();
                    self.items[item].form = *form;
                }
                rest = &inside[len + close.len()..];
                break;
            }
            if let Some(after) = rest.strip_prefix(":::") {
                let len = after.find(|c: char| !is_name(c) && c != '-' && c != ',');
                let len = len.unwrap_or(after.len());
                self.wear(end, &after[..len]);
                rest = &after[len..];
            }
            out.push(end);
            match rest.trim_start().strip_prefix('&') {
                Some(after) => rest = after,
                None => return Some((out, rest)),
            }
        }
    }

    fn about(&mut self, item: usize, text: &str) {
        for part in text.split(',') {
            let Some((name, value)) = part.split_once(':') else {
                continue;
            };
            let value = value.trim().trim_matches('"');
            match name.trim() {
                "shape" => self.items[item].form = named(value),
                "label" => self.items[item].words = value.to_owned(),
                _ => {}
            }
        }
    }

    /// Puts classes on something; the first word on it wins over the classes.
    fn wear(&mut self, end: End, classes: &str) {
        for class in classes.split(',') {
            let Some(look) = self.classes.get(class.trim()).cloned() else {
                // It can be told what it looks like later.
                let wish = self.wish(end);
                wish.later.push(class.trim().to_owned());
                continue;
            };
            self.wish(end).add(&look);
        }
    }

    fn wish(&mut self, end: End) -> &mut Wish {
        match end {
            End::Node(n) => &mut self.items[n].wish,
            End::Group(g) => &mut self.clusters[g].wish,
        }
    }

    fn named_end(&self, name: &str) -> Option<End> {
        let cluster = self.clusters.iter().position(|c| c.name == name);
        let item = || self.items.iter().position(|i| i.name == name);
        cluster.map(End::Group).or_else(|| item().map(End::Node))
    }

    /// `style`, `classDef` and `class`, which are the same for states.
    fn styled(&mut self, statement: &str, later: &mut Vec<(String, String)>) -> bool {
        let mut words = statement.splitn(3, char::is_whitespace);
        let first = words.next().unwrap_or("");
        let (name, rest) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
        match first {
            "classDef" => {
                for name in name.split(',') {
                    let mut wish = Wish::default();
                    wish.read(rest);
                    self.classes.insert(name.to_owned(), wish);
                }
            }
            "class" => {
                let names = name.split(',').map(str::trim);
                later.extend(names.map(|n| (n.to_owned(), rest.trim().to_owned())));
            }
            "style" => {
                for name in name.split(',') {
                    let end = self.end(name.trim(), None);
                    self.wish(end).read(rest);
                }
            }
            "linkStyle" => {
                for number in name.split(',') {
                    let all = number == "default";
                    let number = number.parse().unwrap_or(usize::MAX);
                    for (i, line) in self.lines.iter_mut().enumerate() {
                        if all || i == number {
                            line.wish.read(rest);
                        }
                    }
                }
            }
            "click" | "accTitle:" | "accDescr:" | "href" | "accTitle" | "accDescr" => {}
            _ => return false,
        }
        true
    }

    fn dress(&mut self, later: Vec<(String, String)>) {
        for (name, classes) in later {
            if let Some(end) = self.named_end(&name) {
                self.wear(end, &classes);
            }
        }
        let classes = &self.classes;
        let plain = classes.get("default").cloned();
        let clusters = self.clusters.iter_mut().map(|c| &mut c.wish);
        for wish in self.items.iter_mut().map(|i| &mut i.wish).chain(clusters) {
            for class in std::mem::take(&mut wish.later) {
                if let Some(look) = classes.get(&class) {
                    wish.add(look);
                }
            }
        }
        if let Some(plain) = plain {
            self.items.iter_mut().for_each(|i| i.wish.add(&plain));
        }
    }
}

/// A line between boxes at the start of a text: how it looks, and what is after it.
fn arrow(rest: &str) -> Option<(Line, &str)> {
    let rest = rest.trim_start();
    // A name for the line itself.
    let rest = match rest.split_once('@') {
        Some((name, after)) if name.chars().all(|c| c.is_alphanumeric()) && !name.is_empty() => {
            after
        }
        _ => rest,
    };
    let mut line = Line {
        from: End::Node(0),
        to: End::Node(0),
        words: String::new(),
        start: Tip::None,
        end: Tip::None,
        thick: false,
        dashed: false,
        hidden: false,
        long: 1,
        wish: Wish::default(),
    };
    let tip = |c: Option<char>| match c {
        Some('>' | '<') => Tip::Arrow,
        Some('x') => Tip::Cross,
        Some('o') => Tip::Dot,
        _ => Tip::None,
    };
    let mut at = 0;
    let first = rest.chars().next()?;
    if matches!(first, '<' | 'x' | 'o') {
        line.start = tip(Some(first));
        at = 1;
    }
    // The part made of dashes, dots or such, and how many of them there are.
    let run = |from: usize| {
        let of = |c: char| matches!(c, '-' | '=' | '.' | '~');
        let len = rest[from..].find(|c| !of(c)).unwrap_or(rest.len() - from);
        &rest[from..from + len]
    };
    let mut body = run(at);
    if body.len() < 2 || !matches!(body.as_bytes()[0], b'-' | b'=' | b'~') {
        return None;
    }
    if body.starts_with("~~~") {
        line.hidden = true;
        return Some((line, &rest[at + body.len()..]));
    }
    line.thick = body.starts_with("==");
    line.dashed = body.contains('.');
    at += body.len();
    let next = rest[at..].chars().next();
    let closed = tip(next).max_some(next == Some('>'));
    let ends = |body: &str| match body.contains('.') {
        true => body.starts_with("-.") && body.ends_with(".-"),
        false => body.len() >= 3,
    };
    let after_tip = rest[at..].chars().nth(1);
    let real_tip =
        closed && (next == Some('>') || after_tip.is_none_or(|c| c.is_whitespace() || c == '|'));
    if real_tip {
        line.end = tip(next);
        at += 1;
    } else if !ends(body) {
        // Its words are in the middle: `-- words -->`.
        let close = match (line.thick, line.dashed) {
            (true, _) => "==",
            (_, true) => ".-",
            _ => "--",
        };
        let inside = &rest[at..];
        let end = inside.find(close)?;
        line.words = inside[..end].trim().to_owned();
        at += end;
        body = run(at);
        at += body.len();
        let next = rest[at..].chars().next();
        if tip(next) != Tip::None {
            line.end = tip(next);
            at += 1;
        }
    }
    // More dashes make it go further.
    line.long = match line.dashed {
        true => body.matches('.').count().max(1),
        false => (body.len() + (line.end != Tip::None) as usize)
            .saturating_sub(2)
            .max(1),
    };
    let mut rest = &rest[at..];
    if let Some(inside) = rest.trim_start().strip_prefix('|') {
        let end = inside.find('|')?;
        line.words = inside[..end].trim().to_owned();
        rest = &inside[end + 1..];
    }
    Some((line, rest))
}

trait MaxSome {
    fn max_some(self, or: bool) -> bool;
}

impl MaxSome for Tip {
    fn max_some(self, or: bool) -> bool {
        or || self != Tip::None
    }
}

pub fn draw(first: &str, lines: &[&str], pen: &mut Pen) -> Result<(), String> {
    let mut chart = Chart::default();
    let (head, rest) = first.split_once(';').unwrap_or((first, ""));
    if let Some(way) = head.split_whitespace().nth(1).and_then(Way::read) {
        chart.way = way;
    }
    let mut open: Vec<usize> = Vec::new();
    let mut later = Vec::new();
    // A label in quotes can go over lines.
    let mut all = Vec::new();
    let mut held = String::new();
    for text in std::iter::once(&rest).chain(lines) {
        if !held.is_empty() {
            held.push_str("<br>");
        }
        held.push_str(text.trim());
        if held.matches('"').count().is_multiple_of(2) {
            all.push(std::mem::take(&mut held));
        }
    }
    all.push(held);
    for text in &all {
        let mut quoted = false;
        let statements = text.split(|c| {
            quoted ^= c == '"';
            c == ';' && !quoted
        });
        // `#quot;` has one too.
        let whole = text.contains('#') && !text.trim_end().ends_with(';');
        let statements: Vec<&str> = match whole {
            true => vec![text],
            false => statements.collect(),
        };
        for statement in statements {
            let statement = statement.trim();
            let group = open.last().copied();
            if statement.is_empty() || chart.styled(statement, &mut later) {
                continue;
            }
            if statement == "end" {
                open.pop();
                continue;
            }
            if let Some(way) = statement.strip_prefix("direction ") {
                let way = Way::read(way.trim());
                match group {
                    Some(group) => chart.clusters[group].way = way,
                    None => chart.way = way.unwrap_or(chart.way),
                }
                continue;
            }
            if let Some(about) = statement.strip_prefix("subgraph") {
                let about = about.trim();
                let (name, title) = match about.split_once('[') {
                    Some((name, title)) => (name.trim(), title.trim_end_matches(']')),
                    None => (about.trim_matches('"'), about),
                };
                // Something may have led to it before.
                let used = chart
                    .items
                    .iter()
                    .position(|i| i.name == name && !name.is_empty());
                chart.clusters.push(Cluster {
                    name: name.to_owned(),
                    title: title.to_owned(),
                    parent: group,
                    ..Cluster::default()
                });
                let cluster = chart.clusters.len() - 1;
                if let Some(used) = used {
                    chart.replace(used, cluster);
                }
                open.push(cluster);
                continue;
            }
            let Some((mut from, mut rest)) = chart.boxes(statement, group) else {
                continue;
            };
            for end in &from {
                if let (End::Node(n), Some(group)) = (end, group) {
                    chart.items[*n].group = Some(group);
                }
            }
            while let Some((line, after)) = arrow(rest) {
                let Some((to, after)) = chart.boxes(after, group) else {
                    break;
                };
                for end in &to {
                    if let (End::Node(n), Some(group)) = (end, group) {
                        chart.items[*n].group = Some(group);
                    }
                }
                for a in &from {
                    for b in &to {
                        chart.lines.push(Line {
                            from: *a,
                            to: *b,
                            ..line.clone()
                        });
                    }
                }
                (from, rest) = (to, after);
            }
        }
    }
    chart.dress(later);
    chart.put(pen);
    Ok(())
}

impl Chart {
    /// Something that was taken for a box is a group.
    fn replace(&mut self, item: usize, cluster: usize) {
        for line in &mut self.lines {
            for end in [&mut line.from, &mut line.to] {
                match *end {
                    End::Node(n) if n == item => *end = End::Group(cluster),
                    End::Node(n) if n > item => *end = End::Node(n - 1),
                    _ => {}
                }
            }
        }
        self.clusters[cluster].wish = self.items.remove(item).wish;
    }

    /// Lays it out and draws it.
    fn put(&self, pen: &mut Pen) {
        let mut graph = Graph {
            way: self.way,
            ..Graph::default()
        };
        let mut words = Vec::new();
        for item in &self.items {
            let lines = pen.wrap(&item.words, SIZE, 210.);
            let (w, h) = pen.extent(&lines, SIZE, !item.more.is_empty());
            let more: Vec<String> = item
                .more
                .iter()
                .flat_map(|m| pen.wrap(m, 12.5, 240.))
                .collect();
            let (mw, mh) = pen.extent(&more, 12.5, false);
            let (w, h) = match more.is_empty() {
                true => (w, h),
                false => (w.max(mw), h + mh + 9.),
            };
            let (size, edge) = size(item.form, w, h);
            graph.nodes.push(Node {
                size,
                edge,
                group: item.group,
            });
            words.push((lines, more));
        }
        for cluster in &self.clusters {
            let title = pen.wrap(&cluster.title, 13., 400.);
            graph.groups.push(Group {
                parent: cluster.parent,
                title: match title.is_empty() {
                    true => (0., 0.),
                    false => pen.extent(&title, 13., true),
                },
                way: cluster.way,
            });
        }
        let mut labels = Vec::new();
        for line in &self.lines {
            let lines = pen.wrap(&line.words, 12.5, 180.);
            graph.links.push(Link {
                from: line.from,
                to: line.to,
                label: pen.extent(&lines, 12.5, false),
                long: line.long,
            });
            labels.push(lines);
        }
        let placed = graph.lay();

        // The ones inside others come after them.
        let depth = |mut group: usize| {
            let mut depth = 0;
            while let Some(parent) = self.clusters[group].parent {
                (group, depth) = (parent, depth + 1);
            }
            depth
        };
        let mut order: Vec<usize> = (0..self.clusters.len()).collect();
        order.sort_by_key(|g| depth(*g));
        for group in order {
            let (cluster, area) = (&self.clusters[group], placed.groups[group]);
            let stroke = Stroke {
                ink: cluster
                    .wish
                    .stroke
                    .map_or(Ink(Hue::Text, 0.18), |s| Ink(s, 1.)),
                width: cluster.wish.width.unwrap_or(1.),
                dashed: cluster.region || cluster.wish.dashed,
            };
            let fill = cluster
                .wish
                .fill
                .map_or(Ink(Hue::Text, 0.035), |f| Ink(f, 1.));
            pen.rect(area, 10., Some(fill), Some(stroke));
        }
        for (line, route) in self.lines.iter().zip(&placed.routes) {
            if line.hidden {
                continue;
            }
            let stroke = Stroke {
                ink: line.wish.stroke.map_or(LINE, |s| Ink(s, 1.)),
                width: line
                    .wish
                    .width
                    .unwrap_or(if line.thick { 2.6 } else { 1.4 }),
                dashed: line.dashed || line.wish.dashed,
            };
            follow(pen, route, [line.start, line.end], stroke);
        }
        for (cluster, area) in self.clusters.iter().zip(&placed.groups) {
            let title = pen.wrap(&cluster.title, 13., 400.);
            if title.is_empty() {
                continue;
            }
            let (w, h) = pen.extent(&title, 13., true);
            let (ink, fill) = match cluster.wish.fill {
                Some(fill) => (cluster.wish.ink(), Ink(fill, 1.)),
                None => (MUTED, Ink(Hue::Text, 0.035)),
            };
            // Lines that pass don't go through the words.
            let place = Area::new(area.x + 9., area.y + 9., w + 8., h);
            pen.rect(place, 3., Some(Ink(Hue::Back, 1.)), None);
            pen.rect(place, 3., Some(fill), None);
            pen.words(place.middle(), &title, 13., true, ink);
        }
        for ((item, area), (lines, more)) in self.items.iter().zip(&placed.nodes).zip(&words) {
            put(pen, item, *area, lines, more);
        }
        for (label, route) in labels.iter().zip(&placed.routes) {
            if let Some(middle) = route.label {
                pen.label(middle, label, 12.5);
            }
        }
    }
}

/// Draws a line along its way, bending smoothly.
pub(super) fn follow(pen: &mut Pen, route: &Route, tips: [Tip; 2], stroke: Stroke) {
    let mut spots = route.spots.clone();
    let count = spots.len();
    if count < 2 {
        return;
    }
    // Lines meet boxes straight on.
    let back = |tip: Tip| match tip {
        Tip::Arrow => 6.,
        Tip::Hollow => 11.,
        Tip::Diamond | Tip::HollowDiamond => 15.,
        _ => 0.,
    };
    let ends = [spots[0], spots[count - 1]];
    let around = route.around && count == 4;
    let toward = |to: Spot, from: Spot| match route.across ^ around {
        true => at((from.x - to.x).signum(), 0.),
        false => at(0., (from.y - to.y).signum()),
    };
    let ways = [toward(ends[0], spots[1]), toward(ends[1], spots[count - 2])];
    for (i, way) in ways.iter().enumerate() {
        let spot = &mut spots[if i == 0 { 0 } else { count - 1 }];
        let by = back(tips[i]);
        *spot = at(spot.x + way.x * by, spot.y + way.y * by);
    }
    let mut steps = vec![Step::Move(spots[0])];
    // One to itself is a loop on its side.
    if around {
        steps.push(Step::Curve(spots[1], spots[2], spots[3]));
    } else {
        for pair in spots.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let middle = at((a.x + b.x) / 2., (a.y + b.y) / 2.);
            steps.push(match route.across {
                _ if (a.x - b.x).abs() < 0.3 || (a.y - b.y).abs() < 0.3 => Step::Line(b),
                true => Step::Curve(at(middle.x, a.y), at(middle.x, b.y), b),
                false => Step::Curve(at(a.x, middle.y), at(b.x, middle.y), b),
            });
        }
    }
    pen.path(steps, None, Some(stroke));
    for i in 0..2 {
        let from = at(ends[i].x + ways[i].x * 20., ends[i].y + ways[i].y * 20.);
        pen.tip(tips[i], ends[i], from, stroke);
    }
}

/// How large a box is around words of this size.
fn size(form: Form, w: f32, h: f32) -> ((f32, f32), Edge) {
    let straight = |w: f32, h: f32| ((w.max(44.), h.max(38.)), Edge::Straight);
    match form {
        Form::Box | Form::Flag | Form::Note => straight(w + 28., h + 18.),
        Form::Round => straight(w + 30., h + 18.),
        Form::Pill => straight(w + 38., h + 18.),
        Form::Double => straight(w + 44., h + 18.),
        Form::Cylinder => straight(w + 28., h + 36.),
        Form::Hexagon | Form::Slant | Form::SlantBack => straight(w + 50., h + 18.),
        Form::Narrow | Form::Wide => straight(w + 56., h + 18.),
        Form::Document => straight(w + 28., h + 28.),
        Form::Bare => ((w + 8., h + 4.), Edge::Straight),
        Form::Circle | Form::DoubleCircle => {
            let wide = (w * w + h * h).sqrt() + if form == Form::Circle { 14. } else { 24. };
            ((wide.max(40.), wide.max(40.)), Edge::Round)
        }
        Form::Diamond => {
            // Words fit into the middle half of it.
            let (w, h) = (w + h * 0.9 + 26., h + w * 0.42 + 22.);
            ((w.max(60.), h.max(52.)), Edge::Diamond)
        }
        Form::Start => ((16., 16.), Edge::Round),
        Form::Stop => ((20., 20.), Edge::Round),
        Form::Bar => ((70., 7.), Edge::Straight),
    }
}

fn put(pen: &mut Pen, item: &Item, area: Area, lines: &[String], more: &[String]) {
    let wish = &item.wish;
    let accent = match item.form {
        Form::Note => Hue::Series(2),
        _ => Hue::Accent,
    };
    let fill = Some(wish.fill.map_or(Ink(accent, 0.09), |f| Ink(f, 1.)));
    let stroke = Some(Stroke {
        ink: wish.stroke.map_or(Ink(accent, 0.6), |s| Ink(s, 1.)),
        width: wish.width.unwrap_or(1.3),
        dashed: wish.dashed,
    });
    // Lines behind it don't show through.
    let page = Some(Ink(Hue::Back, 1.));
    let Area { x, y, w, h } = area;
    let (right, bottom, mid) = (area.right(), area.bottom(), area.middle());
    let slant = (h * 0.32).min(16.);
    let mut middle = mid;
    let corners = |tl: f32, tr: f32, br: f32, bl: f32| {
        [
            at(x + tl, y),
            at(right - tr, y),
            at(right - br, bottom),
            at(x + bl, bottom),
        ]
    };
    let mut poly = |spots: &[Spot]| {
        pen.shape(spots, page, None);
        pen.shape(spots, fill, stroke);
    };
    match item.form {
        Form::Bare => {}
        Form::Start => pen.ellipse(mid, w / 2., h / 2., Some(wish.ink()), None),
        Form::Stop => {
            pen.ellipse(mid, w / 2., h / 2., page, line(TEXT, 1.4));
            pen.ellipse(mid, w / 2. - 4.5, h / 2. - 4.5, Some(TEXT), None);
        }
        Form::Bar => pen.rect(area, 3., Some(Ink(Hue::Text, 0.8)), None),
        Form::Diamond => poly(&[
            at(mid.x, y),
            at(right, mid.y),
            at(mid.x, bottom),
            at(x, mid.y),
        ]),
        Form::Hexagon => {
            let c = corners(slant, slant, slant, slant);
            poly(&[c[0], c[1], at(right, mid.y), c[2], c[3], at(x, mid.y)]);
        }
        Form::Slant => poly(&corners(slant, 0., slant, 0.)),
        Form::SlantBack => poly(&corners(0., slant, 0., slant)),
        Form::Narrow => poly(&corners(slant, slant, 0., 0.)),
        Form::Wide => poly(&corners(0., 0., slant, slant)),
        Form::Flag => {
            let c = corners(0., 0., 0., 0.);
            poly(&[c[0], c[1], c[2], c[3], at(x + slant * 0.8, mid.y)]);
            middle.x += slant * 0.3;
        }
        Form::Circle | Form::DoubleCircle => {
            pen.ellipse(mid, w / 2., h / 2., page, None);
            pen.ellipse(mid, w / 2., h / 2., fill, stroke);
            if item.form == Form::DoubleCircle {
                pen.ellipse(mid, w / 2. - 5., h / 2. - 5., None, stroke);
            }
        }
        Form::Cylinder => {
            let deep = 7.;
            let (half, reach) = (w / 2., w / 2. * ARC);
            let (top, low) = (y + deep, bottom - deep);
            let bow = |to: f32, from: f32, level: f32, by: f32| {
                let way = (to - from).signum();
                [
                    Step::Curve(
                        at(from, level + by * ARC),
                        at(mid.x - way * reach, level + by),
                        at(mid.x, level + by),
                    ),
                    Step::Curve(
                        at(mid.x + way * reach, level + by),
                        at(to, level + by * ARC),
                        at(to, level),
                    ),
                ]
            };
            let _ = half;
            let mut steps = vec![Step::Move(at(x, top))];
            steps.extend(bow(right, x, top, -deep));
            steps.push(Step::Line(at(right, low)));
            steps.extend(bow(x, right, low, deep));
            steps.push(Step::Close);
            pen.path(steps.clone(), page, None);
            pen.path(steps, fill, stroke);
            let mut lid = vec![Step::Move(at(x, top))];
            lid.extend(bow(right, x, top, deep));
            pen.path(lid, None, stroke);
            middle.y += deep / 2.;
        }
        Form::Document => {
            let wave = 7.;
            let low = bottom - wave;
            let steps = vec![
                Step::Move(at(x, y)),
                Step::Line(at(right, y)),
                Step::Line(at(right, low)),
                Step::Curve(
                    at(right - w * 0.25, low - wave * 1.6),
                    at(mid.x, low - wave),
                    at(mid.x, low),
                ),
                Step::Curve(
                    at(mid.x - w * 0.1, low + wave * 1.4),
                    at(x + w * 0.15, low + wave * 1.4),
                    at(x, low),
                ),
                Step::Close,
            ];
            pen.path(steps.clone(), page, None);
            pen.path(steps, fill, stroke);
            middle.y -= wave / 2.;
        }
        form => {
            let round = match form {
                Form::Round => 11.,
                Form::Pill => h / 2.,
                Form::Note => 3.,
                _ => 5.,
            };
            pen.rect(area, round, page, None);
            pen.rect(area, round, fill, stroke);
            if form == Form::Double {
                for x in [x + 8., right - 8.] {
                    pen.line(at(x, y), at(x, bottom), stroke);
                }
            }
        }
    }
    if matches!(item.form, Form::Start | Form::Stop | Form::Bar) {
        return;
    }
    if more.is_empty() {
        return pen.words(middle, lines, SIZE, false, wish.ink());
    }
    let (_, head) = pen.extent(lines, SIZE, true);
    pen.words(at(mid.x, y + 9. + head / 2.), lines, SIZE, true, wish.ink());
    let under = y + 9. + head + 4.;
    pen.line(at(x, under), at(right, under), line(FAINT, 1.));
    let ink = Ink(wish.ink().0, 0.8);
    let row = 12.5 * ROW / SIZE;
    for (i, words) in more.iter().enumerate() {
        let y = under + 5. + row * (i as f32 + 0.5);
        pen.text(at(mid.x, y), words, 12.5, false, ink, 0.5);
    }
}

// ---- states

pub fn states(lines: &[&str], pen: &mut Pen) -> Result<(), String> {
    let mut chart = Chart::default();
    let mut open: Vec<usize> = Vec::new();
    // The part of each that `--` divided, if it did.
    let mut parts: Vec<Option<usize>> = Vec::new();
    let mut later = Vec::new();
    let mut note: Option<(End, String)> = None;
    let mut ends = 0;
    let add_note = |chart: &mut Chart, end: End, words: &str, group: Option<usize>| {
        let name = format!("note {}", chart.items.len());
        let item = chart.item(&name, group);
        if let End::Node(n) = end {
            chart.items[item].group = chart.items[n].group;
        }
        chart.items[item].form = Form::Note;
        chart.items[item].words = words.trim().to_owned();
        chart.lines.push(Line {
            from: end,
            to: End::Node(item),
            words: String::new(),
            start: Tip::None,
            end: Tip::None,
            thick: false,
            dashed: true,
            hidden: false,
            long: 1,
            wish: Wish::default(),
        });
    };
    for text in lines {
        let text = text.trim().trim_end_matches(';').trim();
        let group = parts.last().copied().flatten().or(open.last().copied());
        if let Some((end, words)) = &mut note {
            if text == "end note" {
                let (end, words) = (*end, std::mem::take(words));
                add_note(&mut chart, end, &words, group);
                note = None;
            } else {
                if !words.is_empty() {
                    words.push_str("<br>");
                }
                words.push_str(text);
            }
            continue;
        }
        if text == "}" {
            open.pop();
            parts.pop();
            continue;
        }
        if text == "--" {
            // What there was so far goes into a part of its own.
            let Some(&whole) = open.last() else { continue };
            let part = |chart: &mut Chart| {
                chart.clusters.push(Cluster {
                    parent: Some(whole),
                    region: true,
                    ..Cluster::default()
                });
                chart.clusters.len() - 1
            };
            if parts.last().is_some_and(Option::is_none) {
                let first = part(&mut chart);
                for item in &mut chart.items {
                    if item.group == Some(whole) {
                        item.group = Some(first);
                    }
                }
                for (i, cluster) in chart.clusters.iter_mut().enumerate() {
                    if cluster.parent == Some(whole) && i != first {
                        cluster.parent = Some(first);
                    }
                }
            }
            let next = part(&mut chart);
            if let Some(last) = parts.last_mut() {
                *last = Some(next);
            }
            continue;
        }
        if chart.styled(text, &mut later) || text.starts_with("hide ") || text.starts_with("scale ")
        {
            continue;
        }
        if let Some(way) = text.strip_prefix("direction ") {
            match open.last() {
                Some(group) => chart.clusters[*group].way = Way::read(way.trim()),
                None => chart.way = Way::read(way.trim()).unwrap_or(chart.way),
            }
            continue;
        }
        if let Some(about) = text.strip_prefix("note ") {
            let about = about.trim();
            let of = about.split_once(" of ").map_or(about, |(_, of)| of);
            let (name, words) = of.split_once(':').unwrap_or((of, ""));
            let end = chart.end(name.trim(), group);
            match of.contains(':') {
                true => add_note(&mut chart, end, words, group),
                false => note = Some((end, String::new())),
            }
            continue;
        }
        if let Some(about) = text.strip_prefix("state ") {
            let opens = about.trim_end().ends_with('{');
            let about = about.trim().trim_end_matches('{').trim();
            let (words, name) = match about.split_once(" as ") {
                Some((words, name)) => (words.trim().trim_matches('"'), name.trim()),
                None => (about.trim_matches('"'), about.trim_matches('"')),
            };
            let (name, form) = match name.split_once("<<") {
                Some((name, form)) => (name.trim(), form.trim_end_matches(">>")),
                None => (name, ""),
            };
            let words = words.split("<<").next().unwrap_or(words).trim();
            if opens {
                let used = chart.items.iter().position(|i| i.name == name);
                chart.clusters.push(Cluster {
                    name: name.to_owned(),
                    title: words.to_owned(),
                    parent: group,
                    ..Cluster::default()
                });
                let cluster = chart.clusters.len() - 1;
                if let Some(used) = used {
                    chart.replace(used, cluster);
                }
                open.push(cluster);
                parts.push(None);
                continue;
            }
            let item = chart.item(name, group);
            chart.items[item].words = words.to_owned();
            chart.items[item].form = match form {
                "fork" | "join" => Form::Bar,
                "choice" => Form::Diamond,
                _ => Form::Round,
            };
            if form == "choice" {
                chart.items[item].words.clear();
            }
            continue;
        }
        let mut place = |chart: &mut Chart, text: &str, starts: bool| {
            let (name, class) = text.trim().split_once(":::").unwrap_or((text.trim(), ""));
            let end = if name == "[*]" {
                // Each part of it has its own.
                let kind = if starts { "start" } else { "end" };
                let id = format!("[*] {kind} {group:?}");
                let item = chart.item(&id, group);
                chart.items[item].form = if starts { Form::Start } else { Form::Stop };
                ends += 1;
                End::Node(item)
            } else {
                let end = chart.end(name.trim(), group);
                if let End::Node(n) = end
                    && chart.items[n].form == Form::Box
                {
                    chart.items[n].form = Form::Round;
                }
                end
            };
            if !class.is_empty() {
                chart.wear(end, class);
            }
            end
        };
        if let Some((from, to)) = text.split_once("-->") {
            let (to, words) = match to.replace(":::", "\u{1}").split_once(':') {
                Some((to, words)) => (to.replace('\u{1}', ":::"), words.replace('\u{1}', ":::")),
                None => (to.to_owned(), String::new()),
            };
            let from = place(&mut chart, from, true);
            let to = place(&mut chart, &to, false);
            chart.lines.push(Line {
                from,
                to,
                words,
                start: Tip::None,
                end: Tip::Arrow,
                thick: false,
                dashed: false,
                hidden: false,
                long: 1,
                wish: Wish::default(),
            });
        } else if let Some((name, words)) = text.split_once(" : ").or(text.split_once(':'))
            && !words.starts_with("::")
        {
            if let End::Node(n) = place(&mut chart, name, true) {
                let item = &mut chart.items[n];
                match item.words == item.name {
                    true => item.words = words.trim().to_owned(),
                    false => item.more.push(words.trim().to_owned()),
                }
            }
        } else if !text.is_empty() {
            place(&mut chart, text, true);
        }
    }
    for item in &mut chart.items {
        if matches!(item.form, Form::Start | Form::Stop) {
            item.words.clear();
        }
    }
    let _ = ends;
    chart.dress(later);
    chart.put(pen);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_between_boxes() {
        let read = |text: &str| {
            let (line, rest) = arrow(text).unwrap();
            (
                line.start,
                line.end,
                line.words,
                line.long,
                rest.trim().to_owned(),
            )
        };
        let line =
            |s, e, words: &str, long, rest: &str| (s, e, words.to_owned(), long, rest.to_owned());
        assert_eq!(read("--> B"), line(Tip::None, Tip::Arrow, "", 1, "B"));
        assert_eq!(read("---B"), line(Tip::None, Tip::None, "", 1, "B"));
        assert_eq!(
            read("-->|yes| B"),
            line(Tip::None, Tip::Arrow, "yes", 1, "B")
        );
        assert_eq!(
            read("-- no way --> B"),
            line(Tip::None, Tip::Arrow, "no way", 1, "B")
        );
        assert_eq!(read("----> B"), line(Tip::None, Tip::Arrow, "", 3, "B"));
        assert_eq!(
            read("-. maybe .-> B"),
            line(Tip::None, Tip::Arrow, "maybe", 1, "B")
        );
        assert_eq!(read("-.-> B"), line(Tip::None, Tip::Arrow, "", 1, "B"));
        assert_eq!(read("<--> B"), line(Tip::Arrow, Tip::Arrow, "", 1, "B"));
        assert_eq!(read("--x B"), line(Tip::None, Tip::Cross, "", 1, "B"));
        assert_eq!(read("==> B"), line(Tip::None, Tip::Arrow, "", 1, "B"));
        assert_eq!(read("== t ==> B"), line(Tip::None, Tip::Arrow, "t", 1, "B"));
        assert_eq!(read("---oB"), line(Tip::None, Tip::None, "", 1, "oB"));
    }

    #[test]
    fn boxes_and_their_words() {
        let mut chart = Chart::default();
        let (ends, rest) = chart
            .boxes("a-b[\"x [y]\"] & c{{z}}:::big --> d", None)
            .unwrap();
        assert_eq!((ends.len(), rest.trim()), (2, "--> d"));
        assert_eq!(chart.items[0].name, "a-b");
        assert_eq!(chart.items[0].words, "\"x [y]\"");
        assert_eq!(
            (chart.items[1].form, &*chart.items[1].words),
            (Form::Hexagon, "z")
        );
        chart.boxes("e[/in/]", None).unwrap();
        assert_eq!(
            (chart.items[2].form, &*chart.items[2].words),
            (Form::Slant, "in")
        );
        chart.boxes("f[/in\\]", None).unwrap();
        assert_eq!(
            (chart.items[3].form, &*chart.items[3].words),
            (Form::Narrow, "in")
        );
    }
}
