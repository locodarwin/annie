//! Boxes joined by lines, put in layers so that lines go one way and cross little.
//!
//! What is in a group is laid out by itself first, then stands in its place as one box.
//! A line that goes into a group gets a way through it kept free.

use super::{Area, Spot, at};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Way {
    #[default]
    Down,
    Up,
    Right,
    Left,
}

impl Way {
    pub fn read(name: &str) -> Option<Way> {
        match name {
            "TB" | "TD" | "v" => Some(Way::Down),
            "BT" | "^" => Some(Way::Up),
            "LR" | ">" => Some(Way::Right),
            "RL" | "<" => Some(Way::Left),
            _ => None,
        }
    }

    pub fn across(self) -> bool {
        matches!(self, Way::Right | Way::Left)
    }

    /// From where layers go down to where they go this way, in something this large.
    fn turn(self, s: Spot, (w, h): (f32, f32)) -> Spot {
        let _ = w;
        match self {
            Way::Down => s,
            Way::Up => at(s.x, h - s.y),
            Way::Right => at(s.y, s.x),
            Way::Left => at(h - s.y, s.x),
        }
    }

    /// The other way around, where the size is the turned one.
    fn turn_back(self, s: Spot, (w, h): (f32, f32)) -> Spot {
        match self {
            Way::Down => s,
            Way::Up => at(s.x, h - s.y),
            Way::Right => at(s.y, s.x),
            Way::Left => at(s.y, w - s.x),
        }
    }

    fn size(self, (w, h): (f32, f32)) -> (f32, f32) {
        if self.across() { (h, w) } else { (w, h) }
    }
}

/// Where a line meets a box's edge.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Edge {
    #[default]
    Straight,
    Diamond,
    Round,
}

#[derive(Clone, Default, Debug)]
pub struct Node {
    pub size: (f32, f32),
    pub group: Option<usize>,
    pub edge: Edge,
}

#[derive(Clone, Default, Debug)]
pub struct Group {
    pub parent: Option<usize>,
    /// The words on it.
    pub title: (f32, f32),
    pub way: Option<Way>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum End {
    Node(usize),
    Group(usize),
}

#[derive(Clone, Debug)]
pub struct Link {
    pub from: End,
    pub to: End,
    pub label: (f32, f32),
    /// How many layers it goes down at least.
    pub long: usize,
}

#[derive(Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub groups: Vec<Group>,
    pub links: Vec<Link>,
    pub way: Way,
    /// The room between boxes in a layer, and between layers.
    pub gaps: Option<(f32, f32)>,
}

#[derive(Clone, Default, Debug)]
pub struct Route {
    /// Corners; the line bends smoothly between each two.
    pub spots: Vec<Spot>,
    pub label: Option<Spot>,
    /// It goes from side to side, not from top to bottom.
    pub across: bool,
    /// It leads back to where it is from.
    pub around: bool,
}

pub struct Placed {
    pub nodes: Vec<Area>,
    pub groups: Vec<Area>,
    pub routes: Vec<Route>,
}

/// A line that crosses the edge of what is laid out: at the top, or at the bottom.
#[derive(Clone, Copy)]
struct Port {
    link: usize,
    end: End,
    top: bool,
}

/// Everything in a group, as if layers go down.
struct Level {
    size: (f32, f32),
    nodes: Vec<(usize, Area)>,
    groups: Vec<(usize, Area)>,
    routes: Vec<(usize, Route)>,
    /// From each port to the box it leads to.
    ports: Vec<Vec<Spot>>,
}

/// Something in a layer.
#[derive(Clone, Default, Debug)]
struct Unit {
    w: f32,
    /// Without the room for a loop beside it.
    box_w: f32,
    h: f32,
    layer: usize,
    x: f32,
    /// It only holds a place for a line.
    thin: bool,
    edge: Edge,
}

/// One line, or its part here, from the upper end to the lower.
struct Chain {
    link: usize,
    /// Drawn the other way than it is laid out.
    turned: bool,
    upper: usize,
    lower: usize,
    /// Which of a group's ports it goes through.
    upper_port: Option<usize>,
    lower_port: Option<usize>,
    between: Vec<usize>,
    label: Option<usize>,
    /// The port of this level that it leads to.
    port: Option<usize>,
}

/// A place where a line meets a unit, from the unit's middle.
type Reach = (usize, f32);

