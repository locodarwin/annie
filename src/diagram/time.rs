//! Things by when they happen: plans, timelines and journeys.

use super::{Area, FAINT, Hue, Ink, MUTED, Pen, SIZE, Step, Stroke, TEXT, at, line};

const DAY: f64 = 86_400.;

/// The number of days from 1970 to a date.
pub fn days(year: i64, month: i64, day: i64) -> i64 {
    // March is the first month, so that a leap day comes last.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

pub fn date(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (year + era * 400 + (month <= 2) as i64, month, day)
}

/// 0 for Monday.
pub fn weekday(days: i64) -> i64 {
    (days + 3).rem_euclid(7)
}

pub const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
pub const DAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

/// A time in seconds, written the way `format` says: `YYYY-MM-DD HH:mm`.
fn read(text: &str, format: &str) -> Option<f64> {
    let text = text.trim();
    let (mut year, mut month, mut day) = (1970, 1, 1);
    let (mut hour, mut minute, mut second) = (0, 0, 0.);
    let mut rest = text;
    let mut form = format;
    while !form.is_empty() {
        let first = form.chars().next()?;
        let same = form.len() - form.trim_start_matches(first).len();
        if !first.is_alphabetic() {
            let len = first.len_utf8();
            rest = match rest.chars().next() {
                // A time can be left out.
                None => break,
                Some(c) if c == first || !c.is_alphanumeric() => &rest[c.len_utf8()..],
                _ => return None,
            };
            form = &form[len..];
            continue;
        }
        form = &form[same..];
        if first == 'M' && same > 2 {
            let len = rest
                .find(|c: char| !c.is_alphabetic())
                .unwrap_or(rest.len());
            let name = rest[..len].to_lowercase();
            let found = MONTHS.iter().position(|m| {
                let m = m.to_lowercase();
                name.len() > 2 && m.starts_with(&name)
            });
            month = found? as i64 + 1;
            rest = &rest[len..];
            continue;
        }
        if first == 'X' || first == 'x' {
            let stamp: f64 = rest.parse().ok()?;
            return Some(if first == 'x' { stamp / 1000. } else { stamp });
        }
        let most = if first == 'Y' { 4 } else { same.max(2) };
        let digits = rest
            .bytes()
            .take(most)
            .take_while(u8::is_ascii_digit)
            .count();
        let number: i64 = rest[..digits].parse().ok()?;
        rest = &rest[digits..];
        match first {
            'Y' => year = if same == 2 { 2000 + number } else { number },
            'M' => month = number,
            'D' => day = number,
            'H' | 'h' => hour = number,
            'm' => minute = number,
            's' => second = number as f64,
            _ => {}
        }
    }
    let fine = (1..=12).contains(&month) && (1..=31).contains(&day);
    let seconds = (hour * 3600 + minute * 60) as f64 + second;
    fine.then(|| days(year, month, day) as f64 * DAY + seconds)
}

/// A time as `strftime` would write it.
fn write(time: f64, format: &str) -> String {
    let whole = (time / DAY).floor();
    let seconds = (time - whole * DAY).round() as i64;
    let (year, month, day) = date(whole as i64);
    let mut out = String::new();
    let mut letters = format.chars();
    while let Some(c) = letters.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let two = |n: i64| format!("{n:02}");
        match letters.next() {
            Some('Y') => out += &year.to_string(),
            Some('y') => out += &two(year % 100),
            Some('m') => out += &two(month),
            Some('d') => out += &two(day),
            Some('e') => out += &day.to_string(),
            Some('b') => out += &MONTHS[month as usize - 1][..3],
            Some('B') => out += MONTHS[month as usize - 1],
            Some('a') => out += &DAYS[weekday(whole as i64) as usize][..3],
            Some('A') => out += DAYS[weekday(whole as i64) as usize],
            Some('H') => out += &two(seconds / 3600),
            Some('I') => out += &two((seconds / 3600 + 11) % 12 + 1),
            Some('M') => out += &two(seconds / 60 % 60),
            Some('S') => out += &two(seconds % 60),
            Some('p') => out += if seconds / 3600 < 12 { "AM" } else { "PM" },
            Some(c) => out.push(c),
            None => {}
        }
    }
    out
}

