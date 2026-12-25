//! Numbers: pies, bars and lines, quadrants, radars and flows.

use std::f32::consts::{FRAC_PI_2, TAU};

use super::{Area, FAINT, Hue, Ink, MUTED, Pen, Spot, Step, TEXT, arc, at, line, plain};

fn unquoted(text: &str) -> String {
    plain(text).join(" ")
}

/// A number the way people write it, with no more places than it needs.
fn number(value: f64) -> String {
    let text = format!("{value:.2}");
    match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.').to_owned(),
        false => text,
    }
}

// ---- pies

pub fn pie(first: &str, lines: &[&str], pen: &mut Pen) -> Result<(), String> {
    let mut data = first.contains("showData");
    let mut title = first.split_once("title ").map(|(_, t)| t.trim().to_owned());
    let mut parts: Vec<(String, f64)> = Vec::new();
    for text in lines {
        let text = text.trim();
        if let Some(rest) = text.strip_prefix("title ") {
            title = Some(rest.trim().to_owned());
        } else if text == "showData" {
            data = true;
        } else if let Some((name, value)) = text.rsplit_once(':')
            && let Ok(value) = value.trim().parse::<f64>()
            && value > 0.
        {
            parts.push((unquoted(name), value));
        }
    }
    let all: f64 = parts.iter().map(|(_, v)| v).sum();
    let (middle, r) = (at(0., 0.), 118.);
    let mut from = -FRAC_PI_2;
    for (i, (_, value)) in parts.iter().enumerate() {
        let share = (value / all) as f32;
        let to = from + share * TAU;
        let ink = Some(Ink(Hue::Series(i), 0.85));
        let gap = line(Ink(Hue::Back, 1.), 2.);
        if parts.len() == 1 {
            pen.ellipse(middle, r, r, ink, None);
        } else {
            let start = at(r * from.cos(), r * from.sin());
            let mut steps = vec![Step::Move(middle), Step::Line(start)];
            steps.extend(arc(middle, r, from, to));
            steps.push(Step::Close);
            pen.path(steps, ink, gap);
        }
        if share > 0.045 {
            let half = (from + to) / 2.;
            let spot = at(r * 0.68 * half.cos(), r * 0.68 * half.sin());
            let words = format!("{}%", (share * 100.).round());
            pen.text(spot, &words, 13., true, Ink(Hue::Back, 1.), 0.5);
        }
        from = to;
    }
    let row = 25.;
    let top = -row * (parts.len() as f32 - 1.) / 2.;
    for (i, (name, value)) in parts.iter().enumerate() {
        let y = top + row * i as f32;
        let area = Area::around(at(r + 42., y), 13., 13.);
        pen.rect(area, 3., Some(Ink(Hue::Series(i), 0.85)), None);
        let words = match data {
            true => format!("{name}  [{}]", number(*value)),
            false => name.clone(),
        };
        pen.text(at(r + 57., y), &words, 13.5, false, TEXT, 0.);
    }
    if let Some(title) = title.filter(|_| !parts.is_empty()) {
        let x = (pen.least.x + pen.most.x) / 2.;
        pen.text(at(x, -r - 26.), &title, 15., true, TEXT, 0.5);
    }
    Ok(())
}

// ---- bars and lines

/// Round steps for an axis.
fn ticks(from: f64, to: f64) -> Vec<f64> {
    let rough = (to - from).max(1e-9) / 5.;
    let power = 10f64.powf(rough.log10().floor());
    let step = [1., 2., 2.5, 5., 10.].into_iter().map(|m| m * power);
    let step = step
        .into_iter()
        .find(|s| *s >= rough)
        .unwrap_or(power * 10.);
    let first = (from / step - 1e-6).ceil() as i64;
    let last = (to / step + 1e-6).floor() as i64;
    (first..=last).take(40).map(|n| n as f64 * step).collect()
}

/// `[1, 2]`, where words can be in quotes.
fn listed(text: &str) -> Vec<String> {
    let inside = text.split_once('[').map_or("", |(_, t)| t);
    let inside = inside.rsplit_once(']').map_or(inside, |(t, _)| t);
    let mut quoted = false;
    let parts = inside.split(|c| {
        quoted ^= c == '"';
        c == ',' && !quoted
    });
    parts.map(unquoted).filter(|p| !p.is_empty()).collect()
}

