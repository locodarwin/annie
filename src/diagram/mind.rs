//! What is written by how far it is indented: mind maps and boards. And packets.

use super::{Area, Hue, Ink, MUTED, Pen, SIZE, Step, TEXT, at, line, plain};

struct Thought {
    words: Vec<String>,
    depth: usize,
    round: f32,
    children: Vec<usize>,
    size: (f32, f32),
    /// How much room it and what comes from it take.
    tall: f32,
}

/// `id[Words]`: the words, and how round the box is.
fn boxed(text: &str) -> (&str, f32) {
    let forms = [
        ("((", "))", 40.),
        ("))", "((", 4.),
        ("{{", "}}", 4.),
        ("(", ")", 14.),
        (")", "(", 14.),
        ("[", "]", 3.),
    ];
    for (open, close, round) in forms {
        if let Some(at) = text.find(open)
            && text.trim_end().ends_with(close)
            && at + open.len() + close.len() <= text.trim_end().len()
        {
            let text = text.trim_end();
            return (&text[at + open.len()..text.len() - close.len()], round);
        }
    }
    (text, -1.)
}

pub fn draw(lines: &[&str], pen: &mut Pen) -> Result<(), String> {
    let mut all: Vec<Thought> = Vec::new();
    let mut open: Vec<(usize, usize)> = Vec::new();
    for text in lines {
        let indent = text.len() - text.trim_start().len();
        let text = text.trim();
        if text.starts_with(":::") || text.starts_with("::icon") {
            continue;
        }
        while open.last().is_some_and(|(i, _)| *i >= indent) && open.len() > 1 {
            open.pop();
        }
        let (words, round) = boxed(text);
        let depth = open.len();
        let size = if depth == 0 { 16. } else { SIZE };
        let words = pen.wrap(words, size, 190.);
        let (w, h) = pen.extent(&words, size, depth < 2);
        let pad = if depth == 0 { (40., 28.) } else { (22., 12.) };
        all.push(Thought {
            words,
            depth,
            round,
            children: Vec::new(),
            size: (w + pad.0, h + pad.1),
            tall: 0.,
        });
        let own = all.len() - 1;
        if let Some((_, parent)) = open.last() {
            all[*parent].children.push(own);
        }
        open.push((indent, own));
    }
    if all.is_empty() {
        return Ok(());
    }
    let gap = 12.;
    for i in (0..all.len()).rev() {
        let children = all[i].children.iter().map(|c| all[*c].tall + gap);
        all[i].tall = (children.sum::<f32>() - gap).max(all[i].size.1);
    }
    // Half of them go to the left.
    let first = all[0].children.clone();
    let half: f32 = first.iter().map(|c| all[*c].tall).sum::<f32>() / 2.;
    let mut sides = [Vec::new(), Vec::new()];
    let mut sum = 0.;
    for child in first {
        let left = sum >= half - 0.1 && !sides[0].is_empty();
        sum += all[child].tall;
        sides[left as usize].push(child);
    }
    type Place = (usize, f32, f32, usize);
    fn put(
        all: &[Thought],
        pen: &mut Pen,
        one: Place,
        from: (f32, f32),
        way: f32,
        boxes: &mut Vec<(usize, Area, usize)>,
    ) {
        let (i, x, y, hue) = one;
        let thought = &all[i];
        let (w, h) = thought.size;
        let area = Area::new(if way > 0. { x } else { x - w }, y - h / 2., w, h);
        let near = if way > 0. { area.x } else { area.right() };
        let half = (from.0 + near) / 2.;
        let steps = vec![
            Step::Move(at(from.0, from.1)),
            Step::Curve(at(half, from.1), at(half, y), at(near, y)),
        ];
        let width = (4.4 - thought.depth as f32).max(1.6);
        pen.path(steps, None, line(Ink(Hue::Series(hue), 0.55), width));
        boxes.push((i, area, hue));
        let far = if way > 0. { area.right() } else { area.x };
        let sum: f32 = thought.children.iter().map(|c| all[*c].tall + 12.).sum();
        let mut top = y - (sum - 12.) / 2.;
        for child in &thought.children {
            let tall = all[*child].tall;
            let place = (*child, far + way * 40., top + tall / 2., hue);
            put(all, pen, place, (far, y), way, boxes);
            top += tall + 12.;
        }
    }
    let mut boxes = Vec::new();
    let mut hue = 0;
    let (w, h) = all[0].size;
    for (side, children) in sides.iter().enumerate() {
        let way = if side == 0 { 1. } else { -1. };
        let sum: f32 = children.iter().map(|c| all[*c].tall + gap).sum();
        let mut top = -(sum - gap) / 2.;
        for child in children {
            let tall = all[*child].tall;
            let place = (*child, way * (w / 2. + 54.), top + tall / 2., hue);
            put(&all, pen, place, (way * w * 0.3, 0.), way, &mut boxes);
            top += tall + gap;
            hue += 1;
        }
    }
    for (i, area, hue) in boxes {
        let thought = &all[i];
        let hue = Hue::Series(hue);
        let round = match thought.round {
            r if r >= 0. => r,
            _ => 8.,
        };
        let much = if thought.depth == 1 { 0.3 } else { 0.13 };
        pen.rect(area, round, Some(Ink(Hue::Back, 1.)), None);
        pen.rect(area, round, Some(Ink(hue, much)), None);
        pen.words(area.middle(), &thought.words, SIZE, thought.depth < 2, TEXT);
    }
    let area = Area::around(at(0., 0.), w, h);
    let round = if all[0].round < 0. {
        14.
    } else {
        all[0].round.max(4.)
    };
    pen.rect(area, round, Some(Ink(Hue::Back, 1.)), None);
    pen.rect(area, round, Some(Ink(Hue::Accent, 0.9)), None);
    pen.words(at(0., 0.), &all[0].words, 16., true, Ink(Hue::Back, 1.));
    Ok(())
}