impl Graph {
    pub fn lay(&self) -> Placed {
        let level = self.level(None, self.way, &[]);
        let turn = |s: Spot| self.way.turn(s, level.size);
        let turned = |area: &Area| turned(area, turn);
        let mut out = Placed {
            nodes: vec![Area::default(); self.nodes.len()],
            groups: vec![Area::default(); self.groups.len()],
            routes: vec![Route::default(); self.links.len()],
        };
        for (i, area) in &level.nodes {
            out.nodes[*i] = turned(area);
        }
        for (i, area) in &level.groups {
            out.groups[*i] = turned(area);
        }
        for (i, route) in level.routes {
            out.routes[i] = Route {
                spots: route.spots.into_iter().map(turn).collect(),
                label: route.label.map(turn),
                across: route.across,
                around: route.around,
            };
        }
        out
    }

    fn home(&self, end: End) -> Option<usize> {
        match end {
            End::Node(n) => self.nodes[n].group,
            End::Group(g) => self.groups[g].parent,
        }
    }

    /// The box in a level that an end is, or is in. None if it is somewhere else.
    fn seen_from(&self, level: Option<usize>, mut end: End) -> Option<End> {
        loop {
            let home = self.home(end);
            if home == level {
                return Some(end);
            }
            end = End::Group(home?);
        }
    }

