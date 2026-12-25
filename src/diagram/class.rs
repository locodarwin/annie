//! Boxes with rows in them: classes, entities and requirements.

use super::flow::follow;
use super::graph::{Edge, End, Graph, Group, Link, Node, Way};
use super::{Area, Hue, Ink, LINE, MUTED, Pen, SIZE, Stroke, TEXT, Tip, Wish, at, line, plain};

#[derive(Default)]
struct Table {
    name: String,
    title: String,
    /// Said over the name, as `«interface»`.
    kind: String,
    /// Rows in parts, with a line between them.
    parts: Vec<Vec<Vec<String>>>,
    group: Option<usize>,
    wish: Wish,
    note: bool,
}

struct Join {
    from: usize,
    to: usize,
    words: String,
    tips: [Tip; 2],
    /// Beside each end.
    counts: [String; 2],
    dashed: bool,
}

#[derive(Default)]
struct Plan {
    tables: Vec<Table>,
    joins: Vec<Join>,
    groups: Vec<String>,
    way: Way,
}

const ROW: f32 = 19.;
const SMALL: f32 = 13.;

impl Plan {
    fn table(&mut self, name: &str, group: Option<usize>) -> usize {
        let name = name.trim().trim_matches(['`', '"']);
        if let Some(found) = self.tables.iter().position(|t| t.name == name) {
            return found;
        }
        self.tables.push(Table {
            name: name.to_owned(),
            title: kind_of(name),
            group,
            ..Table::default()
        });
        self.tables.len() - 1
    }

    fn put(&self, pen: &mut Pen) {
        let mut graph = Graph {
            way: self.way,
            gaps: Some((44., 58.)),
            ..Graph::default()
        };
        // How wide each column of each table is.
        let mut columns: Vec<Vec<f32>> = Vec::new();
        for table in &self.tables {
            let mut wide: Vec<f32> = Vec::new();
            for row in table.parts.iter().flatten() {
                for (i, cell) in row.iter().enumerate() {
                    if wide.len() == i {
                        wide.push(0.);
                    }
                    wide[i] = wide[i].max(pen.wide(cell, SMALL, false));
                }
            }
            let title = pen.wide(&table.title, SIZE, !table.note);
            let kind = pen.wide(&table.kind, 11.5, false);
            let rows: f32 = wide.iter().sum::<f32>() + 14. * wide.len().saturating_sub(1) as f32;
            let mut size = (title.max(kind).max(rows) + 28., head(table));
            for part in table.parts.iter().filter(|p| !p.is_empty()) {
                size.1 += part.len() as f32 * ROW + 10.;
            }
            if table.note {
                let words = pen.wrap(&table.title, SMALL, 200.);
                let (w, h) = pen.extent(&words, SMALL, false);
                size = (w + 24., h + 16.);
            }
            graph.nodes.push(Node {
                size,
                group: table.group,
                edge: Edge::Straight,
            });
            columns.push(wide);
        }
        for name in &self.groups {
            graph.groups.push(Group {
                parent: None,
                title: (pen.wide(name, 13., true), 20.),
                way: None,
            });
        }
        for join in &self.joins {
            let words = pen.wrap(&join.words, 12.5, 180.);
            graph.links.push(Link {
                from: End::Node(join.from),
                to: End::Node(join.to),
                label: pen.extent(&words, 12.5, false),
                long: 1,
            });
        }
        let placed = graph.lay();
        for (name, area) in self.groups.iter().zip(&placed.groups) {
            pen.rect(
                *area,
                10.,
                Some(Ink(Hue::Text, 0.035)),
                line(Ink(Hue::Text, 0.18), 1.),
            );
            pen.text(at(area.x + 13., area.y + 18.), name, 13., true, MUTED, 0.);
        }
        for (join, route) in self.joins.iter().zip(&placed.routes) {
            let stroke = Stroke {
                ink: LINE,
                width: 1.3,
                dashed: join.dashed,
            };
            follow(pen, route, join.tips, stroke);
        }
        for (join, route) in self.joins.iter().zip(&placed.routes) {
            if let Some(middle) = route.label {
                let words = pen.wrap(&join.words, 12.5, 180.);
                pen.label(middle, &words, 12.5);
            }
            let count = route.spots.len();
            if count < 2 {
                continue;
            }
            let ends = [
                (route.spots[0], route.spots[1]),
                (route.spots[count - 1], route.spots[count - 2]),
            ];
            for ((end, next), words) in ends.into_iter().zip(&join.counts) {
                if words.is_empty() {
                    continue;
                }
                let spot = match route.across {
                    true => at(end.x + 12. * (next.x - end.x).signum(), end.y - 11.),
                    false => at(end.x + 9., end.y + 20. * (next.y - end.y).signum()),
                };
                let align = match route.across && next.x < end.x {
                    true => 1.,
                    false => 0.,
                };
                pen.text(spot, words, 12., false, MUTED, align);
            }
        }
        for ((table, area), wide) in self.tables.iter().zip(&placed.nodes).zip(&columns) {
            draw_table(pen, table, *area, wide);
        }
    }
}