// ---- boards

pub fn kanban(lines: &[&str], pen: &mut Pen) -> Result<(), String> {
    let mut columns: Vec<(String, Vec<(String, String)>)> = Vec::new();
    let least = lines
        .iter()
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    for text in lines {
        let indent = text.len() - text.trim_start().len();
        let (text, about) = text.trim().split_once("@{").unwrap_or((text.trim(), ""));
        let words = plain(boxed(text).0).join(" ");
        if indent <= least {
            columns.push((words, Vec::new()));
        } else if let Some((_, cards)) = columns.last_mut() {
            let value = |name: &str| {
                let rest = about.split_once(name)?.1.trim_start_matches([':', ' ']);
                let rest = rest.split([',', '}']).next()?;
                Some(rest.trim().trim_matches(['\'', '"']).to_owned())
            };
            let about = [value("ticket"), value("assigned"), value("priority")];
            let about: Vec<String> = about.into_iter().flatten().collect();
            cards.push((words, about.join("  ·  ")));
        }
    }
    let (wide, gap) = (196., 12.);
    let mut tall = 0f32;
    let mut cards = Vec::new();
    for (i, (_, all)) in columns.iter().enumerate() {
        let x = i as f32 * (wide + gap);
        let mut y = 42.;
        for (words, about) in all {
            let words = pen.wrap(words, 13.5, wide - 40.);
            let (_, mut h) = pen.extent(&words, 13.5, false);
            h += 18. + if about.is_empty() { 0. } else { 18. };
            cards.push((Area::new(x + 8., y, wide - 16., h), words, about.clone()));
            y += h + 8.;
        }
        tall = tall.max(y);
    }
    for (i, (name, all)) in columns.iter().enumerate() {
        let area = Area::new(i as f32 * (wide + gap), 0., wide, tall.max(70.));
        pen.rect(area, 9., Some(Ink(Hue::Series(i), 0.1)), None);
        pen.text(at(area.x + 16., 22.), name, 13.5, true, TEXT, 0.);
        let count = all.len().to_string();
        pen.text(at(area.right() - 16., 22.), &count, 12.5, false, MUTED, 1.);
    }
    for (area, words, about) in cards {
        pen.rect(
            area,
            6.,
            Some(Ink(Hue::Back, 1.)),
            line(Ink(Hue::Text, 0.16), 1.),
        );
        for (i, words) in words.iter().enumerate() {
            let y = area.y + 9. + 19.3 * (i as f32 + 0.5);
            pen.text(at(area.x + 12., y), words, 13.5, false, TEXT, 0.);
        }
        if !about.is_empty() {
            pen.text(
                at(area.x + 12., area.bottom() - 15.),
                &about,
                11.5,
                false,
                MUTED,
                0.,
            );
        }
    }
    Ok(())
}

// ---- packets

pub fn packet(lines: &[&str], pen: &mut Pen) -> Result<(), String> {
    let mut title = String::new();
    let mut fields: Vec<(usize, usize, String)> = Vec::new();
    for text in lines {
        let text = text.trim();
        if let Some(rest) = text.strip_prefix("title ") {
            title = rest.to_owned();
            continue;
        }
        let Some((bits, name)) = text.split_once(':') else {
            continue;
        };
        let next = fields.last().map_or(0, |f| f.1 + 1);
        let bits = bits.trim();
        let range = if let Some(count) = bits.strip_prefix('+') {
            count
                .parse::<usize>()
                .ok()
                .map(|c| (next, next + c.max(1) - 1))
        } else {
            let (a, b) = bits.split_once('-').unwrap_or((bits, bits));
            a.trim().parse().ok().zip(b.trim().parse().ok())
        };
        if let Some((a, b)) = range.filter(|(a, b)| a <= b && *b < 100_000) {
            fields.push((a, b, plain(name).join(" ")));
        }
    }
    let (bit, row, all) = (21., 54., 32);
    for (from, to, name) in fields {
        // One that goes over the end of a row goes on in the next.
        for line_of in from / all..=to / all {
            let a = from.max(line_of * all) - line_of * all;
            let b = to.min(line_of * all + all - 1) - line_of * all;
            let y = line_of as f32 * row;
            let area = Area::new(a as f32 * bit, y, (b - a + 1) as f32 * bit - 2., 32.);
            pen.rect(
                area,
                3.,
                Some(Ink(Hue::Accent, 0.09)),
                line(Ink(Hue::Accent, 0.6), 1.2),
            );
            let mut words = name.clone();
            while pen.wide(&words, 12.5, false) > area.w - 4. && words.chars().count() > 1 {
                words = words.trim_end_matches('…').to_owned();
                words.pop();
                words.push('…');
            }
            pen.text(area.middle(), &words, 12.5, false, TEXT, 0.5);
            let (first, last) = (line_of * all + a, line_of * all + b);
            if a == b {
                pen.text(
                    at(area.middle().x, y - 8.),
                    &first.to_string(),
                    10.,
                    false,
                    MUTED,
                    0.5,
                );
            } else {
                pen.text(
                    at(area.x + 1., y - 8.),
                    &first.to_string(),
                    10.,
                    false,
                    MUTED,
                    0.,
                );
                pen.text(
                    at(area.right() - 1., y - 8.),
                    &last.to_string(),
                    10.,
                    false,
                    MUTED,
                    1.,
                );
            }
        }
    }
    if !title.is_empty() {
        let (x, y) = ((pen.least.x + pen.most.x) / 2., pen.most.y + 18.);
        pen.text(at(x, y), &title, 14., true, TEXT, 0.5);
    }
    Ok(())
}