    fn level(&self, level: Option<usize>, way: Way, ports: &[Port]) -> Level {
        let (beside, under) = self.gaps.unwrap_or((34., 42.));
        // What stands here.
        let mut ends: Vec<End> = Vec::new();
        let own = |group: Option<usize>| group == level;
        ends.extend(
            (0..self.nodes.len())
                .filter(|n| own(self.nodes[*n].group))
                .map(End::Node),
        );
        ends.extend(
            (0..self.groups.len())
                .filter(|g| own(self.groups[*g].parent))
                .map(End::Group),
        );
        let unit = |end: End| ends.iter().position(|e| *e == end);

        // The lines between them.
        let mut chains: Vec<Chain> = Vec::new();
        for (i, link) in self.links.iter().enumerate() {
            let from = self.seen_from(level, link.from);
            let to = self.seen_from(level, link.to);
            let (Some(from), Some(to)) = (from, to) else {
                continue;
            };
            let (Some(from), Some(to)) = (unit(from), unit(to)) else {
                continue;
            };
            // One between two things in the same group is of that group.
            if from == to && matches!(ends[from], End::Group(_)) {
                continue;
            }
            chains.push(Chain {
                link: i,
                turned: false,
                upper: from,
                lower: to,
                upper_port: None,
                lower_port: None,
                between: Vec::new(),
                label: None,
                port: None,
            });
        }
        let loops: Vec<Chain> = chains.extract_if(.., |c| c.upper == c.lower).collect();
        break_circles(ends.len(), &mut chains);

        // Groups are laid out, with a way in for each line that ends inside.
        let mut inside: Vec<Vec<Port>> = vec![Vec::new(); ends.len()];
        let mut enter = |unit: usize, end: End, link: usize, top: bool| {
            (matches!(ends[unit], End::Group(_)) && ends[unit] != end).then(|| {
                inside[unit].push(Port { link, end, top });
                inside[unit].len() - 1
            })
        };
        for chain in &mut chains {
            let link = &self.links[chain.link];
            let (upper, lower) = match chain.turned {
                true => (link.to, link.from),
                false => (link.from, link.to),
            };
            chain.upper_port = enter(chain.upper, upper, chain.link, false);
            chain.lower_port = enter(chain.lower, lower, chain.link, true);
        }
        for (i, port) in ports.iter().enumerate() {
            let Some(at) = self.seen_from(level, port.end).and_then(unit) else {
                continue;
            };
            let within = enter(at, port.end, port.link, port.top);
            let outside = ends.len() + i;
            let (upper, lower) = if port.top {
                (outside, at)
            } else {
                (at, outside)
            };
            chains.push(Chain {
                link: port.link,
                turned: false,
                upper,
                lower,
                upper_port: within.filter(|_| !port.top),
                lower_port: within.filter(|_| port.top),
                between: Vec::new(),
                label: None,
                port: Some(i),
            });
        }
        let mut levels: Vec<Option<(Way, Level)>> = Vec::new();
        let mut units: Vec<Unit> = Vec::new();
        for (end, ports) in ends.iter().zip(&inside) {
            match *end {
                End::Node(n) => {
                    let node = &self.nodes[n];
                    let (box_w, h) = way.size(node.size);
                    let mut w = box_w;
                    if loops.iter().any(|c| ends[c.upper] == *end) {
                        w += 56.;
                    }
                    units.push(Unit {
                        w,
                        box_w,
                        h,
                        edge: node.edge,
                        ..Unit::default()
                    });
                    levels.push(None);
                }
                End::Group(g) => {
                    // Its own way only if nothing leads into it, as elsewhere.
                    let own = self.groups[g].way.filter(|_| ports.is_empty());
                    let own = own.unwrap_or(way);
                    let laid = self.level(Some(g), own, ports);
                    let (w, h) = way.size(own.size(laid.size));
                    units.push(Unit {
                        w,
                        box_w: w,
                        h,
                        ..Unit::default()
                    });
                    levels.push(Some((own, laid)));
                }
            }
        }
        let thin = Unit {
            thin: true,
            ..Unit::default()
        };
        units.resize(ends.len() + ports.len(), thin.clone());

        self.layers(&mut units, ends.len(), ports, &chains);
        // Lines hold a place in each layer they pass.
        for chain in &mut chains {
            let (from, to) = (units[chain.upper].layer, units[chain.lower].layer);
            for layer in from + 1..to {
                chain.between.push(units.len());
                units.push(Unit {
                    layer,
                    ..thin.clone()
                });
            }
            let (w, h) = way.size(self.links[chain.link].label);
            if w * h > 0. && chain.port.is_none() && !chain.between.is_empty() {
                let middle = chain.between[chain.between.len() / 2];
                (units[middle].w, units[middle].h) = (w + 12., h + 6.);
                chain.label = Some(middle);
            }
        }

        let offset = |unit: usize, port: Option<usize>, chain: &Chain| -> f32 {
            let found = port.and_then(|p| {
                let (_, laid) = levels.get(unit)?.as_ref()?;
                Some(laid.ports[p].first()?.x - laid.size.0 / 2.)
            });
            let _ = chain;
            found.unwrap_or(0.)
        };
        // Each piece of a line, from one layer to the next.
        let mut pieces: Vec<(Reach, Reach)> = Vec::new();
        for chain in &chains {
            let mut last = (chain.upper, offset(chain.upper, chain.upper_port, chain));
            for unit in &chain.between {
                pieces.push((last, (*unit, 0.)));
                last = (*unit, 0.);
            }
            let lower = (chain.lower, offset(chain.lower, chain.lower_port, chain));
            pieces.push((last, lower));
        }
        let count = units.iter().map(|u| u.layer + 1).max().unwrap_or(0);
        let mut layers: Vec<Vec<usize>> = vec![Vec::new(); count];
        for unit in first_order(&units, &pieces) {
            layers[units[unit].layer].push(unit);
        }
        let layers = order(layers, &units, &pieces);
        let through: Vec<&[usize]> = chains.iter().map(|c| &c.between[..]).collect();
        across(&layers, &mut units, &pieces, &through, beside);

        // How far down each layer is.
        let pad = match level {
            Some(_) => 16.,
            None => 0.,
        };
        let title = level.map_or((0., 0.), |g| self.groups[g].title);
        let (title_w, title_h) = title;
        // Words are on top, whichever way the layers go.
        let (before, first) = match (level.is_some(), way) {
            (false, _) => (0., 0.),
            (true, Way::Down) => (0., title_h + 6.),
            (true, Way::Up) => (0., 0.),
            (true, _) => (title_h + 6., 0.),
        };
        let last = if level.is_some() && way == Way::Up {
            title_h + 6.
        } else {
            0.
        };
        let mut y = pad + first;
        let mut middles = Vec::new();
        for (i, layer) in layers.iter().enumerate() {
            let tall = layer.iter().map(|u| units[*u].h).fold(0., f32::max);
            // The layers of ports have nothing in them.
            let empty = |layer: &[usize]| {
                layer
                    .iter()
                    .all(|u| (ends.len()..ends.len() + ports.len()).contains(u))
            };
            middles.push((y + tall / 2., tall));
            y += tall;
            if i + 1 < layers.len() {
                y += match empty(layer) || empty(&layers[i + 1]) {
                    true => 12.,
                    false => under,
                };
            }
        }
        let tall = y + pad + last;
        let left = units
            .iter()
            .map(|u| u.x - u.w / 2.)
            .fold(f32::MAX, f32::min);
        let right = units
            .iter()
            .map(|u| u.x + u.w / 2.)
            .fold(f32::MIN, f32::max);
        let mut wide = (right - left).max(0.) + pad * 2. + before;
        let mut by = pad + before - left;
        if !way.across() && wide < title_w + 24. {
            by += (title_w + 24. - wide) / 2.;
            wide = title_w + 24.;
        }
        for unit in &mut units {
            unit.x += by;
        }
        let tall = if way.across() {
            tall.max(title_w + 24.)
        } else {
            tall
        };

        // From units back to what they are.
        let mut out = Level {
            size: (wide, tall),
            nodes: Vec::new(),
            groups: Vec::new(),
            routes: Vec::new(),
            ports: vec![Vec::new(); ports.len()],
        };
        let mut insides: Vec<Vec<Vec<Spot>>> = Vec::new();
        for ((end, unit), laid) in ends.iter().zip(&units).zip(levels) {
            let middle = at(unit.x, middles[unit.layer].0);
            let area = Area::around(middle, unit.w, unit.h);
            insides.push(Vec::new());
            match (*end, laid) {
                (End::Node(n), _) => {
                    let (w, h) = way.size(self.nodes[n].size);
                    out.nodes.push((n, Area::around(middle, w, h)));
                }
                (End::Group(g), Some((own, laid))) => {
                    out.groups.push((g, area));
                    // As it is seen, and from there as this level has it.
                    let seen = own.size(laid.size);
                    let turn = |s: Spot| {
                        let s = way.turn_back(own.turn(s, laid.size), seen);
                        at(s.x + area.x, s.y + area.y)
                    };
                    let nodes = laid.nodes.iter();
                    out.nodes.extend(nodes.map(|(i, a)| (*i, turned(a, turn))));
                    let groups = laid.groups.iter();
                    out.groups
                        .extend(groups.map(|(i, a)| (*i, turned(a, turn))));
                    for (i, route) in laid.routes {
                        let spots = route.spots.into_iter().map(turn).collect();
                        let label = route.label.map(turn);
                        let (across, around) = (route.across, route.around);
                        out.routes.push((
                            i,
                            Route {
                                spots,
                                label,
                                across,
                                around,
                            },
                        ));
                    }
                    if let Some(last) = insides.last_mut() {
                        *last = laid
                            .ports
                            .into_iter()
                            .map(|p| p.into_iter().map(turn).collect())
                            .collect();
                    }
                }
                _ => {}
            }
        }

        // Where lines meet a box they spread along its side.
        let mut meets: Vec<(usize, bool, usize, f32)> = Vec::new();
        for (i, chain) in chains.iter().enumerate() {
            let next = chain.between.first().unwrap_or(&chain.lower);
            let before = chain.between.last().unwrap_or(&chain.upper);
            if chain.upper_port.is_none() {
                meets.push((chain.upper, false, i, units[*next].x));
            }
            if chain.lower_port.is_none() {
                meets.push((chain.lower, true, i, units[*before].x));
            }
        }
        meets.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then(a.3.total_cmp(&b.3)));
        let mut spots: Vec<[Spot; 2]> = vec![[Spot::default(); 2]; chains.len()];
        for same in meets.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
            let (number, top) = (same[0].0, same[0].1);
            let unit = &units[number];
            let middle = at(unit.x, middles[unit.layer].0);
            let share = match unit.edge {
                Edge::Straight => 0.64,
                Edge::Round => 0.75,
                Edge::Diamond => 0.5,
            };
            let step = (unit.box_w * share / same.len() as f32).min(18.);
            for (i, (_, _, chain, _)) in same.iter().enumerate() {
                let dx = step * (i as f32 - (same.len() as f32 - 1.) / 2.);
                let part = (dx / (unit.box_w / 2.).max(1.)).abs().min(1.);
                let dy = unit.h / 2.
                    * match unit.edge {
                        Edge::Straight => 1.,
                        Edge::Diamond => 1. - part,
                        Edge::Round => (1. - part * part).sqrt(),
                    };
                let dy = if top { -dy } else { dy };
                spots[*chain][top as usize] = at(middle.x + dx, middle.y + dy);
            }
        }
        // One alone on its side goes straight on, if what it leads to is over it or under it.
        let alone = |unit: usize, top: bool| {
            let same = meets.iter().filter(|m| (m.0, m.1) == (unit, top));
            same.count() == 1 && units[unit].edge == Edge::Straight
        };
        for (chain, spots) in chains.iter().zip(&mut spots) {
            for top in [false, true] {
                let (unit, port) = match top {
                    false => (chain.upper, chain.upper_port),
                    true => (chain.lower, chain.lower_port),
                };
                if port.is_some() || !alone(unit, top) {
                    continue;
                }
                let held = match top {
                    false => chain.between.first(),
                    true => chain.between.last(),
                };
                let other = match (held, top) {
                    (Some(held), _) => units[*held].x,
                    (None, false) if chain.lower_port.is_some() => continue,
                    (None, true) if chain.upper_port.is_some() => continue,
                    _ => spots[!top as usize].x,
                };
                let unit = &units[unit];
                if (other - unit.x).abs() < unit.box_w / 2. - 9. {
                    spots[top as usize].x = other;
                }
            }
        }
        for (chain, [upper, lower]) in chains.iter().zip(spots) {
            let mut route: Vec<Spot> = Vec::new();
            match chain.upper_port {
                Some(port) => route.extend(insides[chain.upper][port].iter().rev()),
                None => route.push(upper),
            }
            for unit in &chain.between {
                let (y, tall) = middles[units[*unit].layer];
                let x = units[*unit].x;
                route.push(at(x, y - tall / 2.));
                if tall > 1. {
                    route.push(at(x, y + tall / 2.));
                }
            }
            match chain.lower_port {
                Some(port) => route.extend(&insides[chain.lower][port]),
                None => route.push(lower),
            }
            if let Some(port) = chain.port {
                // To the very edge.
                let edge = if ports[port].top { 0. } else { tall };
                match ports[port].top {
                    true => route[0].y = edge,
                    false => {
                        if let Some(last) = route.last_mut() {
                            last.y = edge;
                        }
                        route.reverse();
                    }
                }
                out.ports[port] = route;
                continue;
            }
            if chain.turned {
                route.reverse();
            }
            let label = chain
                .label
                .map(|u| at(units[u].x, middles[units[u].layer].0));
            let spots = route;
            let across = way.across();
            out.routes.push((
                chain.link,
                Route {
                    spots,
                    label,
                    across,
                    around: false,
                },
            ));
        }
        for chain in &loops {
            let unit = &units[chain.upper];
            let middle = middles[unit.layer].0;
            let edge = unit.x + unit.w / 2. - 28.;
            let reach = (unit.h * 0.25).min(12.);
            let far = edge + 26.;
            let spots = vec![
                at(edge, middle - reach),
                at(far, middle - reach),
                at(far, middle + reach),
                at(edge, middle + reach),
            ];
            let label = Some(at(far, middle));
            let across = way.across();
            out.routes.push((
                chain.link,
                Route {
                    spots,
                    label,
                    across,
                    around: true,
                },
            ));
        }
        out
    }

    /// Which layer everything is in: under all that leads to it, but no further down than
    /// it has to be.
    fn layers(&self, units: &mut [Unit], own: usize, ports: &[Port], chains: &[Chain]) {
        let long = |chain: &Chain| {
            let link = &self.links[chain.link];
            let labeled = link.label.0 > 0. && chain.port.is_none();
            match chain.port {
                Some(_) => 1,
                None => link.long.max(1 + labeled as usize),
            }
        };
        let within: Vec<&Chain> = chains.iter().filter(|c| c.port.is_none()).collect();
        let first = ports.iter().any(|p| p.top) as usize;
        for unit in &mut units[..own] {
            unit.layer = first;
        }
        // There are no circles, so this ends.
        for _ in 0..=own {
            let mut moved = false;
            for chain in &within {
                let least = units[chain.upper].layer + long(chain);
                if units[chain.lower].layer < least {
                    units[chain.lower].layer = least;
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
        for _ in 0..3 {
            for unit in 0..own {
                let into = within.iter().filter(|c| c.lower == unit).count();
                let outof = within.iter().filter(|c| c.upper == unit);
                let room = outof.clone().map(|c| units[c.lower].layer - long(c)).min();
                if let Some(room) = room.filter(|_| outof.count() > into) {
                    units[unit].layer = room.max(units[unit].layer);
                }
            }
        }
        let last = units[..own].iter().map(|u| u.layer).max().unwrap_or(0);
        for (unit, port) in units[own..].iter_mut().zip(ports) {
            unit.layer = if port.top { 0 } else { last + 1 };
        }
    }
}

fn turned(area: &Area, turn: impl Fn(Spot) -> Spot) -> Area {
    let (a, b) = (
        turn(at(area.x, area.y)),
        turn(at(area.right(), area.bottom())),
    );
    Area::new(
        a.x.min(b.x),
        a.y.min(b.y),
        (a.x - b.x).abs(),
        (a.y - b.y).abs(),
    )
}

/// Turns lines around until none lead back to where they came from.
fn break_circles(count: usize, chains: &mut [Chain]) {
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); count];
    let mut into = vec![0; count];
    for (i, chain) in chains.iter().enumerate() {
        out[chain.upper].push(i);
        into[chain.lower] += 1;
    }
    // 0 for not seen, 1 for on the way, 2 for done.
    let mut seen = vec![0u8; count];
    let mut turn = Vec::new();
    let starts = (0..count).filter(|u| into[*u] == 0).chain(0..count);
    for start in starts.collect::<Vec<_>>() {
        if seen[start] != 0 {
            continue;
        }
        let mut stack = vec![(start, 0)];
        seen[start] = 1;
        while let Some((unit, next)) = stack.last_mut() {
            let Some(chain) = out[*unit].get(*next) else {
                seen[*unit] = 2;
                stack.pop();
                continue;
            };
            *next += 1;
            let to = chains[*chain].lower;
            match seen[to] {
                0 => {
                    seen[to] = 1;
                    stack.push((to, 0));
                }
                1 => turn.push(*chain),
                _ => {}
            }
        }
    }
    for i in turn {
        let chain = &mut chains[i];
        std::mem::swap(&mut chain.upper, &mut chain.lower);
        chain.turned = !chain.turned;
    }
}

