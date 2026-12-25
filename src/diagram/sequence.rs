//! Who says what to whom, one after the other.

use super::{
    Area, FAINT, Hue, Ink, LINE, MUTED, Pen, SIZE, Step, Stroke, TEXT, Tip, at, color, line,
};

struct Actor {
    name: String,
    words: String,
    person: bool,
    x: f32,
    /// From where to where it is there, if it comes or goes in between.
    from: Option<f32>,
    to: Option<f32>,
}

/// A line of the source, once it is known who it is about.
enum Event {
    Message {
        from: usize,
        to: usize,
        words: String,
        tips: [Tip; 2],
        dashed: bool,
        starts: bool,
        ends: bool,
    },
    Note {
        over: (usize, usize),
        /// To the left or the right of one, or over them.
        side: i8,
        words: String,
    },
    Active(usize, bool),
    /// `loop`, `alt` and such, with their words.
    Open(String, String),
    /// `else` and `and`.
    Part(String),
    Close,
    /// A color behind what comes.
    Shade(Ink),
    Create(usize),
    Destroy(usize),
    Number(Option<(usize, usize)>),
}

const ARROWS: &[(&str, [Tip; 2], bool)] = &[
    ("<<-->>", [Tip::Arrow, Tip::Arrow], true),
    ("<<->>", [Tip::Arrow, Tip::Arrow], false),
    ("-->>", [Tip::None, Tip::Arrow], true),
    ("->>", [Tip::None, Tip::Arrow], false),
    ("--x", [Tip::None, Tip::Cross], true),
    ("-x", [Tip::None, Tip::Cross], false),
    ("--)", [Tip::None, Tip::Open], true),
    ("-)", [Tip::None, Tip::Open], false),
    ("-->", [Tip::None, Tip::None], true),
    ("->", [Tip::None, Tip::None], false),
];

#[derive(Default)]
struct Talk {
    actors: Vec<Actor>,
    events: Vec<Event>,
    /// Boxes around some of them, with a title.
    groups: Vec<(String, Option<Hue>, Vec<usize>)>,
}

impl Talk {
    fn actor(&mut self, name: &str) -> usize {
        let name = name.trim();
        if let Some(found) = self.actors.iter().position(|a| a.name == name) {
            return found;
        }
        self.actors.push(Actor {
            name: name.to_owned(),
            words: name.to_owned(),
            person: false,
            x: 0.,
            from: None,
            to: None,
        });
        self.actors.len() - 1
    }