pub fn xy(first: &str, lines: &[&str], pen: &mut Pen) -> Result<(), String> {
    let mut across = first.contains("horizontal");
    let mut title = String::new();
    let mut names: Vec<String> = Vec::new();
    let mut axis = [String::new(), String::new()];
    let mut range: Option<(f64, f64)> = None;
    let mut spread: Option<(f64, f64)> = None;
    // Whether each is bars, and its numbers.
    let mut all: Vec<(bool, Vec<f64>)> = Vec::new();
    let between = |text: &str| {
        let (a, b) = text.split_once("-->")?;
        let a = a.split(['"', ' ']).rfind(|t| !t.is_empty())?;
        Some((a.parse().ok()?, b.trim().parse().ok()?))
    };
    let named = |text: &str| {
        let words = text.split(['[']).next().unwrap_or("");
        match words.trim().strip_prefix('"') {
            Some(rest) => rest.split('"').next().unwrap_or("").to_owned(),
            None => {
                let words = words.split("-->").next().unwrap_or("").trim();
                let words = words.split_whitespace();
                let words = words.filter(|w| w.parse::<f64>().is_err());
                words.collect::<Vec<_>>().join(" ")
            }
        }
    };
    for text in lines {
        let text = text.trim();
        let (kind, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        match kind {
            "title" => title = unquoted(rest),
            "x-axis" => {
                axis[0] = named(rest);
                names = listed(rest);
                spread = between(rest);
            }
            "y-axis" => {
                axis[1] = named(rest);
                range = between(rest);
            }
            "bar" | "line" => {
                let values = listed(rest).iter().filter_map(|v| v.parse().ok()).collect();
                all.push((kind == "bar", values));
            }
            "horizontal" => across = true,
            _ => {}
        }
    }
    let count = all.iter().map(|(_, v)| v.len()).max().unwrap_or(0);
    if count == 0 {
        return Ok(());
    }
    if names.is_empty() {
        let (a, b) = spread.unwrap_or((1., count as f64));
        let step = if count > 1 {
            (b - a) / (count - 1) as f64
        } else {
            0.
        };
        names = (0..count).map(|i| number(a + step * i as f64)).collect();
    }
    let values = || all.iter().flat_map(|(_, v)| v.iter().copied());
    let (low, high) = range.unwrap_or_else(|| {
        let least = values().fold(f64::MAX, f64::min);
        let most = values().fold(f64::MIN, f64::max);
        let least = if least > 0. { 0. } else { least };
        (least, most + (most - least) * 0.06)
    });
    let high = if high > low { high } else { low + 1. };
    let (wide, tall) = match across {
        true => (560., (count as f32 * 34.).clamp(150., 640.)),
        false => ((count as f32 * 58.).clamp(420., 640.), 290.),
    };
    let share = |value: f64| ((value - low) / (high - low)).clamp(0., 1.) as f32;
    let each = if across { tall } else { wide } / count as f32;
    // Where a value is on the page, and the middle of each group of bars.
    let place = |i: usize, value: f64| match across {
        true => at(wide * share(value), each * (i as f32 + 0.5)),
        false => at(each * (i as f32 + 0.5), tall * (1. - share(value))),
    };
    for tick in ticks(low, high) {
        let words = number(tick);
        let part = share(tick);
        if across {
            let x = wide * part;
            pen.line(at(x, 0.), at(x, tall), line(FAINT, 1.));
            pen.text(at(x, tall + 15.), &words, 12., false, MUTED, 0.5);
        } else {
            let y = tall * (1. - part);
            pen.line(at(0., y), at(wide, y), line(FAINT, 1.));
            pen.text(at(-10., y), &words, 12., false, MUTED, 1.);
        }
    }
    let bars = all.iter().filter(|(bar, _)| *bar).count();
    let room = each * 0.66 / bars.max(1) as f32;
    let zero = share(0f64.clamp(low, high));
    let groups = all.iter().enumerate().filter(|(_, (b, _))| *b);
    for (bar, (series, (_, values))) in groups.enumerate() {
        for (i, value) in values.iter().enumerate() {
            let middle = place(i, *value);
            let from = each * (i as f32 + 0.5) - each * 0.33 + room * bar as f32;
            let area = match across {
                true => {
                    let (a, b) = (wide * zero, middle.x);
                    Area::new(a.min(b), from, (a - b).abs(), room - 2.)
                }
                false => {
                    let (a, b) = (tall * (1. - zero), middle.y);
                    Area::new(from, a.min(b), room - 2., (a - b).abs())
                }
            };
            pen.rect(area, 3., Some(Ink(Hue::Series(series), 0.75)), None);
        }
    }
    for (series, (_, values)) in all.iter().enumerate().filter(|(_, (b, _))| !b) {
        let spots: Vec<Spot> = values
            .iter()
            .enumerate()
            .map(|(i, v)| place(i, *v))
            .collect();
        let first = spots.iter().take(1).map(|s| Step::Move(*s));
        let rest = spots.iter().skip(1).map(|s| Step::Line(*s));
        let ink = Ink(Hue::Series(series), 1.);
        pen.path(first.chain(rest).collect(), None, line(ink, 2.2));
        for spot in spots {
            pen.ellipse(spot, 3.6, 3.6, Some(Ink(Hue::Back, 1.)), line(ink, 1.8));
        }
    }
    let (from, to) = match across {
        true => (at(0., 0.), at(0., tall)),
        false => (at(0., tall), at(wide, tall)),
    };
    pen.line(from, to, line(Ink(Hue::Text, 0.4), 1.2));
    let mut deepest = 0f32;
    for (i, name) in names.iter().enumerate().take(count) {
        let middle = each * (i as f32 + 0.5);
        if across {
            pen.text(at(-10., middle), name, 12.5, false, TEXT, 1.);
            continue;
        }
        let words = pen.wrap(name, 12.5, each - 6.);
        let (_, h) = pen.extent(&words, 12.5, false);
        pen.words(at(middle, tall + 7. + h / 2.), &words, 12.5, false, TEXT);
        deepest = deepest.max(h);
    }
    let below = if across {
        tall + 26.
    } else {
        tall + 12. + deepest
    };
    let [name, value] = axis;
    let (under, over) = if across { (value, name) } else { (name, value) };
    if !under.is_empty() {
        pen.text(at(wide / 2., below + 10.), &under, 12.5, true, MUTED, 0.5);
    }
    if !over.is_empty() {
        // Beside the numbers, on top: words that stand on their side are hard to read.
        let x = pen.least.x;
        pen.text(at(x, -18.), &over, 12.5, true, MUTED, 0.);
    }
    if !title.is_empty() {
        let y = pen.least.y - 16.;
        pen.text(at(wide / 2., y), &title, 15., true, TEXT, 0.5);
    }
    Ok(())
}

// ---- quadrants

pub fn quadrants(lines: &[&str], pen: &mut Pen) -> Result<(), String> {
    let mut title = "";
    let mut axes = [("", ""), ("", "")];
    let mut names = [""; 4];
    let mut spots: Vec<(String, f32, f32, Option<Hue>, f32)> = Vec::new();
    for text in lines {
        let text = text.trim();
        let (first, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let rest = rest.trim();
        let ends = || {
            let (a, b) = rest.split_once("-->").unwrap_or((rest, ""));
            (a.trim(), b.trim())
        };
        match first {
            "title" => title = rest,
            "x-axis" => axes[0] = ends(),
            "y-axis" => axes[1] = ends(),
            "quadrant-1" => names[0] = rest,
            "quadrant-2" => names[1] = rest,
            "quadrant-3" => names[2] = rest,
            "quadrant-4" => names[3] = rest,
            "classDef" => {}
            _ => {
                let Some((name, place)) = text.split_once(": [").or(text.split_once(":[")) else {
                    continue;
                };
                let (place, look) = place.split_once(']').unwrap_or((place, ""));
                let mut place = place.split(',').map(|p| p.trim().parse::<f32>());
                let (Some(Ok(x)), Some(Ok(y))) = (place.next(), place.next()) else {
                    continue;
                };
                let wished = |what: &str| {
                    let value = look.split(',').find_map(|l| l.trim().strip_prefix(what));
                    value.map(|v| v.trim_start_matches(':').trim())
                };
                let size = wished("radius").and_then(|r| r.parse().ok()).unwrap_or(5.5);
                let hue = wished("color").and_then(super::color);
                let name = name.split(":::").next().unwrap_or(name);
                spots.push((unquoted(name), x, y, hue, size));
            }
        }
    }
    let wide = 440.;
    let half = wide / 2.;
    let corners = [(half, 0.), (0., 0.), (0., half), (half, half)];
    for (i, ((x, y), name)) in corners.into_iter().zip(names).enumerate() {
        let area = Area::new(x, y, half, half);
        pen.rect(area, 0., Some(Ink(Hue::Series(i), 0.09)), None);
        let words = pen.wrap(name, 13.5, half - 24.);
        let middle = match spots.is_empty() {
            true => area.middle(),
            false => at(area.middle().x, y + 18. + words.len() as f32 * 5.),
        };
        pen.words(middle, &words, 13.5, true, Ink(Hue::Text, 0.6));
    }
    let edge = line(Ink(Hue::Text, 0.25), 1.1);
    pen.rect(Area::new(0., 0., wide, wide), 0., None, edge);
    pen.line(at(half, 0.), at(half, wide), edge);
    pen.line(at(0., half), at(wide, half), edge);
    for (name, x, y, hue, size) in &spots {
        let spot = at(x.clamp(0., 1.) * wide, (1. - y.clamp(0., 1.)) * wide);
        let ink = Ink(hue.unwrap_or(Hue::Accent), 0.9);
        pen.ellipse(spot, *size, *size, Some(ink), None);
        pen.text(at(spot.x, spot.y + size + 9.), name, 12., false, TEXT, 0.5);
    }
    let [(left, right), (low, high)] = axes;
    let (a, b) = if right.is_empty() {
        (half, half)
    } else {
        (half / 2., half * 1.5)
    };
    pen.text(at(a, wide + 16.), left, 12.5, false, MUTED, 0.5);
    pen.text(at(b, wide + 16.), right, 12.5, false, MUTED, 0.5);
    let (a, b) = if high.is_empty() {
        (half, half)
    } else {
        (half * 1.5, half / 2.)
    };
    for (y, words) in [(a, low), (b, high)] {
        let words = pen.wrap(words, 12.5, 110.);
        let (w, _) = pen.extent(&words, 12.5, false);
        pen.words(at(-12. - w / 2., y), &words, 12.5, false, MUTED);
    }
    if !title.is_empty() {
        pen.text(at(half, -20.), title, 15., true, TEXT, 0.5);
    }
    Ok(())
}

// ---- radars

pub fn radar(lines: &[&str], pen: &mut Pen) -> Result<(), String> {
    let mut title = "";
    let mut axes: Vec<(String, String)> = Vec::new();
    let mut curves: Vec<(String, Vec<(String, f32)>)> = Vec::new();
    let (mut least, mut most, mut rings) = (0f32, None, 5usize);
    // `name["Words"]`
    let named = |text: &str| {
        let (name, words) = text.split_once('[').unwrap_or((text, text));
        (
            name.trim().to_owned(),
            unquoted(words.trim_end_matches(']')),
        )
    };
    for text in lines {
        let text = text.trim();
        let (first, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        match first {
            "title" => title = rest,
            "axis" => axes.extend(rest.split(',').map(named)),
            "curve" => {
                let (name, values) = rest.split_once('{').unwrap_or((rest, ""));
                let values = values.trim_end_matches('}').split(',').enumerate();
                let values = values.filter_map(|(i, v)| {
                    let (axis, value) = match v.split_once(':') {
                        Some((axis, value)) => (axis.trim().to_owned(), value),
                        None => (axes.get(i)?.0.clone(), v),
                    };
                    Some((axis, value.trim().parse().ok()?))
                });
                curves.push((named(name).1, values.collect()));
            }
            "min" => least = rest.trim().parse().unwrap_or(0.),
            "max" => most = rest.trim().parse().ok(),
            "ticks" => rings = rest.trim().parse().unwrap_or(5).clamp(1, 20),
            _ => {}
        }
    }
    let count = axes.len();
    if count < 3 {
        return Err("A radar needs three axes at least".into());
    }
    let values = curves.iter().flat_map(|(_, v)| v.iter().map(|(_, v)| *v));
    let most = most
        .unwrap_or(values.fold(f32::MIN, f32::max))
        .max(least + 0.001);
    let r = 140.;
    let angle = |i: usize| i as f32 / count as f32 * TAU - FRAC_PI_2;
    let spot = |i: usize, share: f32| at(r * share * angle(i).cos(), r * share * angle(i).sin());
    for ring in 1..=rings {
        let share = ring as f32 / rings as f32;
        let spots: Vec<Spot> = (0..count).map(|i| spot(i, share)).collect();
        pen.shape(&spots, None, line(Ink(Hue::Text, 0.15), 1.));
    }
    for (i, (_, words)) in axes.iter().enumerate() {
        pen.line(at(0., 0.), spot(i, 1.), line(Ink(Hue::Text, 0.15), 1.));
        let (cos, sin) = (angle(i).cos(), angle(i).sin());
        let align = if cos.abs() < 0.2 {
            0.5
        } else if cos > 0. {
            0.
        } else {
            1.
        };
        pen.text(
            at((r + 12.) * cos, (r + 16.) * sin),
            words,
            12.5,
            false,
            TEXT,
            align,
        );
    }
    for (series, (_, values)) in curves.iter().enumerate() {
        let spots = axes.iter().enumerate().map(|(i, (name, _))| {
            let value = values
                .iter()
                .find(|(n, _)| n == name)
                .map_or(least, |(_, v)| *v);
            spot(i, ((value - least) / (most - least)).clamp(0., 1.))
        });
        let spots: Vec<Spot> = spots.collect();
        let hue = Hue::Series(series);
        pen.shape(&spots, Some(Ink(hue, 0.16)), line(Ink(hue, 0.9), 2.));
    }
    if curves.len() > 1 || curves.first().is_some_and(|(n, _)| !n.is_empty()) {
        let x = pen.most.x + 26.;
        for (i, (name, _)) in curves.iter().enumerate() {
            let y = -r + 8. + i as f32 * 23.;
            let area = Area::around(at(x, y), 13., 13.);
            pen.rect(area, 3., Some(Ink(Hue::Series(i), 0.85)), None);
            pen.text(at(x + 15., y), name, 13., false, TEXT, 0.);
        }
    }
    if !title.is_empty() {
        pen.text(at(0., -r - 44.), title, 15., true, TEXT, 0.5);
    }
    Ok(())
}

// ---- flows

pub fn sankey(lines: &[&str], pen: &mut Pen) -> Result<(), String> {
    struct Stop {
        name: String,
        column: usize,
        value: f32,
        y: f32,
        /// How much of each side is taken.
        used: [f32; 2],
    }
    let mut stops: Vec<Stop> = Vec::new();
    let mut flows: Vec<(usize, usize, f32)> = Vec::new();
    for text in lines {
        let mut quoted = false;
        let cells: Vec<String> = text
            .split(|c| {
                quoted ^= c == '"';
                c == ',' && !quoted
            })
            .map(|c| c.trim().trim_matches('"').replace("\"\"", "\""))
            .collect();
        let [from, to, value] = &cells[..] else {
            continue;
        };
        let Ok(value) = value.parse::<f32>() else {
            continue;
        };
        let mut stop = |name: &String| {
            stops
                .iter()
                .position(|s| s.name == *name)
                .unwrap_or_else(|| {
                    stops.push(Stop {
                        name: name.clone(),
                        column: 0,
                        value: 0.,
                        y: 0.,
                        used: [0.; 2],
                    });
                    stops.len() - 1
                })
        };
        let (from, to) = (stop(from), stop(to));
        if value > 0. && from != to {
            flows.push((from, to, value));
        }
    }
    if flows.is_empty() {
        return Ok(());
    }
    for _ in 0..stops.len() {
        for (from, to, _) in &flows {
            let least = stops[*from].column + 1;
            if stops[*to].column < least && least < stops.len() {
                stops[*to].column = least;
            }
        }
    }
    let last = stops.iter().map(|s| s.column).max().unwrap_or(0);
    for (i, stop) in stops.iter_mut().enumerate() {
        let sum = |own: fn(&(usize, usize, f32)) -> usize| -> f32 {
            flows.iter().filter(|f| own(f) == i).map(|f| f.2).sum()
        };
        let (out, into) = (sum(|f| f.0), sum(|f| f.1));
        stop.value = out.max(into);
        if out == 0. {
            stop.column = last;
        }
    }
    let mut columns: Vec<Vec<usize>> = vec![Vec::new(); last + 1];
    for (i, stop) in stops.iter().enumerate() {
        columns[stop.column].push(i);
    }
    let (tall, gap) = (360f32, 16.);
    let scale = columns.iter().filter(|c| !c.is_empty()).map(|column| {
        let sum: f32 = column.iter().map(|s| stops[*s].value).sum();
        (tall - gap * (column.len() - 1) as f32).max(60.) / sum
    });
    let scale = scale.fold(f32::MAX, f32::min);
    for round in 0..8 {
        for column in &mut columns {
            if round > 0 {
                // By where what they are joined to is.
                let middle = |stop: usize| {
                    let (mut sum, mut all) = (0., 0.);
                    for (from, to, value) in &flows {
                        let other = match stop {
                            s if s == *from => *to,
                            s if s == *to => *from,
                            _ => continue,
                        };
                        sum += (stops[other].y + stops[other].value * scale / 2.) * value;
                        all += value;
                    }
                    if all > 0. { sum / all } else { 0. }
                };
                let mut keyed: Vec<_> = column.iter().map(|s| (middle(*s), *s)).collect();
                keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
                *column = keyed.into_iter().map(|(_, s)| s).collect();
            }
            let sum: f32 = column.iter().map(|s| stops[*s].value * scale + gap).sum();
            let mut y = (tall - sum + gap) / 2.;
            for stop in column.iter() {
                stops[*stop].y = y;
                y += stops[*stop].value * scale + gap;
            }
        }
    }
    let (each, bar) = ((640. / last.max(1) as f32).max(150.), 12.);
    let mut order: Vec<usize> = (0..flows.len()).collect();
    order.sort_by(|a, b| {
        let key = |f: usize| (stops[flows[f].1].y, stops[flows[f].0].y);
        key(*a)
            .partial_cmp(&key(*b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut starts = vec![0.; flows.len()];
    for i in &order {
        let (from, _, value) = flows[*i];
        starts[*i] = stops[from].y + stops[from].used[0];
        stops[from].used[0] += value * scale;
    }
    order.sort_by(|a, b| stops[flows[*a].0].y.total_cmp(&stops[flows[*b].0].y));
    for i in order {
        let (from, to, value) = flows[i];
        let thick = value * scale;
        let end = stops[to].y + stops[to].used[1];
        stops[to].used[1] += thick;
        let (a, b) = (
            stops[from].column as f32 * each + bar,
            stops[to].column as f32 * each,
        );
        let (start, half) = (starts[i], (a + b) / 2.);
        let steps = vec![
            Step::Move(at(a, start)),
            Step::Curve(at(half, start), at(half, end), at(b, end)),
            Step::Line(at(b, end + thick)),
            Step::Curve(
                at(half, end + thick),
                at(half, start + thick),
                at(a, start + thick),
            ),
            Step::Close,
        ];
        pen.path(steps, Some(Ink(Hue::Series(from), 0.24)), None);
    }
    for (i, stop) in stops.iter().enumerate() {
        let x = stop.column as f32 * each;
        let area = Area::new(x, stop.y, bar, (stop.value * scale).max(1.));
        pen.rect(area, 2., Some(Ink(Hue::Series(i), 0.9)), None);
        let words = format!("{}  {}", stop.name, number(stop.value as f64));
        let (x, align) = match stop.column == last {
            true => (x - 7., 1.),
            false => (x + bar + 7., 0.),
        };
        pen.text(at(x, area.middle().y), &words, 12.5, false, TEXT, align);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_have_round_steps() {
        assert_eq!(ticks(0., 100.), [0., 20., 40., 60., 80., 100.]);
        assert_eq!(ticks(4000., 11000.), [4000., 6000., 8000., 10000.]);
        assert_eq!(number(2.50), "2.5");
        assert_eq!(number(100.), "100");
    }
}