/// Everything, with what is joined near each other.
fn first_order(units: &[Unit], pieces: &[(Reach, Reach)]) -> Vec<usize> {
    let mut near: Vec<Vec<usize>> = vec![Vec::new(); units.len()];
    for ((a, _), (b, _)) in pieces {
        near[*a].push(*b);
        near[*b].push(*a);
    }
    let mut starts: Vec<usize> = (0..units.len()).collect();
    starts.sort_by_key(|u| units[*u].layer);
    let mut seen = vec![false; units.len()];
    let mut out = Vec::new();
    for start in starts {
        let mut stack = vec![start];
        while let Some(unit) = stack.pop() {
            if std::mem::replace(&mut seen[unit], true) {
                continue;
            }
            out.push(unit);
            stack.extend(near[unit].iter().rev().filter(|u| !seen[**u]));
        }
    }
    out
}

/// Orders each layer so that few lines cross.
fn order(
    mut layers: Vec<Vec<usize>>,
    units: &[Unit],
    pieces: &[(Reach, Reach)],
) -> Vec<Vec<usize>> {
    let mut up: Vec<Vec<Reach>> = vec![Vec::new(); units.len()];
    let mut down: Vec<Vec<Reach>> = vec![Vec::new(); units.len()];
    for ((a, x), (b, y)) in pieces {
        // The share of the box to the left of where the line is.
        let part = |unit: usize, x: f32| x / units[unit].w.max(1.);
        down[*a].push((*b, part(*b, *y)));
        up[*b].push((*a, part(*a, *x)));
    }
    let mut place = vec![0.; units.len()];
    let settle = |layers: &[Vec<usize>], place: &mut Vec<f32>| {
        for layer in layers {
            layer
                .iter()
                .enumerate()
                .for_each(|(i, u)| place[*u] = i as f32);
        }
    };
    let crossings = |layers: &[Vec<usize>], place: &[f32]| -> usize {
        let mut count = 0;
        for layer in layers {
            let mut ends: Vec<(f32, f32)> = Vec::new();
            for unit in layer {
                ends.extend(
                    down[*unit]
                        .iter()
                        .map(|(to, part)| (place[*unit], place[*to] + part)),
                );
            }
            for (i, a) in ends.iter().enumerate() {
                count += ends[i + 1..]
                    .iter()
                    .filter(|b| b.0 > a.0 && b.1 < a.1)
                    .count();
            }
        }
        count
    };
    settle(&layers, &mut place);
    let large = pieces.len() > 1500;
    let mut best = (crossings(&layers, &place), layers.clone());
    for round in 0..if large { 6 } else { 24 } {
        if best.0 == 0 {
            break;
        }
        let downward = round % 2 == 0;
        let count = layers.len();
        for i in 1..count {
            let i = if downward { i } else { count - 1 - i };
            let near = if downward { &up } else { &down };
            let mut keyed: Vec<(f32, usize)> = layers[i]
                .iter()
                .map(|unit| {
                    let all = &near[*unit];
                    let sum: f32 = all.iter().map(|(u, part)| place[*u] + part).sum();
                    let own = place[*unit];
                    (
                        if all.is_empty() {
                            own
                        } else {
                            sum / all.len() as f32
                        },
                        *unit,
                    )
                })
                .collect();
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
            layers[i] = keyed.into_iter().map(|(_, u)| u).collect();
            layers[i]
                .iter()
                .enumerate()
                .for_each(|(i, u)| place[*u] = i as f32);
        }
        // Two beside each other change places if that is better.
        for layer in layers.iter_mut().take(if large { 0 } else { count }) {
            for at in 1..layer.len() {
                let (a, b) = (layer[at - 1], layer[at]);
                let crossed = |a: usize, b: usize| {
                    let mut count = 0isize;
                    for near in [&up, &down] {
                        for (x, p) in &near[a] {
                            let x = place[*x] + p;
                            let over = near[b].iter().filter(|(y, q)| place[*y] + q < x);
                            count += over.count() as isize;
                        }
                    }
                    count
                };
                if crossed(a, b) > crossed(b, a) {
                    layer.swap(at - 1, at);
                    (place[a], place[b]) = (at as f32, at as f32 - 1.);
                }
            }
        }
        let now = crossings(&layers, &place);
        if now < best.0 {
            best = (now, layers.clone());
        }
    }
    best.1
}

