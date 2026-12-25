//! Branches of a repository, and what went into them.

use super::graph::Way;
use super::{Area, Hue, Ink, MUTED, Pen, Spot, Step, TEXT, at, line};

struct Branch {
    name: String,
    order: Option<f32>,
    /// The last commit on it.
    head: Option<usize>,
}

struct Commit {
    name: String,
    tags: Vec<String>,
    kind: String,
    branch: usize,
    from: Vec<usize>,
    merge: bool,
}

/// The value of `name: "value"` in a statement.
fn value(text: &str, name: &str) -> Option<String> {
    let at = text.find(name)?;
    let rest = text[at + name.len()..].trim_start();
    Some(match rest.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?.to_owned(),
        None => rest.split_whitespace().next()?.to_owned(),
    })
}

pub fn draw(first: &str, lines: &[&str], pen: &mut Pen) -> Result<(), String> {
    let way = first.trim_end_matches(':').split_whitespace().nth(1);
    let way = way.and_then(Way::read).unwrap_or(Way::Right);
    let mut branches = vec![Branch {
        name: "main".into(),
        order: None,
        head: None,
    }];
    let mut commits: Vec<Commit> = Vec::new();
    let mut on = 0;
    for text in lines {
        let text = text.trim();
        let (first, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let mut words = rest.split_whitespace();
        let name = words.next().unwrap_or("").trim_matches('"').to_owned();
        let mut made = Commit {
            name: value(rest, "id:").unwrap_or_default(),
            tags: value(rest, "tag:").into_iter().collect(),
            kind: value(rest, "type:").unwrap_or_default(),
            branch: on,
            from: branches[on].head.into_iter().collect(),
            merge: false,
        };
        match first {
            "commit" => {}
            "branch" => {
                let head = branches[on].head;
                let order = value(rest, "order:").and_then(|o| o.parse().ok());
                branches.push(Branch { name, order, head });
                on = branches.len() - 1;
                continue;
            }
            "checkout" | "switch" => {
                on = branches.iter().position(|b| b.name == name).unwrap_or(on);
                continue;
            }
            "merge" => {
                let Some(other) = branches.iter().position(|b| b.name == name) else {
                    continue;
                };
                made.from.extend(branches[other].head);
                made.merge = true;
            }
            "cherry-pick" => {
                let from = value(rest, "id:").unwrap_or_default();
                if let Some(found) = commits.iter().position(|c| c.name == from) {
                    made.from.push(found);
                }
                made.name = String::new();
                made.tags.push(format!("cherry-pick:{from}"));
            }
            _ => continue,
        }
        commits.push(made);
        branches[on].head = Some(commits.len() - 1);
    }
    if commits.is_empty() {
        return Ok(());
    }
    let mut order: Vec<usize> = (0..branches.len()).collect();
    order.sort_by(|a, b| {
        let key = |i: &usize| branches[*i].order.unwrap_or(*i as f32 / 100.);
        key(a).total_cmp(&key(b))
    });
    let mut row = vec![0; branches.len()];
    order.iter().enumerate().for_each(|(r, b)| row[*b] = r);

    let across = way.across();
    let (each, beside) = if across { (56., 54.) } else { (46., 120.) };
    let count = commits.len();
    let place = |i: usize, branch: usize| {
        let along = match way {
            Way::Up | Way::Left => (count - 1 - i) as f32 * each,
            _ => i as f32 * each,
        };
        let side = row[branch] as f32 * beside;
        if across {
            at(along, side)
        } else {
            at(side, along)
        }
    };
    let far = (count - 1) as f32 * each;
    for (i, branch) in branches.iter().enumerate() {
        let side = row[i] as f32 * beside;
        let faint = super::Stroke {
            ink: Ink(Hue::Text, 0.16),
            width: 1.,
            dashed: true,
        };
        let (from, to) = match across {
            true => (at(-20., side), at(far + 20., side)),
            false => (at(side, -20.), at(side, far + 20.)),
        };
        pen.line(from, to, Some(faint));
        let wide = pen.wide(&branch.name, 12.5, true) + 18.;
        let area = match across {
            true => Area::new(-28. - wide, side - 11., wide, 22.),
            false => Area::new(side - wide / 2., -50., wide, 22.),
        };
        pen.rect(area, 11., Some(Ink(Hue::Series(i), 0.22)), None);
        pen.text(area.middle(), &branch.name, 12.5, true, TEXT, 0.5);
    }
    let bend = |from: Spot, to: Spot, merge: bool| {
        if from.x == to.x || from.y == to.y {
            return vec![Step::Move(from), Step::Line(to)];
        }
        // Down to its row first when it branches off, at the end when it merges.
        let corner = match across == merge {
            true => at(to.x, from.y),
            false => at(from.x, to.y),
        };
        let r = 14f32
            .min((to.x - from.x).abs() / 2.)
            .min((to.y - from.y).abs() / 2.);
        let near = |spot: Spot| {
            let sign = |v: f32| if v.abs() < 0.01 { 0. } else { v.signum() };
            at(
                corner.x + sign(spot.x - corner.x) * r,
                corner.y + sign(spot.y - corner.y) * r,
            )
        };
        let (a, b) = (near(from), near(to));
        let half = |s: Spot| at((s.x + corner.x) / 2., (s.y + corner.y) / 2.);
        vec![
            Step::Move(from),
            Step::Line(a),
            Step::Curve(half(a), half(b), b),
            Step::Line(to),
        ]
    };
    for (i, commit) in commits.iter().enumerate() {
        for (n, from) in commit.from.iter().enumerate() {
            let merge = n > 0;
            let hue = match merge {
                true => Hue::Series(commits[*from].branch),
                false => Hue::Series(commit.branch),
            };
            let (a, b) = (place(*from, commits[*from].branch), place(i, commit.branch));
            pen.path(bend(a, b, merge), None, line(Ink(hue, 0.75), 2.4));
        }
    }
    for (i, commit) in commits.iter().enumerate() {
        let spot = place(i, commit.branch);
        let ink = Ink(Hue::Series(commit.branch), 1.);
        let page = Some(Ink(Hue::Back, 1.));
        match commit.kind.as_str() {
            "HIGHLIGHT" => {
                pen.rect(Area::around(spot, 17., 17.), 3., Some(ink), None);
                pen.rect(Area::around(spot, 8., 8.), 1., page, None);
            }
            kind => {
                pen.ellipse(spot, 8., 8., Some(ink), line(Ink(Hue::Back, 1.), 1.5));
                if commit.merge {
                    pen.ellipse(spot, 4., 4., page, None);
                }
                if kind == "REVERSE" {
                    for dy in [-3.2, 3.2] {
                        let stroke = line(Ink(Hue::Back, 1.), 1.8);
                        pen.line(
                            at(spot.x - 3.2, spot.y - dy),
                            at(spot.x + 3.2, spot.y + dy),
                            stroke,
                        );
                    }
                }
            }
        }
        if !commit.name.is_empty() {
            let words = pen.wrap(&commit.name, 11.5, if across { each + 10. } else { 100. });
            if across {
                let (w, h) = pen.extent(&words, 11.5, false);
                let middle = at(spot.x, spot.y + 13. + h / 2.);
                let patch = Area::around(middle, w + 6., h);
                pen.rect(patch, 3., Some(Ink(Hue::Back, 1.)), None);
                pen.words(
                    at(spot.x, spot.y + 13. + h / 2.),
                    &words,
                    11.5,
                    false,
                    MUTED,
                );
            } else {
                pen.text(
                    at(spot.x + 14., spot.y),
                    &words.join(" "),
                    11.5,
                    false,
                    MUTED,
                    0.,
                );
            }
        }
        for (n, tag) in commit.tags.iter().enumerate() {
            let wide = pen.wide(tag, 11., true) + 12.;
            let middle = match across {
                true => at(spot.x, spot.y - 21. - n as f32 * 20.),
                false => at(spot.x - 16. - wide / 2., spot.y),
            };
            let area = Area::around(middle, wide, 17.);
            pen.rect(area, 4., Some(Ink(Hue::Back, 1.)), None);
            pen.rect(
                area,
                4.,
                Some(Ink(Hue::Series(6), 0.22)),
                line(Ink(Hue::Series(6), 0.7), 1.),
            );
            pen.text(middle, tag, 11., true, TEXT, 0.5);
        }
    }
    Ok(())
}