    fn read(&mut self, lines: &[&str]) {
        let mut group: Option<usize> = None;
        for text in lines {
            let text = text.trim().trim_end_matches(';');
            let (first, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
            let rest = rest.trim();
            let create = first == "create";
            let (first, rest) = match create {
                true => rest.split_once(' ').unwrap_or((rest, "")),
                false => (first, rest),
            };
            match first {
                "participant" | "actor" => {
                    let (name, words) = rest.split_once(" as ").unwrap_or((rest, rest));
                    let name = name.split("@{").next().unwrap_or(name);
                    let actor = self.actor(name);
                    self.actors[actor].words = words.trim().to_owned();
                    self.actors[actor].person = first == "actor";
                    if create {
                        self.events.push(Event::Create(actor));
                    }
                    if let Some(group) = group {
                        self.groups[group].2.push(actor);
                    }
                }
                "destroy" => {
                    let actor = self.actor(rest);
                    self.events.push(Event::Destroy(actor));
                }
                "box" => {
                    let (name, words) = rest.split_once(' ').unwrap_or((rest, ""));
                    let hue = color(name).or(color(rest.split(')').next().unwrap_or("")));
                    let words = match hue {
                        Some(_) if rest.starts_with("rgb") => {
                            rest.split_once(')').map_or("", |(_, w)| w)
                        }
                        Some(_) => words,
                        None => rest.trim_start_matches("transparent"),
                    };
                    self.groups.push((words.trim().to_owned(), hue, Vec::new()));
                    group = Some(self.groups.len() - 1);
                }
                "activate" | "deactivate" => {
                    let actor = self.actor(rest);
                    self.events.push(Event::Active(actor, first == "activate"));
                }
                "loop" | "alt" | "opt" | "par" | "critical" | "break" => {
                    self.events
                        .push(Event::Open(first.to_owned(), rest.to_owned()));
                }
                "rect" => {
                    let ink = color(rest).map_or(Ink(Hue::Text, 0.05), |hue| Ink(hue, 0.4));
                    self.events.push(Event::Shade(ink));
                }
                "else" | "and" | "option" => self.events.push(Event::Part(rest.to_owned())),
                "end" => match group.take() {
                    Some(_) => {}
                    None => self.events.push(Event::Close),
                },
                "autonumber" => {
                    let mut numbers = rest.split_whitespace().map(|n| n.parse().ok());
                    let start = numbers.next().flatten().unwrap_or(1);
                    let step = numbers.next().flatten().unwrap_or(1);
                    let on = rest != "off";
                    self.events.push(Event::Number(on.then_some((start, step))));
                }
                "note" | "Note" => {
                    let (place, words) = rest.split_once(':').unwrap_or((rest, ""));
                    let lower = place.to_lowercase();
                    let (side, names) = if lower.starts_with("left of") {
                        (-1, &place[7..])
                    } else if lower.starts_with("right of") {
                        (1, &place[8..])
                    } else {
                        (0, place.get(4..).unwrap_or(""))
                    };
                    let mut names = names.split(',');
                    let a = self.actor(names.next().unwrap_or(""));
                    let b = names.next().map_or(a, |n| self.actor(n));
                    self.events.push(Event::Note {
                        over: (a.min(b), a.max(b)),
                        side,
                        words: words.to_owned(),
                    });
                }
                "title" | "title:" | "link" | "links" | "properties" | "accTitle:"
                | "accDescr:" => {}
                _ => self.message(text),
            }
        }
    }

    fn message(&mut self, text: &str) {
        let (who, words) = text.split_once(':').unwrap_or((text, ""));
        // The first arrow in it, and the longest of those that begin there.
        let found = ARROWS.iter().filter_map(|a| Some((who.find(a.0)?, a)));
        let Some((at, (sign, tips, dashed))) =
            found.min_by_key(|(at, a)| (*at, usize::MAX - a.0.len()))
        else {
            return;
        };
        let from = self.actor(&who[..at]);
        let to = who[at + sign.len()..].trim();
        let (starts, ends) = (to.starts_with('+'), to.starts_with('-'));
        let to = self.actor(to.trim_start_matches(['+', '-']));
        self.events.push(Event::Message {
            from,
            to,
            words: words.to_owned(),
            tips: *tips,
            dashed: *dashed,
            starts,
            ends,
        });
    }
}

const HEAD: f32 = 40.;

pub fn draw(lines: &[&str], pen: &mut Pen) -> Result<(), String> {
    let mut talk = Talk::default();
    talk.read(lines);
    let count = talk.actors.len();
    if count == 0 {
        return Ok(());
    }
    // How far apart they are: what is said between two has to fit.
    let mut wide: Vec<f32> = Vec::new();
    let mut names = Vec::new();
    for actor in &talk.actors {
        let words = pen.wrap(&actor.words, SIZE, 170.);
        wide.push((pen.extent(&words, SIZE, true).0 + 30.).max(84.));
        names.push(words);
    }
    let tall = names
        .iter()
        .map(|n| pen.extent(n, SIZE, true).1)
        .fold(0., f32::max);
    let person = talk.actors.iter().any(|a| a.person);
    let head = (tall + 20.).max(HEAD) + if person { 34. } else { 0. };
    let mut gaps: Vec<f32> = (1..count)
        .map(|i| (wide[i - 1] + wide[i]) / 2. + 28.)
        .collect();
    gaps.push(0.);
    let mut left: f32 = 0.;
    let mut fit = |a: usize, b: usize, need: f32| {
        let (a, b) = (a.min(b), a.max(b));
        let have: f32 = gaps[a..b].iter().sum();
        if have < need && b > a {
            let more = (need - have) / (b - a) as f32;
            gaps[a..b].iter_mut().for_each(|g| *g += more);
        }
    };
    const SAID: f32 = 230.;
    const NOTE: f32 = 190.;
    for event in &talk.events {
        match event {
            Event::Message {
                from, to, words, ..
            } => {
                let words = pen.wrap(words, 13., SAID);
                let need = pen.extent(&words, 13., false).0 + 44.;
                match from == to {
                    true if from + 1 < count => fit(*from, from + 1, need + 30.),
                    true => {}
                    false => fit(*from, *to, need),
                }
            }
            Event::Note { over, side, words } => {
                let words = pen.wrap(words, 13., NOTE);
                let need = pen.extent(&words, 13., false).0 + 40.;
                match side {
                    0 if over.0 == over.1 => {
                        if over.0 > 0 {
                            fit(over.0 - 1, over.0, need / 2. + 30.);
                        }
                        fit(over.0, (over.0 + 1).min(count - 1), need / 2. + 30.);
                    }
                    0 => fit(over.0, over.1, need - 40.),
                    1 => fit(over.0, (over.0 + 1).min(count - 1), need + 16.),
                    _ if over.0 > 0 => fit(over.0 - 1, over.0, need + 16.),
                    _ => left = left.max(need),
                }
            }
            _ => {}
        }
    }
    let mut x = 0.;
    for (actor, gap) in talk.actors.iter_mut().zip(&gaps) {
        actor.x = x;
        x += gap;
    }
    let xs: Vec<f32> = talk.actors.iter().map(|a| a.x).collect();
    let edges = (xs[0] - wide[0] / 2., xs[count - 1] + wide[count - 1] / 2.);

    // The lines of their lives go under everything, so what is said is kept for later.
    let mut top = Pen::new(pen.measure);
    let mut back = Pen::new(pen.measure);
    let mut y = head + 14.;
    let mut active: Vec<Vec<f32>> = vec![Vec::new(); count];
    let mut bars: Vec<(usize, usize, f32, f32)> = Vec::new();
    struct Frame {
        from: f32,
        shade: Option<Ink>,
        kind: String,
        words: Vec<String>,
        parts: Vec<(f32, Vec<String>)>,
        reach: (f32, f32),
    }
    let mut frames: Vec<Frame> = Vec::new();
    let mut number: Option<(usize, usize)> = None;
    let mut created: Vec<usize> = Vec::new();
    let mut destroyed: Vec<usize> = Vec::new();
    let quiet = Ink(Hue::Text, 0.85);
    let reach = |frames: &mut Vec<Frame>, a: f32, b: f32| {
        for frame in frames {
            frame.reach = (frame.reach.0.min(a), frame.reach.1.max(b));
        }
    };
    for event in &talk.events {
        match event {
            Event::Number(on) => number = *on,
            Event::Create(actor) => created.push(*actor),
            Event::Destroy(actor) => destroyed.push(*actor),
            Event::Active(actor, true) => active[*actor].push(y),
            Event::Active(actor, false) => {
                if let Some(from) = active[*actor].pop() {
                    bars.push((*actor, active[*actor].len(), from, y));
                }
            }
            Event::Message {
                from,
                to,
                words,
                tips,
                dashed,
                starts,
                ends,
            } => {
                let words = top.wrap(words, 13., SAID);
                let (w, h) = top.extent(&words, 13., false);
                y += h + 16.;
                let (a, b) = (xs[*from], xs[*to]);
                let made = created
                    .iter()
                    .position(|c| c == to)
                    .map(|i| created.remove(i));
                let depth = |actor: usize| active[actor].len() as f32;
                let toward = if b >= a { 1. } else { -1. };
                let stroke = Stroke {
                    ink: Ink(Hue::Text, 0.7),
                    width: 1.3,
                    dashed: *dashed,
                };
                let lift = |tip: Tip| if tip == Tip::Arrow { 6. } else { 0. };
                if from == to {
                    let edge = a + if depth(*from) > 0. {
                        5. + 4. * (depth(*from) - 1.)
                    } else {
                        0.
                    };
                    top.words(
                        at(edge + 10. + w / 2., y - 9. - h / 2.),
                        &words,
                        13.,
                        false,
                        quiet,
                    );
                    let far = edge + 38.;
                    let low = y + 20.;
                    let steps = vec![
                        Step::Move(at(edge, y)),
                        Step::Line(at(far - 8., y)),
                        Step::Curve(at(far, y), at(far, y), at(far, y + 8.)),
                        Step::Line(at(far, low - 8.)),
                        Step::Curve(at(far, low), at(far, low), at(far - 8., low)),
                        Step::Line(at(edge + 1. + lift(tips[1]), low)),
                    ];
                    top.path(steps, None, Some(stroke));
                    top.tip(tips[1], at(edge + 1., low), at(far, low), stroke);
                    reach(&mut frames, a, (edge + 14. + w).max(far));
                    y = low;
                } else {
                    let own = |actor: usize| match depth(actor) > 0. {
                        true => 5. + 4. * (depth(actor) - 1.),
                        false => 0.,
                    };
                    let start = a + toward * own(*from);
                    let will = if *starts && depth(*to) == 0. {
                        5.
                    } else {
                        own(*to)
                    };
                    let end = match made {
                        Some(_) => b - toward * wide[*to] / 2.,
                        None => b - toward * will,
                    };
                    let middle = at((start + end) / 2., y - 9. - h / 2.);
                    top.words(middle, &words, 13., false, quiet);
                    let (p, q) = (at(start, y), at(end, y));
                    let p2 = at(start + toward * lift(tips[0]), y);
                    let q2 = at(end - toward * lift(tips[1]), y);
                    top.line(p2, q2, Some(stroke));
                    top.tip(tips[1], q, p, stroke);
                    top.tip(tips[0], p, q, stroke);
                    reach(&mut frames, a.min(b), a.max(b));
                }
                if let Some((at_number, step)) = &mut number {
                    let place = at(a, y - if from == to { 20. } else { 0. });
                    let words = at_number.to_string();
                    let r = (top.wide(&words, 10.5, true) / 2. + 4.).max(8.);
                    top.ellipse(place, r, r, Some(Ink(Hue::Back, 1.)), None);
                    top.ellipse(place, r, r, Some(Ink(Hue::Text, 0.75)), None);
                    top.text(place, &words, 10.5, true, Ink(Hue::Back, 1.), 0.5);
                    *at_number += *step;
                }
                if let Some(actor) = made {
                    talk.actors[actor].from = Some(y - head / 2.);
                    y += head / 2.;
                }
                if *starts {
                    active[*to].push(y);
                }
                if *ends && let Some(since) = active[*from].pop() {
                    bars.push((*from, active[*from].len(), since, y));
                }
                for gone in [from, to] {
                    if let Some(i) = destroyed.iter().position(|d| d == gone) {
                        destroyed.remove(i);
                        talk.actors[*gone].to = Some(y);
                        for (dx, dy) in [(6., 6.), (6., -6.)] {
                            let x = xs[*gone];
                            top.line(at(x - dx, y - dy), at(x + dx, y + dy), line(TEXT, 1.6));
                        }
                    }
                }
                y += 10.;
            }
            Event::Note { over, side, words } => {
                let words = top.wrap(words, 13., NOTE);
                let (w, h) = top.extent(&words, 13., false);
                let (w, h) = (w + 22., h + 14.);
                y += 8.;
                let (a, b) = (xs[over.0], xs[over.1]);
                let area = match side {
                    0 => {
                        let w = w.max(b - a + if b > a { 50. } else { 0. });
                        Area::new((a + b) / 2. - w / 2., y, w, h)
                    }
                    1 => Area::new(a + 12., y, w, h),
                    _ => Area::new(a - 12. - w, y, w, h),
                };
                top.rect(area, 3., Some(Ink(Hue::Back, 1.)), None);
                let edge = line(Ink(Hue::Series(6), 0.6), 1.2);
                top.rect(area, 3., Some(Ink(Hue::Series(6), 0.16)), edge);
                top.words(area.middle(), &words, 13., false, TEXT);
                reach(&mut frames, area.x, area.right());
                y += h + 6.;
            }
            Event::Shade(_) | Event::Open(..) => {
                y += 12.;
                let mut frame = Frame {
                    from: y,
                    shade: None,
                    kind: String::new(),
                    words: Vec::new(),
                    parts: Vec::new(),
                    reach: (f32::MAX, f32::MIN),
                };
                match event {
                    Event::Shade(ink) => frame.shade = Some(*ink),
                    Event::Open(kind, words) => {
                        frame.words = top.wrap(words, 12.5, 320.);
                        frame.kind = kind.clone();
                        y += 20.;
                    }
                    _ => {}
                }
                frames.push(frame);
            }
            Event::Part(words) => {
                y += 12.;
                let words = top.wrap(words, 12.5, 320.);
                if let Some(frame) = frames.last_mut() {
                    frame.parts.push((y, words));
                }
                y += 16.;
            }
            Event::Close => {
                let Some(frame) = frames.pop() else { continue };
                y += 10.;
                let (mut a, mut b) = frame.reach;
                if a > b {
                    (a, b) = edges;
                }
                let (tag, _) = top.extent(std::slice::from_ref(&frame.kind), 12., true);
                let (said, _) = top.extent(&frame.words, 12.5, false);
                // The deeper ones are inside.
                let room = 24. - 8. * frames.len() as f32;
                let (a, b) = (a - room.max(8.), b + room.max(8.));
                let b = b.max(a + tag + said + 50.);
                let area = Area::new(a, frame.from, b - a, y - frame.from);
                reach(&mut frames, a, b);
                if let Some(ink) = frame.shade {
                    back.rect(area, 6., Some(ink), None);
                    y += 6.;
                    continue;
                }
                let edge = line(Ink(Hue::Text, 0.28), 1.1);
                top.rect(area, 6., None, edge);
                let tab = Area::new(area.x, area.y, tag + 18., 20.);
                top.rect(tab, 6., Some(Ink(Hue::Back, 1.)), None);
                top.rect(tab, 6., Some(Ink(Hue::Text, 0.08)), edge);
                top.text(tab.middle(), &frame.kind, 12., true, MUTED, 0.5);
                let middle = tab.y + 10.;
                for (i, words) in frame.words.iter().enumerate() {
                    let spot = at(tab.right() + 10., middle + i as f32 * 17.);
                    top.text(spot, words, 12.5, false, quiet, 0.);
                }
                for (part, words) in &frame.parts {
                    let dashes = Stroke {
                        ink: Ink(Hue::Text, 0.28),
                        width: 1.1,
                        dashed: true,
                    };
                    top.line(at(area.x, *part), at(area.right(), *part), Some(dashes));
                    let words = words.join(" ");
                    let wide = top.wide(&words, 12.5, false);
                    let patch = Area::new(area.x + 9., part + 3., wide + 6., 18.);
                    top.rect(patch, 3., Some(Ink(Hue::Back, 1.)), None);
                    top.text(at(area.x + 12., part + 12.), &words, 12.5, false, quiet, 0.);
                }
                y += 8.;
            }
        }
    }
    let end = y + 14.;
    for (actor, open) in active.iter().enumerate() {
        for (depth, from) in open.iter().enumerate() {
            bars.push((actor, depth, *from, y));
        }
    }

    for (words, hue, members) in &talk.groups {
        let (Some(first), Some(last)) = (members.iter().min(), members.iter().max()) else {
            continue;
        };
        let a = xs[*first] - wide[*first] / 2. - 10.;
        let b = xs[*last] + wide[*last] / 2. + 10.;
        let up = if words.is_empty() { 10. } else { 32. };
        let area = Area::new(a, -up, b - a, end + head + up + 10.);
        let fill = hue.map_or(Ink(Hue::Text, 0.035), |h| Ink(h, 0.25));
        pen.rect(area, 8., Some(fill), line(FAINT, 1.));
        pen.text(at((a + b) / 2., -16.), words, 13., true, MUTED, 0.5);
    }
    // The room for a note beside the first one.
    let _ = left;
    if !back.shapes.is_empty() {
        pen.reach(back.least);
        pen.reach(back.most);
    }
    pen.shapes.append(&mut back.shapes);
    for (i, actor) in talk.actors.iter().enumerate() {
        let from = actor.from.map_or(head, |y| y + head);
        let to = actor.to.unwrap_or(end);
        pen.line(
            at(actor.x, from),
            at(actor.x, to),
            line(Ink(Hue::Text, 0.22), 1.2),
        );
        let mut place = |y: f32, foot: bool| {
            let names = &names[i];
            if actor.person {
                let quiet = line(Ink(Hue::Accent, 0.8), 1.5);
                let (x, top) = (actor.x, y + 2.);
                pen.ellipse(
                    at(x, top + 7.),
                    6.5,
                    6.5,
                    Some(Ink(Hue::Accent, 0.09)),
                    quiet,
                );
                pen.line(at(x, top + 14.), at(x, top + 27.), quiet);
                pen.line(at(x - 10., top + 19.), at(x + 10., top + 19.), quiet);
                pen.line(at(x, top + 27.), at(x - 8., top + 37.), quiet);
                pen.line(at(x, top + 27.), at(x + 8., top + 37.), quiet);
                let (_, h) = pen.extent(names, SIZE, true);
                return pen.words(at(x, y + head - h / 2. - 2.), names, SIZE, true, TEXT);
            }
            let h = head - if person { 34. } else { 0. };
            let top = if foot { y } else { y + head - h };
            let area = Area::new(actor.x - wide[i] / 2., top, wide[i], h);
            pen.rect(area, 6., Some(Ink(Hue::Back, 1.)), None);
            pen.rect(
                area,
                6.,
                Some(Ink(Hue::Accent, 0.09)),
                line(Ink(Hue::Accent, 0.6), 1.3),
            );
            pen.words(area.middle(), names, SIZE, true, TEXT);
        };
        place(actor.from.unwrap_or(0.), false);
        if actor.to.is_none() && end > 260. {
            place(end + if actor.person { 4. } else { 0. }, true);
        }
    }
    bars.sort_by_key(|b| b.1);
    for (actor, depth, from, to) in bars {
        let area = Area::new(
            xs[actor] - 5. + depth as f32 * 4.,
            from,
            10.,
            (to - from).max(6.),
        );
        pen.rect(area, 2., Some(Ink(Hue::Back, 1.)), None);
        pen.rect(
            area,
            2.,
            Some(Ink(Hue::Accent, 0.18)),
            line(Ink(Hue::Accent, 0.55), 1.),
        );
    }
    if !top.shapes.is_empty() {
        pen.reach(top.least);
        pen.reach(top.most);
    }
    pen.shapes.append(&mut top.shapes);
    let _ = LINE;
    Ok(())
}