/// `3d`, `2w`, `36h`: in seconds.
fn length(text: &str) -> Option<f64> {
    let text = text.trim();
    let digits = text.find(|c: char| c.is_alphabetic())?;
    let number: f64 = text[..digits].trim().parse().ok()?;
    let each = match &text[digits..] {
        "ms" => 0.001,
        "s" => 1.,
        "m" => 60.,
        "h" => 3600.,
        "d" => DAY,
        "w" => DAY * 7.,
        "M" => DAY * 30.,
        "y" => DAY * 365.,
        _ => return None,
    };
    Some(number * each)
}

struct Task {
    name: String,
    id: String,
    section: usize,
    from: f64,
    to: f64,
    done: bool,
    active: bool,
    critical: bool,
    milestone: bool,
}

pub fn gantt(lines: &[&str], pen: &mut Pen) -> Result<(), String> {
    let mut title = "";
    let (mut format, mut shown) = ("YYYY-MM-DD", "");
    let mut sections: Vec<String> = Vec::new();
    let mut tasks: Vec<Task> = Vec::new();
    let mut free: Vec<String> = Vec::new();
    let mut step: Option<f64> = None;
    for text in lines {
        let text = text.trim();
        let (first, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let rest = rest.trim();
        match first {
            "title" => title = rest,
            "dateFormat" => format = rest,
            "axisFormat" => shown = rest,
            "tickInterval" => {
                let long = ["month", "week", "day", "hour", "minute"];
                let units = ["M", "w", "d", "h", "m"];
                let found = long.iter().zip(units).find(|(l, _)| rest.ends_with(**l));
                step = found.and_then(|(l, u)| length(&rest.replace(l, u)));
            }
            "excludes" => {
                let words = rest.split([',', ' ']).filter(|w| !w.is_empty());
                free.extend(words.map(str::to_lowercase));
            }
            "section" => sections.push(rest.to_owned()),
            "todayMarker" | "inclusiveEndDates" | "topAxis" | "weekday" | "weekend" | "click"
            | "includes" | "displayMode" | "accTitle:" | "accDescr:" => {}
            _ => {
                let Some((name, about)) = text.split_once(':') else {
                    continue;
                };
                let mut task = Task {
                    name: name.trim().to_owned(),
                    id: String::new(),
                    section: sections.len().saturating_sub(1),
                    from: 0.,
                    to: 0.,
                    done: false,
                    active: false,
                    critical: false,
                    milestone: false,
                };
                let mut about: Vec<&str> = about.split(',').map(str::trim).collect();
                while let Some(tag) = about.first() {
                    match *tag {
                        "done" => task.done = true,
                        "active" => task.active = true,
                        "crit" => task.critical = true,
                        "milestone" => task.milestone = true,
                        "vert" => {}
                        _ => break,
                    }
                    about.remove(0);
                }
                let end_of = |names: &str, last: bool| {
                    let ends = names.split_whitespace().filter_map(|n| {
                        let task = tasks.iter().find(|t| t.id == n)?;
                        Some(if last { task.to } else { task.from })
                    });
                    ends.reduce(if last { f64::max } else { f64::min })
                };
                let before = tasks.last().map(|t: &Task| t.to);
                let (start, end) = match about[..] {
                    [id, start, end] => {
                        task.id = id.to_owned();
                        (Some(start), end)
                    }
                    [start, end] => {
                        let is_time = start.starts_with("after ") || read(start, format).is_some();
                        if !is_time {
                            task.id = start.to_owned();
                        }
                        (is_time.then_some(start), end)
                    }
                    [end] => (None, end),
                    _ => continue,
                };
                let from = match start {
                    None => before,
                    Some(start) => match start.strip_prefix("after ") {
                        Some(names) => end_of(names, true).or(before),
                        None => read(start, format),
                    },
                };
                let Some(from) = from else { continue };
                task.from = from;
                let until = end.strip_prefix("until ").and_then(|n| end_of(n, false));
                let Some(to) = until.or_else(|| read(end, format)).or_else(|| {
                    // Days that don't count make it longer.
                    let mut left = length(end)?;
                    let mut to = from;
                    while left > 0. && !free.is_empty() {
                        let day = (to / DAY).floor();
                        let name = DAYS[weekday(day as i64) as usize].to_lowercase();
                        let weekend = weekday(day as i64) > 4;
                        let off = free.iter().any(|f| {
                            *f == name
                                || f == "weekends" && weekend
                                || read(f, format) == Some(day * DAY)
                        });
                        let part = ((day + 1.) * DAY - to).min(if off { f64::MAX } else { left });
                        to += part;
                        left -= if off { 0. } else { part };
                    }
                    Some(if free.is_empty() { from + left } else { to })
                }) else {
                    continue;
                };
                task.to = to.max(from);
                tasks.push(task);
            }
        }
    }
    if tasks.is_empty() {
        return Ok(());
    }
    let first = tasks.iter().map(|t| t.from).fold(f64::MAX, f64::min);
    let last = tasks.iter().map(|t| t.to).fold(f64::MIN, f64::max);
    let span = (last - first).max(60.);
    let names = sections
        .iter()
        .map(|s| pen.extent(&pen.wrap(s, 13., 130.), 13., true).0);
    let left = names.fold(0., f32::max) + if sections.is_empty() { 0. } else { 20. };
    let wide = 700. - left.min(160.);
    let x = |time: f64| left + ((time - first) / span) as f32 * wide;
    let row = 28.;
    let tall = tasks.len() as f32 * row + 8.;

    // Bands for the sections.
    let mut y = 4.;
    for (i, name) in sections.iter().enumerate() {
        let count = tasks.iter().filter(|t| t.section == i).count();
        if count == 0 {
            continue;
        }
        let h = count as f32 * row;
        if i % 2 == 0 {
            let area = Area::new(0., y, left + wide, h);
            pen.rect(area, 4., Some(Ink(Hue::Text, 0.035)), None);
        }
        let words = pen.wrap(name, 13., 130.);
        for (n, line) in words.iter().enumerate() {
            let y = y + h / 2. + (n as f32 - (words.len() as f32 - 1.) / 2.) * 18.;
            pen.text(at(8., y), line, 13., true, MUTED, 0.);
        }
        y += h;
    }
    // Steps that people count in, no more of them than fit.
    let steps = [
        60.,
        300.,
        900.,
        1800.,
        3600.,
        10_800.,
        21_600.,
        43_200.,
        DAY,
        DAY * 2.,
        DAY * 7.,
        DAY * 14.,
        DAY * 30.4375,
        DAY * 91.3125,
        DAY * 365.25,
        DAY * 3652.5,
    ];
    let fits = |s: &f64| span / s <= (wide / 74.) as f64;
    let step = step.filter(|s| span / s < 60.);
    let step = step.unwrap_or(steps.into_iter().find(fits).unwrap_or(span));
    let shown = match shown {
        "" if step < DAY => "%H:%M",
        "" if step < DAY * 28. => "%b %e",
        "" if step < DAY * 300. => "%b %Y",
        "" => "%Y",
        shown => shown,
    };
    let mut marks: Vec<f64> = Vec::new();
    if step >= DAY * 28. {
        let months = (step / (DAY * 30.4375)).round().max(1.) as i64;
        let (year, month, _) = date((first / DAY).floor() as i64);
        let mut n = (year * 12 + month - 1).div_euclid(months) * months;
        loop {
            let mark = days(n.div_euclid(12), n.rem_euclid(12) + 1, 1) as f64 * DAY;
            if mark > last || marks.len() > 100 {
                break;
            }
            marks.push(mark);
            n += months;
        }
    } else {
        // Weeks begin on Mondays.
        let zero = if step >= DAY * 7. { -3. * DAY } else { 0. };
        let mut mark = ((first - zero) / step).ceil() * step + zero;
        while mark <= last + 1. && marks.len() < 100 {
            marks.push(mark);
            mark += step;
        }
    }
    for mark in marks.into_iter().filter(|m| *m >= first - 1.) {
        let x = x(mark);
        pen.line(at(x, 0.), at(x, tall), line(FAINT, 1.));
        pen.text(
            at(x, tall + 13.),
            &write(mark, shown),
            11.5,
            false,
            MUTED,
            0.5,
        );
    }
    let mut order: Vec<usize> = (0..tasks.len()).collect();
    order.sort_by_key(|i| tasks[*i].section);
    for (n, i) in order.into_iter().enumerate() {
        let task = &tasks[i];
        let middle = 4. + row * (n as f32 + 0.5);
        let (a, b) = (x(task.from), x(task.to));
        let hue = if task.critical {
            Hue::Series(5)
        } else {
            Hue::Accent
        };
        let (fill, edge) = match (task.done, task.active) {
            (true, _) => (
                Ink(Hue::Text, 0.12),
                Ink(if task.critical { hue } else { Hue::Text }, 0.3),
            ),
            (_, true) => (Ink(hue, 0.5), Ink(hue, 0.9)),
            _ => (Ink(hue, 0.22), Ink(hue, 0.6)),
        };
        if task.milestone {
            let m = at((a + b) / 2., middle);
            let r = 8.;
            let spots = [
                at(m.x, m.y - r),
                at(m.x + r, m.y),
                at(m.x, m.y + r),
                at(m.x - r, m.y),
            ];
            pen.shape(&spots, Some(Ink(hue, 0.85)), None);
            pen.text(at(m.x + r + 6., m.y), &task.name, 12.5, false, TEXT, 0.);
            continue;
        }
        let area = Area::new(a, middle - 10., (b - a).max(3.), 20.);
        pen.rect(area, 4., Some(Ink(Hue::Back, 1.)), None);
        pen.rect(area, 4., Some(fill), line(edge, 1.));
        let words = pen.wide(&task.name, 12.5, false);
        // Beside the bar if it doesn't fit in it.
        let (x, align) = if words + 12. < area.w {
            (area.middle().x, 0.5)
        } else if area.right() + words + 8. < left + wide + 30. {
            (area.right() + 6., 0.)
        } else {
            (area.x - 6., 1.)
        };
        pen.text(at(x, middle), &task.name, 12.5, false, TEXT, align);
    }
    if !title.is_empty() {
        pen.text(at((left + wide) / 2., -20.), title, 15., true, TEXT, 0.5);
    }
    Ok(())
}

// ---- timelines

pub fn timeline(lines: &[&str], pen: &mut Pen) -> Result<(), String> {
    let mut title = "";
    let mut sections: Vec<String> = Vec::new();
    // The section, the time and what happened.
    let mut times: Vec<(Option<usize>, String, Vec<String>)> = Vec::new();
    for text in lines {
        let text = text.trim();
        if let Some(rest) = text.strip_prefix("title ") {
            title = rest;
        } else if let Some(rest) = text.strip_prefix("section ") {
            sections.push(rest.to_owned());
        } else if let Some(more) = text.strip_prefix(':') {
            if let Some((_, _, events)) = times.last_mut() {
                events.extend(more.split(" : ").map(|e| e.trim().to_owned()));
            }
        } else {
            let mut parts = text.split(':').map(|p| p.trim().to_owned());
            let time = parts.next().unwrap_or_default();
            times.push((sections.len().checked_sub(1), time, parts.collect()));
        }
    }
    let (each, gap) = (132., 14.);
    let mut boxes = Vec::new();
    let mut head: f32 = 0.;
    for (_, time, _) in &times {
        let words = pen.wrap(time, 13.5, each - 20.);
        head = head.max(pen.extent(&words, 13.5, true).1 + 18.);
        boxes.push(words);
    }
    let top = if sections.is_empty() { 0. } else { 44. };
    let axis = top + head + 20.;
    let mut lowest = axis;
    for (i, (section, _, events)) in times.iter().enumerate() {
        let x = i as f32 * (each + gap);
        let hue = Hue::Series(section.unwrap_or(i));
        let area = Area::new(x, top, each, head);
        pen.rect(area, 6., Some(Ink(hue, 0.28)), line(Ink(hue, 0.7), 1.2));
        pen.words(area.middle(), &boxes[i], 13.5, true, TEXT);
        let middle = area.middle().x;
        let mut y = axis + 24.;
        let mut shapes = Vec::new();
        for event in events.iter().filter(|e| !e.is_empty()) {
            let words = pen.wrap(event, 13., each - 20.);
            let (_, h) = pen.extent(&words, 13., false);
            shapes.push((Area::new(x, y, each, h + 16.), words));
            y += h + 16. + 10.;
        }
        if let Some((last, _)) = shapes.last() {
            let dashes = Stroke {
                ink: Ink(Hue::Text, 0.35),
                width: 1.2,
                dashed: true,
            };
            pen.line(at(middle, area.bottom()), at(middle, last.y), Some(dashes));
            lowest = lowest.max(last.bottom());
        }
        for (area, words) in shapes {
            pen.rect(area, 6., Some(Ink(Hue::Back, 1.)), None);
            pen.rect(area, 6., Some(Ink(hue, 0.1)), None);
            pen.words(area.middle(), &words, 13., false, TEXT);
        }
        pen.ellipse(at(middle, axis), 4.5, 4.5, Some(Ink(hue, 1.)), None);
    }
    for (i, name) in sections.iter().enumerate() {
        let own: Vec<usize> = (0..times.len())
            .filter(|t| times[*t].0 == Some(i))
            .collect();
        let (Some(first), Some(last)) = (own.first(), own.last()) else {
            continue;
        };
        let x = *first as f32 * (each + gap);
        let area = Area::new(x, 0., *last as f32 * (each + gap) + each - x, 32.);
        let hue = Hue::Series(i);
        pen.rect(area, 6., Some(Ink(hue, 0.5)), None);
        pen.text(area.middle(), name, 13.5, true, TEXT, 0.5);
    }
    let wide = times.len() as f32 * (each + gap) - gap;
    if !times.is_empty() {
        let stroke = Stroke {
            ink: Ink(Hue::Text, 0.45),
            width: 1.6,
            dashed: false,
        };
        // Under what stands on it.
        pen.line(at(-8., axis), at(wide + 14., axis), Some(stroke));
        if let Some(shape) = pen.shapes.pop() {
            pen.shapes.insert(0, shape);
        }
        pen.tip(
            super::Tip::Arrow,
            at(wide + 20., axis),
            at(0., axis),
            stroke,
        );
    }
    if !title.is_empty() {
        pen.text(at(wide / 2., -24.), title, 15., true, TEXT, 0.5);
    }
    let _ = SIZE;
    Ok(())
}

// ---- journeys

pub fn journey(lines: &[&str], pen: &mut Pen) -> Result<(), String> {
    let mut title = "";
    let mut sections: Vec<&str> = Vec::new();
    let mut tasks: Vec<(usize, &str, f32, Vec<usize>)> = Vec::new();
    let mut people: Vec<String> = Vec::new();
    for text in lines {
        let text = text.trim();
        if let Some(rest) = text.strip_prefix("title ") {
            title = rest;
        } else if let Some(rest) = text.strip_prefix("section ") {
            sections.push(rest);
        } else {
            let mut parts = text.split(':').map(str::trim);
            let (Some(name), Some(Ok(score))) = (parts.next(), parts.next().map(str::parse::<f32>))
            else {
                continue;
            };
            let who = parts.next().unwrap_or("").split(',').map(str::trim);
            let who = who.filter(|w| !w.is_empty()).map(|w| {
                people.iter().position(|p| p == w).unwrap_or_else(|| {
                    people.push(w.to_owned());
                    people.len() - 1
                })
            });
            let who = who.collect();
            tasks.push((sections.len().saturating_sub(1), name, score, who));
        }
    }
    let (each, gap) = (118., 10.);
    let (top, tall) = (if sections.is_empty() { 0. } else { 42. }, 150.);
    let words: Vec<Vec<String>> = tasks
        .iter()
        .map(|t| pen.wrap(t.1, 13., each - 14.))
        .collect();
    let head = words
        .iter()
        .map(|w| pen.extent(w, 13., false).1)
        .fold(0., f32::max)
        + 16.;
    let graph = top + head + 24.;
    let y = |score: f32| graph + tall * (1. - (score.clamp(1., 5.) - 1.) / 4.);
    let wide = tasks.len() as f32 * (each + gap) - gap;
    for score in 1..=5 {
        let y = y(score as f32);
        pen.line(at(0., y), at(wide, y), line(FAINT, 1.));
    }
    let mut last: Option<super::Spot> = None;
    for (i, (section, _, score, who)) in tasks.iter().enumerate() {
        let x = i as f32 * (each + gap);
        let area = Area::new(x, top, each, head);
        let hue = Hue::Series(*section);
        pen.rect(area, 6., Some(Ink(hue, 0.16)), line(Ink(hue, 0.4), 1.));
        pen.words(area.middle(), &words[i], 13., false, TEXT);
        for (n, person) in who.iter().enumerate() {
            let spot = at(x + 9. + n as f32 * 12., top + head);
            let ink = Some(Ink(Hue::Series(person + 1), 1.));
            pen.ellipse(spot, 4.5, 4.5, ink, line(Ink(Hue::Back, 1.), 1.2));
        }
        let spot = at(area.middle().x, y(*score));
        let dashes = Stroke {
            ink: Ink(Hue::Text, 0.25),
            width: 1.,
            dashed: true,
        };
        pen.line(
            at(spot.x, area.bottom()),
            at(spot.x, spot.y - 13.),
            Some(dashes),
        );
        if let Some(from) = last {
            pen.line(from, spot, line(Ink(Hue::Text, 0.3), 1.6));
        }
        last = Some(spot);
    }
    for (i, (_, _, score, _)) in tasks.iter().enumerate() {
        let m = at(i as f32 * (each + gap) + each / 2., y(*score));
        let hue = match score.round() as i32 {
            ..=2 => Hue::Series(5),
            3 => Hue::Series(6),
            _ => Hue::Series(2),
        };
        pen.ellipse(m, 13., 13., Some(Ink(Hue::Back, 1.)), None);
        pen.ellipse(m, 13., 13., Some(Ink(hue, 0.2)), line(Ink(hue, 1.), 1.5));
        for dx in [-4.5, 4.5] {
            pen.ellipse(at(m.x + dx, m.y - 3.), 1.6, 1.6, Some(Ink(hue, 1.)), None);
        }
        let bow = (score.clamp(1., 5.) - 3.) * 3.;
        let mouth = m.y + 5. - bow * 0.3;
        let steps = vec![
            Step::Move(at(m.x - 5.5, mouth)),
            Step::Curve(
                at(m.x - 2.5, mouth + bow),
                at(m.x + 2.5, mouth + bow),
                at(m.x + 5.5, mouth),
            ),
        ];
        pen.path(steps, None, line(Ink(hue, 1.), 1.5));
    }
    for (i, name) in sections.iter().enumerate() {
        let own: Vec<usize> = (0..tasks.len()).filter(|t| tasks[*t].0 == i).collect();
        let (Some(first), Some(last)) = (own.first(), own.last()) else {
            continue;
        };
        let x = *first as f32 * (each + gap);
        let area = Area::new(x, 0., *last as f32 * (each + gap) + each - x, 32.);
        pen.rect(area, 6., Some(Ink(Hue::Series(i), 0.5)), None);
        let words = pen.wrap(name, 13., area.w - 10.).join(" ");
        pen.text(area.middle(), &words, 13., true, TEXT, 0.5);
    }
    let mut x = 0.;
    for (i, name) in people.iter().enumerate() {
        let y = graph + tall + 30.;
        pen.ellipse(
            at(x + 5., y),
            5.,
            5.,
            Some(Ink(Hue::Series(i + 1), 1.)),
            None,
        );
        pen.text(at(x + 16., y), name, 12.5, false, MUTED, 0.);
        x += pen.wide(name, 12.5, false) + 40.;
    }
    if !title.is_empty() && !tasks.is_empty() {
        pen.text(at(wide / 2., -24.), title, 15., true, TEXT, 0.5);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_there_and_back() {
        assert_eq!(days(1970, 1, 1), 0);
        assert_eq!(days(2000, 3, 1), 11_017);
        for day in (-800_000..800_000).step_by(997) {
            let (y, m, d) = date(day);
            assert_eq!(days(y, m, d), day);
        }
        assert_eq!(DAYS[weekday(days(2026, 12, 25)) as usize], "Friday");
        let time = read("2014-01-06 17:49", "YYYY-MM-DD HH:mm").unwrap();
        assert_eq!(write(time, "%a %e %b %Y, %H:%M"), "Mon 6 Jan 2014, 17:49");
        assert_eq!(
            read("2014-01-06", "YYYY-MM-DD HH:mm"),
            Some(days(2014, 1, 6) as f64 * DAY)
        );
        assert_eq!(read("des1", "YYYY-MM-DD"), None);
        assert_eq!(length("1.5h"), Some(5400.));
    }
}