fn head(table: &Table) -> f32 {
    match table.kind.is_empty() {
        true => 36.,
        false => 50.,
    }
}

/// `List~int~` is `List<int>`.
fn kind_of(name: &str) -> String {
    let mut open = false;
    let angle = |c| match c {
        '~' => {
            open = !open;
            if open { '<' } else { '>' }
        }
        c => c,
    };
    name.chars().map(angle).collect()
}

fn draw_table(pen: &mut Pen, table: &Table, area: Area, wide: &[f32]) {
    let page = Some(Ink(Hue::Back, 1.));
    if table.note {
        let words = pen.wrap(&table.title, SMALL, 200.);
        pen.rect(area, 3., page, None);
        let edge = line(Ink(Hue::Series(6), 0.6), 1.2);
        pen.rect(area, 3., Some(Ink(Hue::Series(6), 0.16)), edge);
        return pen.words(area.middle(), &words, SMALL, false, TEXT);
    }
    let edge = table
        .wish
        .stroke
        .map_or(Ink(Hue::Accent, 0.6), |s| Ink(s, 1.));
    let fill = table
        .wish
        .fill
        .map_or(Ink(Hue::Accent, 0.04), |f| Ink(f, 1.));
    let tall = head(table);
    pen.rect(area, 6., page, None);
    pen.rect(area, 6., Some(fill), None);
    if table.wish.fill.is_none() {
        // The name stands on more of the color.
        let top = Area::new(area.x, area.y, area.w, tall);
        let mut steps = super::rounded(&Area::new(top.x, top.y, top.w, top.h + 10.), 6.);
        let low = top.bottom();
        steps.truncate(3);
        steps.extend([
            super::Step::Line(at(top.right(), low)),
            super::Step::Line(at(top.x, low)),
            super::Step::Line(at(top.x, top.y + 6.)),
            super::Step::Curve(
                at(top.x, top.y + 2.7),
                at(top.x + 2.7, top.y),
                at(top.x + 6., top.y),
            ),
            super::Step::Close,
        ]);
        pen.path(steps, Some(Ink(Hue::Accent, 0.1)), None);
    }
    let ink = table.wish.ink();
    let middle = area.x + area.w / 2.;
    let mut y = area.y + tall / 2.;
    if !table.kind.is_empty() {
        pen.text(
            at(middle, area.y + 15.),
            &table.kind,
            11.5,
            false,
            Ink(ink.0, 0.65),
            0.5,
        );
        y = area.y + 33.;
    }
    pen.text(at(middle, y), &table.title, SIZE, true, ink, 0.5);
    let mut y = area.y + tall;
    for part in table.parts.iter().filter(|p| !p.is_empty()) {
        pen.line(
            at(area.x, y),
            at(area.right(), y),
            line(Ink(edge.0, edge.1 * 0.6), 1.),
        );
        y += 5.;
        for row in part {
            let mut x = area.x + 14.;
            for (i, cell) in row.iter().enumerate() {
                let ink = if i == 0 && row.len() > 1 {
                    MUTED
                } else {
                    Ink(ink.0, 0.9)
                };
                pen.text(at(x, y + ROW / 2.), cell, SMALL, i == 1, ink, 0.);
                x += wide[i] + 14.;
            }
            y += ROW;
        }
        y += 5.;
    }
    pen.rect(area, 6., None, line(edge, 1.3));
}

// ---- classes

/// What a line's end is written as, on the left; on the right it is the other way around.
fn tip(text: &str) -> Tip {
    match text {
        "<|" | "|>" => Tip::Hollow,
        "*" => Tip::Diamond,
        "o" => Tip::HollowDiamond,
        "<" | ">" => Tip::Arrow,
        "()" => Tip::Ring,
        _ => Tip::None,
    }
}