/// Moves everything along its layer to where its lines are straightest.
fn across(
    layers: &[Vec<usize>],
    units: &mut [Unit],
    pieces: &[(Reach, Reach)],
    through: &[&[usize]],
    beside: f32,
) {
    // The place in the other box less the one in this, and how much the line matters.
    let mut up: Vec<Vec<(usize, f32, f32)>> = vec![Vec::new(); units.len()];
    let mut down = up.clone();
    for ((a, x), (b, y)) in pieces {
        let thin = |u: usize| units[u].thin as u8 as f32;
        let weight = 1. + 2.5 * (thin(*a) + thin(*b));
        up[*b].push((*a, x - y, weight));
        down[*a].push((*b, y - x, weight));
    }
    let gap = |a: &Unit, b: &Unit| {
        let space = match (a.thin, b.thin) {
            (false, false) => beside,
            _ => beside.min(18.),
        };
        (a.w + b.w) / 2. + space
    };
    for layer in layers {
        let mut x = 0.;
        for (i, unit) in layer.iter().enumerate() {
            if i > 0 {
                x += gap(&units[layer[i - 1]], &units[*unit]);
            }
            units[*unit].x = x;
        }
    }
    // Which line each place that is held belongs to.
    let mut line = vec![usize::MAX; units.len()];
    for (i, held) in through.iter().enumerate().filter(|(_, h)| h.len() > 1) {
        held.iter().for_each(|u| line[*u] = i);
    }
    let count = layers.len();
    for round in 0..40 {
        let downward = round % 2 == 0;
        for i in 0..count {
            let layer = &layers[if downward { i } else { count - 1 - i }];
            // First what comes from one side, then all of it.
            let near = |unit: usize| -> (f32, f32) {
                let both = round >= 10;
                // Lines that go far are straight before anything else.
                if let Some(held) = through.get(line[unit]).filter(|_| both) {
                    let sum: f32 = held.iter().map(|u| units[*u].x).sum();
                    let (first, last) = (held[0], held[held.len() - 1]);
                    let ends = up[first].iter().chain(&down[last]);
                    let (mut all, mut much) = (sum, held.len() as f32);
                    for (other, by, _) in ends {
                        all += units[*other].x + by;
                        much += 1.;
                    }
                    return (all / much, 12.);
                }
                let ups = up[unit].iter().filter(|_| both || downward);
                let downs = down[unit].iter().filter(|_| both || !downward);
                let (mut sum, mut all) = (0., 0.);
                for (other, by, weight) in ups.chain(downs) {
                    sum += (units[*other].x + by) * weight;
                    all += weight;
                }
                match all > 0. {
                    true => (sum / all, all),
                    false => (units[unit].x, 0.05),
                }
            };
            // Blocks of units that touch, with where each would like to be.
            let mut blocks: Vec<(f32, f32, usize)> = Vec::new();
            let mut offsets = Vec::new();
            let mut offset = 0.;
            for (i, unit) in layer.iter().enumerate() {
                if i > 0 {
                    offset += gap(&units[layer[i - 1]], &units[*unit]);
                }
                offsets.push(offset);
                let (want, weight) = near(*unit);
                blocks.push(((want - offset) * weight, weight, 1));
                while let [.., a, b] = blocks[..] {
                    if a.0 / a.1 <= b.0 / b.1 {
                        break;
                    }
                    blocks.pop();
                    blocks.pop();
                    blocks.push((a.0 + b.0, a.1 + b.1, a.2 + b.2));
                }
            }
            let mut at = 0;
            for (sum, weight, count) in blocks {
                for i in at..at + count {
                    units[layer[i]].x = sum / weight + offsets[i];
                }
                at += count;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(group: Option<usize>) -> Node {
        Node {
            size: (80., 40.),
            group,
            edge: Edge::Straight,
        }
    }

    fn link(from: usize, to: usize) -> Link {
        Link {
            from: End::Node(from),
            to: End::Node(to),
            label: (0., 0.),
            long: 1,
        }
    }

    /// Whatever is joined to what, boxes never overlap and lines end at their boxes.
    #[test]
    fn boxes_stay_apart() {
        let mut seed = 7u32;
        let mut random = |most: usize| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as usize % most
        };
        for way in [Way::Down, Way::Up, Way::Right, Way::Left] {
            for _ in 0..60 {
                let count = 2 + random(14);
                let mut graph = Graph {
                    way,
                    ..Graph::default()
                };
                for parent in [None, Some(0), None] {
                    graph.groups.push(Group {
                        parent,
                        title: (50., 20.),
                        way: None,
                    });
                }
                for _ in 0..count {
                    let group = random(5);
                    graph.nodes.push(node((group < 3).then_some(group)));
                }
                for _ in 0..random(20) {
                    let mut link = link(random(count), random(count));
                    if random(3) == 0 {
                        link.label = (40., 20.);
                    }
                    graph.links.push(link);
                }
                let placed = graph.lay();
                let apart = |a: &Area, b: &Area| {
                    a.right() <= b.x + 0.5
                        || b.right() <= a.x + 0.5
                        || a.bottom() <= b.y + 0.5
                        || b.bottom() <= a.y + 0.5
                };
                for (i, a) in placed.nodes.iter().enumerate() {
                    assert!((a.w - 80.).abs() < 0.1 && (a.h - 40.).abs() < 0.1, "{a:?}");
                    for b in &placed.nodes[i + 1..] {
                        assert!(apart(a, b), "{a:?} is on {b:?}");
                    }
                    for (g, group) in placed.groups.iter().enumerate() {
                        let mut home = graph.nodes[i].group;
                        while home.is_some_and(|h| h != g) {
                            home = home.and_then(|h| graph.groups[h].parent);
                        }
                        if home.is_none() && group.w > 0. {
                            assert!(apart(a, group), "{a:?} is in {group:?}");
                        }
                    }
                }
                for (link, route) in graph.links.iter().zip(&placed.routes) {
                    let near = |end: End, spot: Option<&Spot>| {
                        let End::Node(n) = end else { return true };
                        let area = placed.nodes[n].grown(1.);
                        spot.is_some_and(|s| {
                            (area.x..=area.right()).contains(&s.x)
                                && (area.y..=area.bottom()).contains(&s.y)
                        })
                    };
                    assert!(near(link.from, route.spots.first()), "{route:?}");
                    assert!(near(link.to, route.spots.last()), "{route:?}");
                }
            }
        }
    }
}