pub fn draw(lines: &[&str], pen: &mut Pen) -> Result<(), String> {
    let mut plan = Plan::default();
    let mut classes: Vec<(String, Wish)> = Vec::new();
    let mut worn: Vec<(String, String)> = Vec::new();
    let mut group: Option<usize> = None;
    let mut inside: Option<usize> = None;
    let member = |table: &mut Table, text: &str| {
        let text = text.trim();
        if let Some(kind) = text.strip_prefix("<<") {
            table.kind = format!("«{}»", kind.trim_end_matches(">>"));
            return;
        }
        table.parts.resize(2, Vec::new());
        // What is called is under what is held.
        let called = text.contains('(');
        let text = text.trim_end_matches(['$', '*']);
        table.parts[called as usize].push(vec![kind_of(text)]);
    };
    for text in lines {
        let text = text.trim();
        if let Some(table) = inside {
            match text {
                "}" => inside = None,
                _ => member(&mut plan.tables[table], text.trim_end_matches('}')),
            }
            if text.ends_with('}') {
                inside = None;
            }
            continue;
        }
        let (first, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        match first {
            "}" => group = None,
            "direction" => plan.way = Way::read(rest.trim()).unwrap_or_default(),
            "namespace" => {
                plan.groups
                    .push(rest.trim_end_matches('{').trim().to_owned());
                group = Some(plan.groups.len() - 1);
            }
            "class" => {
                let opens = rest.trim_end().ends_with('{');
                let rest = rest.trim_end().trim_end_matches('{').trim();
                let (rest, class) = rest.split_once(":::").unwrap_or((rest, ""));
                let (name, title) = match rest.split_once('[') {
                    Some((name, title)) => (name, Some(title.trim_end_matches(']'))),
                    None => (rest, None),
                };
                let (name, body) = name.split_once('{').unwrap_or((name, ""));
                let table = plan.table(name, group);
                if group.is_some() {
                    plan.tables[table].group = group;
                }
                if let Some(title) = title {
                    plan.tables[table].title = plain(title).join(" ");
                }
                for text in body
                    .trim_end_matches('}')
                    .split(';')
                    .filter(|t| !t.trim().is_empty())
                {
                    member(&mut plan.tables[table], text);
                }
                if !class.is_empty() {
                    worn.push((plan.tables[table].name.clone(), class.trim().to_owned()));
                }
                if opens {
                    inside = Some(table);
                }
            }
            "note" => {
                let of = rest.trim().strip_prefix("for ");
                let (name, words) = match of {
                    Some(of) => of.split_once(' ').unwrap_or((of, "")),
                    None => ("", rest),
                };
                let words = plain(words).join("<br>");
                plan.tables.push(Table {
                    name: format!("note {}", plan.tables.len()),
                    title: words,
                    note: true,
                    ..Table::default()
                });
                let note = plan.tables.len() - 1;
                if !name.is_empty() {
                    let to = plan.table(name, group);
                    plan.joins.push(Join {
                        from: note,
                        to,
                        words: String::new(),
                        tips: [Tip::None; 2],
                        counts: Default::default(),
                        dashed: true,
                    });
                }
            }
            "classDef" => {
                let (names, look) = rest.split_once(' ').unwrap_or((rest, ""));
                for name in names.split(',') {
                    let mut wish = Wish::default();
                    wish.read(look);
                    classes.push((name.to_owned(), wish));
                }
            }
            "cssClass" => {
                let (names, class) = rest.rsplit_once(' ').unwrap_or((rest, ""));
                for name in names.trim_matches('"').split(',') {
                    worn.push((name.trim().to_owned(), class.to_owned()));
                }
            }
            "style" => {
                let (name, look) = rest.split_once(' ').unwrap_or((rest, ""));
                let table = plan.table(name, None);
                plan.tables[table].wish.read(look);
            }
            "click" | "callback" | "link" | "accTitle:" | "accDescr:" | "title" => {}
            _ if first.starts_with("<<") => {
                let table = plan.table(rest, group);
                member(&mut plan.tables[table], first);
            }
            _ => {
                if let Some(join) = related(text, &mut plan, group) {
                    plan.joins.push(join);
                } else if let Some((name, words)) = text.split_once(':') {
                    let table = plan.table(name, group);
                    member(&mut plan.tables[table], words);
                } else if !text.contains(' ') {
                    plan.table(text, group);
                }
            }
        }
    }
    for (name, class) in worn {
        let table = plan.table(&name, None);
        if let Some((_, wish)) = classes.iter().find(|(n, _)| *n == class) {
            plan.tables[table].wish.add(wish);
        }
    }
    plan.put(pen);
    Ok(())
}

/// `A "1" <|-- "n" B : words`.
fn related(text: &str, plan: &mut Plan, group: Option<usize>) -> Option<Join> {
    let at_line = ["--", ".."].iter().filter_map(|s| text.find(s)).min()?;
    let (before, after) = (&text[..at_line], &text[at_line + 2..]);
    // A colon before the line means it is about one class.
    if before.contains(" : ") {
        return None;
    }
    let left = ["<|", "()", "*", "o", "<"].into_iter().find(|t| {
        let named = |rest: &str| rest.ends_with([' ', '"']) || *t != "o";
        before.strip_suffix(t).is_some_and(named)
    });
    let right = ["|>", "()", "*", "o", ">"].into_iter().find(|t| {
        let named = |rest: &str| rest.starts_with([' ', '"']) || *t != "o";
        after.strip_prefix(t).is_some_and(named)
    });
    let before = before[..before.len() - left.map_or(0, str::len)].trim();
    let after = after[right.map_or(0, str::len)..].trim();
    let (after, words) = match after.rsplit_once(" : ").or(after.rsplit_once(':')) {
        Some((after, words)) if !after.ends_with(':') => (after.trim(), words.trim()),
        _ => (after, ""),
    };
    let mut counts = [String::new(), String::new()];
    let mut from = before;
    if let Some((name, count)) = before.strip_suffix('"').and_then(|b| b.split_once('"')) {
        (from, counts[0]) = (name.trim(), count.to_owned());
    }
    let mut to = after;
    if let Some((count, name)) = after.strip_prefix('"').and_then(|a| a.split_once('"')) {
        (to, counts[1]) = (name.trim(), count.to_owned());
    }
    if from.is_empty() || to.is_empty() {
        return None;
    }
    let from = from.split(":::").next().unwrap_or(from);
    let to = to.split(":::").next().unwrap_or(to);
    Some(Join {
        from: plan.table(from, group),
        to: plan.table(to, group),
        words: words.to_owned(),
        tips: [tip(left.unwrap_or("")), tip(right.unwrap_or(""))],
        counts,
        dashed: text[at_line..].starts_with(".."),
    })
}

// ---- entities

pub fn entities(lines: &[&str], pen: &mut Pen) -> Result<(), String> {
    let mut plan = Plan::default();
    let mut inside: Option<usize> = None;
    let mut worn: Vec<(String, String)> = Vec::new();
    let mut classes: Vec<(String, Wish)> = Vec::new();
    let named = |plan: &mut Plan, text: &str| {
        let text = text.trim();
        let (text, _) = text.split_once(":::").unwrap_or((text, ""));
        let (name, title) = match text.split_once('[') {
            Some((name, title)) => (name, Some(title.trim_end_matches(']'))),
            None => (text, None),
        };
        let table = plan.table(name, None);
        if let Some(title) = title {
            plan.tables[table].title = title.trim_matches('"').to_owned();
        }
        table
    };
    for text in lines {
        let text = text.trim();
        if let Some(table) = inside {
            if text == "}" {
                inside = None;
                continue;
            }
            // The kind, the name, its keys and what is said of it.
            let (text, about) = text.split_once('"').unwrap_or((text, ""));
            let mut words = text.split_whitespace();
            let (kind, name) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
            let keys = words.collect::<Vec<_>>().join(" ");
            let table = &mut plan.tables[table];
            table.parts.resize(1, Vec::new());
            let about = about.trim_end_matches('"').to_owned();
            let row = vec![kind_of(kind), name.to_owned(), keys, about];
            table.parts[0].push(row);
            continue;
        }
        let (first, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        match first {
            "direction" => {
                plan.way = Way::read(rest.trim()).unwrap_or_default();
                continue;
            }
            "classDef" => {
                let (name, look) = rest.split_once(' ').unwrap_or((rest, ""));
                let mut wish = Wish::default();
                wish.read(look);
                classes.push((name.to_owned(), wish));
                continue;
            }
            "class" => {
                let (names, class) = rest.rsplit_once(' ').unwrap_or((rest, ""));
                worn.extend(
                    names
                        .split(',')
                        .map(|n| (n.trim().to_owned(), class.to_owned())),
                );
                continue;
            }
            "style" => {
                let (name, look) = rest.split_once(' ').unwrap_or((rest, ""));
                let table = plan.table(name, None);
                plan.tables[table].wish.read(look);
                continue;
            }
            "title" | "accTitle:" | "accDescr:" => continue,
            _ => {}
        }
        let (who, words) = match text.rsplit_once(" : ").or(text.split_once(':')) {
            Some((who, words)) if !text.contains(":::") => (who, words),
            _ => (text, ""),
        };
        let found = ["--", ".."]
            .iter()
            .filter_map(|s| Some((who.find(s)?, *s)))
            .min();
        if let Some((at_line, sign)) = found {
            let (before, after) = (&who[..at_line], &who[at_line + 2..]);
            let left = before.get(before.len().saturating_sub(2)..).unwrap_or("");
            let right = after.get(..2).unwrap_or("");
            let count = |text: &str| match text {
                "||" => Tip::One,
                "|o" | "o|" => Tip::ZeroOrOne,
                "}o" | "o{" => Tip::Many,
                "}|" | "|{" => Tip::OneOrMany,
                _ => Tip::None,
            };
            let tips = [count(left), count(right)];
            if tips.contains(&Tip::None) {
                continue;
            }
            let from = named(&mut plan, &before[..before.len() - 2]);
            let to = named(&mut plan, &after[2..]);
            plan.joins.push(Join {
                from,
                to,
                words: words.trim().trim_matches('"').to_owned(),
                tips,
                counts: Default::default(),
                dashed: sign == "..",
            });
            continue;
        }
        if let Some(name) = text.strip_suffix('{') {
            inside = Some(named(&mut plan, name));
        } else {
            named(&mut plan, text);
        }
    }
    for (name, class) in worn {
        let table = plan.table(&name, None);
        if let Some((_, wish)) = classes.iter().find(|(n, _)| *n == class) {
            plan.tables[table].wish.add(wish);
        }
    }
    // Columns that nothing has go.
    for table in &mut plan.tables {
        for part in &mut table.parts {
            for column in [3, 2] {
                if part.iter().all(|row| row[column].is_empty()) {
                    part.iter_mut().for_each(|row| drop(row.remove(column)));
                }
            }
        }
    }
    plan.put(pen);
    Ok(())
}

// ---- requirements

pub fn requirements(lines: &[&str], pen: &mut Pen) -> Result<(), String> {
    let mut plan = Plan::default();
    let mut inside: Option<usize> = None;
    for text in lines {
        let text = text.trim();
        if let Some(table) = inside {
            if text == "}" {
                inside = None;
            } else if let Some((name, value)) = text.split_once(':') {
                let table = &mut plan.tables[table];
                table.parts.resize(1, Vec::new());
                let value = plain(value).join(" ");
                table.parts[0].push(vec![name.trim().to_owned(), value]);
            }
            continue;
        }
        if let Some(about) = text.strip_suffix('{') {
            let (kind, name) = about.trim().split_once(' ').unwrap_or((about, ""));
            let table = plan.table(name, None);
            // `functionalRequirement` as words.
            let mut words = String::new();
            for c in kind.chars() {
                if c.is_uppercase() {
                    words.push(' ');
                }
                words.extend(c.to_lowercase());
            }
            plan.tables[table].kind = format!("«{words}»");
            inside = Some(table);
            continue;
        }
        if let Some(way) = text.strip_prefix("direction ") {
            plan.way = Way::read(way.trim()).unwrap_or_default();
            continue;
        }
        let (from, words, to) = if let Some((from, rest)) = text.split_once(" - ") {
            let Some((words, to)) = rest.split_once("->") else {
                continue;
            };
            (from, words, to)
        } else if let Some((to, rest)) = text.split_once("<-") {
            let Some((words, from)) = rest.split_once(" - ") else {
                continue;
            };
            (from, words, to)
        } else {
            continue;
        };
        let (from, to) = (plan.table(from, None), plan.table(to, None));
        plan.joins.push(Join {
            from,
            to,
            words: words.trim().to_owned(),
            tips: [Tip::None, Tip::Arrow],
            counts: Default::default(),
            dashed: true,
        });
    }
    plan.put(pen);
    Ok(())
}
