//! Fonts as files: how wide letters are, how near they stand, and a font with only the
//! letters that a document needs.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::diagram::{Spot, Step};
use crate::flate;

pub struct Face {
    data: Cow<'static, [u8]>,
    /// Where each table is.
    tables: HashMap<[u8; 4], (usize, usize)>,
    units: f32,
    pub count: u16,
    /// How many letters have a width of their own; the rest are as wide as the last.
    widths: u16,
    cmap: usize,
    long: bool,
    pub ascent: f32,
    pub descent: f32,
    /// Its outlines are of the PostScript kind.
    pub cff: bool,
    /// Where tables of pairs of letters are, from the file's start.
    pairs: Vec<usize>,
    near: RefCell<HashMap<(u16, u16), f32>>,
    /// Glyphs asked for before.
    known: RefCell<HashMap<char, u16>>,
}

impl Face {
    pub fn new(data: Cow<'static, [u8]>, index: usize) -> Option<Face> {
        let at = match data.get(..4)? {
            b"ttcf" => long(&data, 12 + index * 4)? as usize,
            _ => 0,
        };
        let mut tables = HashMap::new();
        for i in 0..short(&data, at + 4)? as usize {
            let entry = at + 12 + i * 16;
            let name: [u8; 4] = data.get(entry..entry + 4)?.try_into().ok()?;
            let (from, len) = (
                long(&data, entry + 8)? as usize,
                long(&data, entry + 12)? as usize,
            );
            data.get(from..from + len)?;
            tables.insert(name, (from, len));
        }
        let table = |name: &[u8; 4]| tables.get(name).map(|t| t.0);
        let (head, hhea) = (table(b"head")?, table(b"hhea")?);
        let units = short(&data, head + 18)? as f32;
        let cmap = best_cmap(&data, table(b"cmap")?);
        let signed = |at| Some(short(&data, at)? as i16 as f32);
        let mut face = Face {
            units,
            count: short(&data, table(b"maxp")? + 4)?,
            widths: short(&data, hhea + 34)?.max(1),
            cmap: cmap?,
            long: short(&data, head + 50)? == 1,
            ascent: signed(hhea + 4)? / units,
            descent: signed(hhea + 6)? / units,
            cff: !tables.contains_key(b"glyf"),
            pairs: Vec::new(),
            near: RefCell::default(),
            known: RefCell::default(),
            tables,
            data,
        };
        face.pairs = face.find_pairs().unwrap_or_default();
        (units > 0. && (!face.cff || face.at(b"CFF ").is_some())).then_some(face)
    }

    fn at(&self, name: &[u8; 4]) -> Option<usize> {
        self.tables.get(name).map(|t| t.0)
    }

    pub fn table(&self, name: &[u8; 4]) -> Option<&[u8]> {
        let (from, len) = self.tables.get(name)?;
        self.data.get(*from..from + len)
    }

    fn short(&self, at: usize) -> Option<u16> {
        short(&self.data, at)
    }

    /// The glyph for a letter, or 0 if there is none.
    pub fn glyph(&self, c: char) -> u16 {
        let mut known = self.known.borrow_mut();
        *known
            .entry(c)
            .or_insert_with(|| self.look_up(c as u32).unwrap_or(0))
    }

    fn look_up(&self, c: u32) -> Option<u16> {
        let at = self.cmap;
        if self.short(at)? == 12 {
            let (mut low, mut high) = (0, long(&self.data, at + 12)? as usize);
            while low < high {
                let middle = (low + high) / 2;
                let group = at + 16 + middle * 12;
                let (first, last) = (long(&self.data, group)?, long(&self.data, group + 4)?);
                match c {
                    _ if c < first => high = middle,
                    _ if c > last => low = middle + 1,
                    _ => return Some((long(&self.data, group + 8)? + c - first) as u16),
                }
            }
            return None;
        }
        let c = u16::try_from(c).ok()?;
        let twice = self.short(at + 6)? as usize;
        let (ends, starts) = (at + 14, at + 16 + twice);
        let (mut low, mut high) = (0, twice / 2);
        while low < high {
            let middle = (low + high) / 2;
            match self.short(ends + middle * 2)? < c {
                true => low = middle + 1,
                false => high = middle,
            }
        }
        let first = self.short(starts + low * 2)?;
        if c < first {
            return None;
        }
        let delta = self.short(starts + twice + low * 2)?;
        let place = starts + twice * 2 + low * 2;
        match self.short(place)? {
            0 => Some(c.wrapping_add(delta)),
            offset => match self.short(place + offset as usize + (c - first) as usize * 2)? {
                0 => None,
                glyph => Some(glyph.wrapping_add(delta)),
            },
        }
    }

    pub fn has(&self, c: char) -> bool {
        self.glyph(c) != 0
    }

    /// How far a glyph moves on, in parts of the size.
    pub fn advance(&self, glyph: u16) -> f32 {
        let of =
            |glyph: u16| self.short(self.at(b"hmtx")? + glyph.min(self.widths - 1) as usize * 4);
        of(glyph).unwrap_or(0) as f32 / self.units
    }

    /// How much nearer two glyphs stand, in parts of the size.
    pub fn near(&self, a: u16, b: u16) -> f32 {
        if self.pairs.is_empty() {
            return 0.;
        }
        let mut near = self.near.borrow_mut();
        *near.entry((a, b)).or_insert_with(|| {
            let mut all = self.pairs.iter().map(|at| self.pair(*at, a, b));
            all.find_map(|p| p).unwrap_or(0) as f32 / self.units
        })
    }

    /// The glyphs of a text and where each begins, in parts of the size; and how wide all
    /// of it is.
    pub fn set(&self, text: &str) -> (Vec<(u16, f32)>, f32) {
        let (mut x, mut before) = (0., None);
        let mut out = Vec::with_capacity(text.len());
        for c in text.chars() {
            let glyph = self.glyph(c);
            if let Some(before) = before {
                x += self.near(before, glyph);
            }
            out.push((glyph, x));
            x += self.advance(glyph);
            before = Some(glyph);
        }
        (out, x)
    }

    pub fn wide(&self, text: &str, size: f32) -> f32 {
        self.set(text).1 * size
    }

    /// The tables of the pairs that a font says are for kerning.
    fn find_pairs(&self) -> Option<Vec<usize>> {
        let gpos = self.at(b"GPOS")?;
        let features = gpos + self.short(gpos + 6)? as usize;
        let lookups = gpos + self.short(gpos + 8)? as usize;
        let mut wanted = BTreeSet::new();
        for i in 0..self.short(features)? as usize {
            let entry = features + 2 + i * 6;
            if self.data.get(entry..entry + 4)? == b"kern" {
                let feature = features + self.short(entry + 4)? as usize;
                for n in 0..self.short(feature + 2)? as usize {
                    wanted.insert(self.short(feature + 4 + n * 2)?);
                }
            }
        }
        let mut out = Vec::new();
        for i in wanted {
            let lookup = lookups + self.short(lookups + 2 + i as usize * 2)? as usize;
            let kind = self.short(lookup)?;
            for n in 0..self.short(lookup + 4)? as usize {
                let table = lookup + self.short(lookup + 6 + n * 2)? as usize;
                match kind {
                    2 => out.push(table),
                    // One that only says where the real one is.
                    9 if self.short(table + 2)? == 2 => {
                        out.push(table + long(&self.data, table + 4)? as usize)
                    }
                    _ => {}
                }
            }
        }
        Some(out)
    }

    fn covered(&self, at: usize, glyph: u16) -> Option<usize> {
        let count = self.short(at + 2)? as usize;
        let (mut low, mut high) = (0, count);
        let ranges = self.short(at)? == 2;
        while low < high {
            let middle = (low + high) / 2;
            let entry = at + 4 + middle * if ranges { 6 } else { 2 };
            let first = self.short(entry)?;
            let last = if ranges {
                self.short(entry + 2)?
            } else {
                first
            };
            match glyph {
                _ if glyph < first => high = middle,
                _ if glyph > last => low = middle + 1,
                _ if ranges => return Some((self.short(entry + 4)? + glyph - first) as usize),
                _ => return Some(middle),
            }
        }
        None
    }

    fn class(&self, at: usize, glyph: u16) -> Option<usize> {
        if self.short(at)? == 1 {
            let i = glyph.checked_sub(self.short(at + 2)?);
            let i = i.filter(|i| self.short(at + 4).is_some_and(|c| *i < c));
            return Some(match i {
                Some(i) => self.short(at + 6 + i as usize * 2)? as usize,
                None => 0,
            });
        }
        let (mut low, mut high) = (0, self.short(at + 2)? as usize);
        while low < high {
            let middle = (low + high) / 2;
            let entry = at + 4 + middle * 6;
            match glyph {
                _ if glyph < self.short(entry)? => high = middle,
                _ if glyph > self.short(entry + 2)? => low = middle + 1,
                _ => return Some(self.short(entry + 4)? as usize),
            }
        }
        Some(0)
    }

    /// What a table says of two glyphs, or nothing if it isn't about them.
    fn pair(&self, at: usize, a: u16, b: u16) -> Option<i16> {
        let first = self.covered(at + self.short(at + 2)? as usize, a)?;
        let (one, two) = (self.short(at + 4)?, self.short(at + 6)?);
        // Only how far the first moves on matters.
        if one & 4 == 0 {
            return None;
        }
        let ahead = (one & 3).count_ones() as usize * 2;
        let size = (one.count_ones() + two.count_ones()) as usize * 2;
        let value = |at: usize| Some(self.short(at + ahead)? as i16);
        if self.short(at)? == 1 {
            let set = at + self.short(at + 10 + first * 2)? as usize;
            let (mut low, mut high) = (0, self.short(set)? as usize);
            while low < high {
                let middle = (low + high) / 2;
                let entry = set + 2 + middle * (2 + size);
                match self.short(entry)?.cmp(&b) {
                    std::cmp::Ordering::Less => low = middle + 1,
                    std::cmp::Ordering::Greater => high = middle,
                    std::cmp::Ordering::Equal => return value(entry + 2),
                }
            }
            return None;
        }
        let a = self.class(at + self.short(at + 8)? as usize, a)?;
        let b = self.class(at + self.short(at + 10)? as usize, b)?;
        let columns = self.short(at + 14)? as usize;
        value(at + 16 + (a * columns + b) * size)
    }

    // ---- a font with less in it

    fn outline(&self, glyph: u16) -> Option<&[u8]> {
        let loca = self.at(b"loca")?;
        let place = |i: usize| {
            Some(match self.long {
                true => long(&self.data, loca + i * 4)? as usize,
                false => self.short(loca + i * 2)? as usize * 2,
            })
        };
        let (from, to) = (place(glyph as usize)?, place(glyph as usize + 1)?);
        self.table(b"glyf")?.get(from..to)
    }

    /// The lines around a glyph, for a size of 1 with up being less.
    pub fn drawn(&self, glyph: u16) -> Vec<Step> {
        let mut out = Vec::new();
        self.draw(glyph, [1., 0., 0., 1., 0., 0.], 0, &mut out);
        out
    }

    fn draw(&self, glyph: u16, m: [f32; 6], depth: u8, out: &mut Vec<Step>) -> Option<()> {
        let data = self.outline(glyph).filter(|o| o.len() > 10 && depth < 6)?;
        let get = |at| Some(short(data, at)? as i16);
        let ends = get(0)?;
        let mut at = 10;
        if ends < 0 {
            loop {
                let (flags, part) = (short(data, at)?, short(data, at + 2)?);
                at += 4;
                let (dx, dy) = match flags & 1 != 0 {
                    true => (get(at)? as f32, get(at + 2)? as f32),
                    false => (*data.get(at)? as i8 as f32, *data.get(at + 1)? as i8 as f32),
                };
                at += if flags & 1 != 0 { 4 } else { 2 };
                let mut own = [1., 0., 0., 1.];
                let mut next = || {
                    at += 2;
                    Some(get(at - 2)? as f32 / 16384.)
                };
                if flags & 8 != 0 {
                    let scale = next()?;
                    own = [scale, 0., 0., scale];
                } else if flags & 0x40 != 0 {
                    own = [next()?, 0., 0., next()?];
                } else if flags & 0x80 != 0 {
                    own = [next()?, next()?, next()?, next()?];
                }
                let [a, b, c, d] = own;
                let all = [
                    a * m[0] + b * m[2],
                    a * m[1] + b * m[3],
                    c * m[0] + d * m[2],
                    c * m[1] + d * m[3],
                    dx * m[0] + dy * m[2] + m[4],
                    dx * m[1] + dy * m[3] + m[5],
                ];
                self.draw(part, all, depth + 1, out);
                if flags & 0x20 == 0 {
                    return Some(());
                }
            }
        }
        let ends: Vec<usize> = (0..ends as usize)
            .map(|i| Some(short(data, 10 + i * 2)? as usize))
            .collect::<Option<_>>()?;
        at += ends.len() * 2;
        at += 2 + short(data, at)? as usize;
        let count = ends.last()? + 1;
        let mut flags = Vec::with_capacity(count);
        while flags.len() < count {
            let flag = *data.get(at)?;
            at += 1;
            flags.push(flag);
            if flag & 8 != 0 {
                let times = *data.get(at)?;
                at += 1;
                flags.extend((0..times).map(|_| flag));
            }
        }
        let mut side = |small: u8, same: u8| {
            let mut value = 0i32;
            let each = flags[..count].iter().map(|flag| {
                if flag & small != 0 {
                    let by = *data.get(at)? as i32;
                    at += 1;
                    value += if flag & same != 0 { by } else { -by };
                } else if flag & same == 0 {
                    value += get(at)? as i32;
                    at += 2;
                }
                Some(value as f32)
            });
            each.collect::<Option<Vec<f32>>>()
        };
        let (xs, ys) = (side(2, 16)?, side(4, 32)?);
        let spot = |i: usize| Spot {
            x: (xs[i] * m[0] + ys[i] * m[2] + m[4]) / self.units,
            y: -(xs[i] * m[1] + ys[i] * m[3] + m[5]) / self.units,
        };
        let mut from = 0;
        for end in ends {
            let ring = end.checked_sub(from)? + 1;
            let on = |i: usize| flags[from + i % ring] & 1 != 0;
            let point = |i: usize| spot(from + i % ring);
            let middle = |a: Spot, b: Spot| Spot {
                x: (a.x + b.x) / 2.,
                y: (a.y + b.y) / 2.,
            };
            let start = (0..ring).find(|i| on(*i));
            let first = start.map_or_else(|| middle(point(0), point(ring - 1)), point);
            let begin = start.map_or(0, |s| s + 1);
            out.push(Step::Move(first));
            let (mut here, mut bend) = (first, None);
            let mut go = |to: Spot, bend: &mut Option<Spot>| {
                out.push(match bend.take() {
                    Some(c) => {
                        let near = |a: Spot| Spot {
                            x: a.x + (c.x - a.x) * 2. / 3.,
                            y: a.y + (c.y - a.y) * 2. / 3.,
                        };
                        Step::Curve(near(here), near(to), to)
                    }
                    None => Step::Line(to),
                });
                here = to;
            };
            for i in begin..begin + ring - start.is_some() as usize {
                match (on(i), bend) {
                    (true, _) => go(point(i), &mut bend),
                    (false, None) => bend = Some(point(i)),
                    (false, Some(before)) => {
                        go(middle(before, point(i)), &mut bend);
                        bend = Some(point(i));
                    }
                }
            }
            if bend.is_some() {
                go(first, &mut bend);
            }
            out.push(Step::Close);
            from = end + 1;
        }
        Some(())
    }

    /// These glyphs, and those that they are made of.
    fn whole(&self, glyphs: &BTreeSet<u16>) -> BTreeSet<u16> {
        let mut all = BTreeSet::from([0]);
        let mut left: Vec<u16> = glyphs.iter().copied().collect();
        while let Some(glyph) = left.pop() {
            if glyph >= self.count || !all.insert(glyph) {
                continue;
            }
            let Some(outline) = self.outline(glyph).filter(|o| o.len() > 10) else {
                continue;
            };
            if (outline[0] as i8) >= 0 {
                continue;
            }
            let mut at = 10;
            while let (Some(flags), Some(part)) = (short(outline, at), short(outline, at + 2)) {
                left.push(part);
                at += if flags & 1 != 0 { 8 } else { 6 };
                at += match flags {
                    _ if flags & 8 != 0 => 2,
                    _ if flags & 0x40 != 0 => 4,
                    _ if flags & 0x80 != 0 => 8,
                    _ => 0,
                };
                if flags & 0x20 == 0 {
                    break;
                }
            }
        }
        all
    }

    /// The font with only these glyphs, under the numbers they have. `letters` puts in
    /// what a browser needs besides.
    pub fn less(&self, glyphs: &BTreeSet<u16>, letters: Option<&BTreeSet<char>>) -> Vec<u8> {
        if self.cff {
            return self.less_cff(glyphs).unwrap_or_default();
        }
        let all = self.whole(glyphs);
        let count = all.last().map_or(1, |g| g + 1);
        let (mut glyf, mut loca) = (Vec::new(), Vec::new());
        for glyph in 0..count {
            loca.extend((glyf.len() as u32).to_be_bytes());
            if let Some(outline) = self.outline(glyph).filter(|_| all.contains(&glyph)) {
                glyf.extend(outline);
                glyf.resize(glyf.len().next_multiple_of(4), 0);
            }
        }
        loca.extend((glyf.len() as u32).to_be_bytes());
        let mut hmtx = Vec::new();
        for glyph in 0..count {
            let width = match all.contains(&glyph) {
                true => (self.advance(glyph) * self.units).round() as u16,
                false => 0,
            };
            let at = self.at(b"hmtx").unwrap_or(0);
            let bearing = match glyph < self.widths {
                true => at + glyph as usize * 4 + 2,
                false => at + self.widths as usize * 4 + (glyph - self.widths) as usize * 2,
            };
            hmtx.extend(width.to_be_bytes());
            hmtx.extend(self.short(bearing).unwrap_or(0).to_be_bytes());
        }
        let copy = |name: &[u8; 4]| self.table(name).unwrap_or(&[]).to_vec();
        let (mut head, mut hhea, mut maxp) = (copy(b"head"), copy(b"hhea"), copy(b"maxp"));
        head[8..12].fill(0);
        head[50..52].copy_from_slice(&1u16.to_be_bytes());
        hhea[34..36].copy_from_slice(&count.to_be_bytes());
        maxp[4..6].copy_from_slice(&count.to_be_bytes());
        let mut tables = BTreeMap::from([
            (*b"glyf", glyf),
            (*b"head", head),
            (*b"hhea", hhea),
            (*b"hmtx", hmtx),
            (*b"loca", loca),
            (*b"maxp", maxp),
        ]);
        for name in [b"cvt ", b"fpgm", b"prep"] {
            if self.at(name).is_some() {
                tables.insert(*name, copy(name));
            }
        }
        if let Some(letters) = letters {
            tables.insert(*b"cmap", self.less_cmap(letters));
            tables.insert(*b"OS/2", copy(b"OS/2"));
            tables.insert(*b"name", copy(b"name"));
            let mut post = copy(b"post");
            post.truncate(32);
            post[..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());
            tables.insert(*b"post", post);
        }
        sfnt(&tables)
    }

    fn less_cmap(&self, letters: &BTreeSet<char>) -> Vec<u8> {
        let mut groups: Vec<(u32, u32, u32)> = Vec::new();
        for c in letters.iter().filter(|c| self.has(**c)) {
            let (c, glyph) = (*c as u32, self.glyph(*c) as u32);
            match groups.last_mut() {
                Some(g) if g.1 + 1 == c && g.2 + c - g.0 == glyph => g.1 = c,
                _ => groups.push((c, c, glyph)),
            }
        }
        let mut out = Vec::new();
        [0u16, 1, 3, 10]
            .iter()
            .for_each(|n| out.extend(n.to_be_bytes()));
        out.extend(12u32.to_be_bytes());
        [12u16, 0].iter().for_each(|n| out.extend(n.to_be_bytes()));
        let count = groups.len() as u32;
        [16 + count * 12, 0, count]
            .iter()
            .for_each(|n| out.extend(n.to_be_bytes()));
        for (first, last, glyph) in groups {
            [first, last, glyph]
                .iter()
                .for_each(|n| out.extend(n.to_be_bytes()));
        }
        out
    }

    /// PostScript outlines keep their place, and those that aren't used are made of one
    /// letter over and over, which takes next to no room once it is packed.
    fn less_cff(&self, glyphs: &BTreeSet<u16>) -> Option<Vec<u8>> {
        let mut table = self.table(b"CFF ")?.to_vec();
        let outlines = cff_top(&table)?.outlines;
        let (places, _) = cff_list(&table, outlines)?;
        for (i, place) in places.windows(2).enumerate() {
            if i > 0 && !glyphs.contains(&(i as u16)) {
                table.get_mut(place[0]..place[1])?.fill(14);
            }
        }
        Some(table)
    }

    /// The numbers that glyphs go by in a PDF, for the fonts where those are others.
    pub fn numbers(&self) -> Option<Vec<u16>> {
        let table = self.table(b"CFF ")?;
        let at = cff_top(table)?.charset?;
        let kind = *table.get(at)?;
        let (mut out, mut at) = (vec![0], at + 1);
        while out.len() < self.count as usize {
            let first = short(table, at)?;
            let more = match kind {
                0 => 0,
                1 => *table.get(at + 2)? as u16,
                _ => short(table, at + 2)?,
            };
            at += 2 + kind.min(2) as usize;
            out.extend((0..=more).map(|i| first.wrapping_add(i)));
        }
        Some(out)
    }

    /// The name in its name table with this number, such as 1 for its family.
    pub fn name(&self, which: u16) -> Option<String> {
        names(self.table(b"name")?)
            .into_iter()
            .find(|n| n.0 == which)
            .map(|n| n.1)
    }
}

/// What is needed of the first part of PostScript outlines.
struct Top {
    outlines: usize,
    /// Where the numbers of the glyphs are, for a font that has them.
    charset: Option<usize>,
}

/// Where the things in a list begin and the last ends, and the place after it.
fn cff_list(table: &[u8], at: usize) -> Option<(Vec<usize>, usize)> {
    let count = short(table, at)? as usize;
    if count == 0 {
        return Some((Vec::new(), at + 2));
    }
    let size = *table.get(at + 2)? as usize;
    let base = at + 3 + (count + 1) * size - 1;
    let places = (0..=count).map(|i| {
        let from = at + 3 + i * size;
        let bytes = table.get(from..from + size)?;
        Some(base + bytes.iter().fold(0, |n, b| n << 8 | *b as usize))
    });
    let places = places.collect::<Option<Vec<_>>>()?;
    let end = *places.last()?;
    Some((places, end))
}

fn cff_top(table: &[u8]) -> Option<Top> {
    let (_, names) = cff_list(table, *table.get(2)? as usize)?;
    let (tops, _) = cff_list(table, names)?;
    let (mut at, end) = (*tops.first()?, *tops.get(1)?);
    let (mut number, mut outlines, mut charset, mut numbered) = (0i64, None, None, false);
    while at < end {
        let b = *table.get(at)? as i64;
        let next = |i: usize| table.get(at + i).map(|b| *b as i64);
        at += match b {
            12 => {
                numbered |= next(1)? == 30;
                2
            }
            15 => {
                charset = Some(number as usize);
                1
            }
            17 => {
                outlines = Some(number as usize);
                1
            }
            0..=21 => 1,
            28 => {
                number = next(1)? << 8 | next(2)?;
                3
            }
            29 => {
                number = next(1)? << 24 | next(2)? << 16 | next(3)? << 8 | next(4)?;
                5
            }
            30 => {
                let ends = |b: &u8| b & 15 == 15 || b >> 4 == 15;
                2 + table.get(at + 1..)?.iter().position(ends)?
            }
            32..=246 => {
                number = b - 139;
                1
            }
            247..=250 => {
                number = (b - 247) * 256 + next(1)? + 108;
                2
            }
            _ => {
                number = -(b - 251) * 256 - next(1)? - 108;
                2
            }
        };
    }
    Some(Top {
        outlines: outlines?,
        charset: charset.filter(|_| numbered),
    })
}

/// The names in a name table: which each is, and itself.
pub fn names(table: &[u8]) -> Vec<(u16, String)> {
    let mut out = Vec::new();
    let read = |out: &mut Vec<(u16, String)>| {
        let base = short(table, 4)? as usize;
        for i in 0..short(table, 2)? as usize {
            let entry = 6 + i * 12;
            let (system, which) = (short(table, entry)?, short(table, entry + 6)?);
            let (len, at) = (
                short(table, entry + 8)? as usize,
                short(table, entry + 10)? as usize,
            );
            let bytes = table.get(base + at..base + at + len)?;
            let name = match system {
                1 => bytes.iter().map(|b| *b as char).collect(),
                _ => {
                    let units = bytes
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|b| u16::from_be_bytes(*b));
                    String::from_utf16_lossy(&units.collect::<Vec<_>>())
                }
            };
            out.push((which, name));
        }
        Some(())
    };
    read(&mut out);
    out
}

/// Where the list of letters is that has the most of them.
fn best_cmap(data: &[u8], cmap: usize) -> Option<usize> {
    let mut best = (0, 0);
    for i in 0..short(data, cmap + 2)? as usize {
        let entry = cmap + 4 + i * 8;
        let (system, kind) = (short(data, entry)?, short(data, entry + 2)?);
        let from = cmap + long(data, entry + 4)? as usize;
        let good = match (system, kind, short(data, from)?) {
            (3, 10, 12) | (0, 4 | 6, 12) => 3,
            (3, 1, 4) => 2,
            (0, _, 4) => 1,
            _ => 0,
        };
        if good > best.0 {
            best = (good, from);
        }
    }
    Some(best.1).filter(|b| *b > 0)
}

fn short(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn long(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn sum(data: &[u8]) -> u32 {
    let four = |c: &[u8]| {
        let mut all = [0; 4];
        all[..c.len()].copy_from_slice(c);
        u32::from_be_bytes(all)
    };
    data.chunks(4).fold(0, |n: u32, c| n.wrapping_add(four(c)))
}

fn sfnt(tables: &BTreeMap<[u8; 4], Vec<u8>>) -> Vec<u8> {
    let count = tables.len() as u16;
    let power = count.ilog2() as u16;
    let mut out = vec![0, 1, 0, 0];
    let near = 16u16 << power;
    [count, near, power, count * 16 - near]
        .iter()
        .for_each(|n| out.extend(n.to_be_bytes()));
    let mut at = 12 + tables.len() * 16;
    for (name, table) in tables {
        out.extend(name);
        [sum(table), at as u32, table.len() as u32]
            .iter()
            .for_each(|n| out.extend(n.to_be_bytes()));
        at += table.len().next_multiple_of(4);
    }
    let mut head = 0;
    for (name, table) in tables {
        if name == b"head" {
            head = out.len();
        }
        out.extend(table);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    let whole = 0xB1B0_AFBAu32.wrapping_sub(sum(&out));
    out[head + 8..head + 12].copy_from_slice(&whole.to_be_bytes());
    out
}

/// A font as web pages take it in, packed.
pub fn woff(font: &[u8]) -> Vec<u8> {
    let count = short(font, 4).unwrap_or(0) as usize;
    let (mut list, mut parts) = (Vec::new(), Vec::new());
    let start = 44 + count * 20;
    let mut whole = 12 + count * 16;
    for i in 0..count {
        let entry = 12 + i * 16;
        let number = |at| long(font, entry + at).unwrap_or(0);
        let (from, len) = (number(8) as usize, number(12) as usize);
        let table = &font[from..from + len];
        let small = flate::zlib(table);
        let held = if small.len() < len { &small[..] } else { table };
        list.extend(&font[entry..entry + 4]);
        for n in [
            (start + parts.len()) as u32,
            held.len() as u32,
            len as u32,
            number(4),
        ] {
            list.extend(n.to_be_bytes());
        }
        parts.extend(held);
        parts.resize(parts.len().next_multiple_of(4), 0);
        whole += len.next_multiple_of(4);
    }
    let mut out = b"wOFF\0\x01\0\0".to_vec();
    out.extend(((start + parts.len()) as u32).to_be_bytes());
    out.extend((count as u16).to_be_bytes());
    out.extend([0; 2]);
    out.extend((whole as u32).to_be_bytes());
    out.extend([0, 1, 0, 0]);
    out.extend([0; 20]);
    out.extend(list);
    out.extend(parts);
    out
}

/// The fonts in the program, by family, weight, and whether they lean.
pub const OWN: &[(&str, u16, bool, &[u8])] = &[
    (
        "Inter",
        400,
        false,
        include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    ),
    (
        "Inter",
        400,
        true,
        include_bytes!("../assets/fonts/Inter-Italic.ttf"),
    ),
    (
        "Inter",
        600,
        false,
        include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    ),
    (
        "Inter",
        600,
        true,
        include_bytes!("../assets/fonts/Inter-SemiBoldItalic.ttf"),
    ),
    (
        "JetBrains Mono",
        400,
        false,
        include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    ),
    (
        "JetBrains Mono",
        400,
        true,
        include_bytes!("../assets/fonts/JetBrainsMono-Italic.ttf"),
    ),
    (
        "JetBrains Mono",
        700,
        false,
        include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf"),
    ),
    (
        "JetBrains Mono",
        700,
        true,
        include_bytes!("../assets/fonts/JetBrainsMono-BoldItalic.ttf"),
    ),
];

pub fn own(at: usize) -> Face {
    Face::new(Cow::Borrowed(OWN[at].3), 0).expect("the fonts in the program are sound")
}

/// A font of the system, as far as its file's first part tells.
#[derive(Debug)]
pub struct Known {
    path: std::path::PathBuf,
    index: usize,
    /// In small letters.
    family: String,
    weight: u16,
    leans: bool,
}

/// Every font of the system that has outlines.
pub fn system() -> Vec<Known> {
    let named = |name: &str| std::env::var_os(name).map(std::path::PathBuf::from);
    let home = std::env::home_dir().unwrap_or_default();
    let folders = match cfg!(windows) {
        true => vec![
            named("WINDIR")
                .unwrap_or_else(|| "C:\\Windows".into())
                .join("Fonts"),
            named("LOCALAPPDATA")
                .unwrap_or_default()
                .join("Microsoft\\Windows\\Fonts"),
        ],
        false => vec![
            "/usr/share/fonts".into(),
            "/usr/local/share/fonts".into(),
            home.join(".local/share/fonts"),
            home.join(".fonts"),
        ],
    };
    fn walk(folder: &std::path::Path, depth: u8, out: &mut Vec<Known>) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let ending = path.extension().map(|e| e.to_string_lossy().to_lowercase());
            match ending.as_deref() {
                Some("ttf" | "otf" | "ttc" | "otc") => {
                    let count = Part::open(&path).map_or(0, |p| p.count);
                    out.extend((0..count).filter_map(|i| known(&path, i)));
                }
                _ if depth < 6 && path.is_dir() => walk(&path, depth + 1, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    folders.iter().for_each(|f| walk(f, 0, &mut out));
    out
}

/// A font's file of which only some tables are read.
struct Part {
    file: std::fs::File,
    count: usize,
    starts: Vec<u32>,
}

impl Part {
    fn open(path: &std::path::Path) -> Option<Part> {
        let mut part = Part {
            file: std::fs::File::open(path).ok()?,
            count: 1,
            starts: vec![0],
        };
        let head = part.bytes(0, 12)?;
        if head.starts_with(b"ttcf") {
            part.count = (long(&head, 8)? as usize).min(64);
            let starts = part.bytes(12, part.count * 4)?;
            part.starts = (0..part.count)
                .filter_map(|i| long(&starts, i * 4))
                .collect();
        }
        Some(part)
    }

    fn bytes(&mut self, at: u64, len: usize) -> Option<Vec<u8>> {
        use std::io::{Read, Seek, SeekFrom};
        self.file.seek(SeekFrom::Start(at)).ok()?;
        let mut out = vec![0; len.min(8 << 20)];
        self.file.read_exact(&mut out).ok()?;
        Some(out)
    }

    /// Where a table is, and how long.
    fn find(&mut self, index: usize, name: &[u8; 4]) -> Option<(u64, usize)> {
        let start = *self.starts.get(index)? as u64;
        let count = short(&self.bytes(start + 4, 2)?, 0)? as usize;
        let list = self.bytes(start + 12, count * 16)?;
        let entry = list.chunks(16).find(|e| e.starts_with(name))?;
        Some((long(entry, 8)? as u64, long(entry, 12)? as usize))
    }

    fn table(&mut self, index: usize, name: &[u8; 4]) -> Option<Vec<u8>> {
        let (at, len) = self.find(index, name)?;
        self.bytes(at, len)
    }
}

fn known(path: &std::path::Path, index: usize) -> Option<Known> {
    let mut part = Part::open(path)?;
    // Without outlines that a PDF can have, it is of no use here.
    part.find(index, b"glyf")
        .or_else(|| part.find(index, b"CFF "))?;
    let names = names(&part.table(index, b"name")?);
    let name = |which| {
        names
            .iter()
            .find(|n| n.0 == which)
            .map(|n| n.1.to_lowercase())
    };
    let about = part.table(index, b"OS/2")?;
    Some(Known {
        path: path.to_owned(),
        index,
        family: name(16).or_else(|| name(1))?,
        weight: short(&about, 4)?,
        leans: short(&about, 62)? & 1 != 0,
    })
}

impl Known {
    pub fn load(&self) -> Option<Face> {
        Face::new(std::fs::read(&self.path).ok()?.into(), self.index)
    }

    /// Whether it has a letter, from its list of them alone.
    fn has(&self, c: char) -> bool {
        let look = || {
            let table = Part::open(&self.path)?.table(self.index, b"cmap")?;
            let face = Face {
                units: 1.,
                count: 0,
                widths: 1,
                cmap: best_cmap(&table, 0)?,
                long: false,
                ascent: 0.,
                descent: 0.,
                cff: false,
                pairs: Vec::new(),
                near: RefCell::default(),
                known: RefCell::default(),
                tables: HashMap::new(),
                data: table.into(),
            };
            face.look_up(c as u32).filter(|g| *g > 0)
        };
        look().is_some()
    }
}

/// The font of a family that is nearest to a weight.
pub fn nearest<'a>(all: &'a [Known], family: &str, weight: u16, leans: bool) -> Option<&'a Known> {
    let family = family.to_lowercase();
    let own = all.iter().filter(|k| k.family == family);
    own.min_by_key(|k| (k.leans != leans, k.weight.abs_diff(weight)))
}

/// A font that has a letter which the page's own fonts don't.
pub fn for_letter(all: &[Known], c: char, bold: bool) -> Option<&Known> {
    // The ones that look like the page's come first.
    const LIKED: &[&str] = &[
        "segoe ui",
        "noto sans",
        "microsoft yahei",
        "noto sans cjk sc",
        "yu gothic",
        "malgun gothic",
        "segoe ui symbol",
        "dejavu sans",
        "noto sans symbols",
    ];
    let place = |k: &Known| {
        let liked = LIKED.iter().position(|l| *l == k.family);
        let close = LIKED.iter().position(|l| k.family.starts_with(l));
        let plain = !k.family.contains("mono") && !k.family.contains("serif");
        let weight = if bold { 700 } else { 400 };
        let place = liked
            .or(close.map(|c| c + 20))
            .unwrap_or(if plain { 50 } else { 60 });
        (place, k.leans, k.weight.abs_diff(weight))
    };
    let mut all: Vec<&Known> = all.iter().filter(|k| !k.family.contains("emoji")).collect();
    all.sort_by_key(|k| place(k));
    all.into_iter().find(|k| k.has(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_and_fewer_of_them() {
        let inter = own(0);
        assert!(
            (inter.wide("Hello", 1000.) - 2378.).abs() < 60.,
            "{}",
            inter.wide("Hello", 1000.)
        );
        let (av, a, v) = (
            inter.wide("AV", 1.),
            inter.wide("A", 1.),
            inter.wide("V", 1.),
        );
        assert!(av < a + v - 0.01);
        assert_eq!(own(4).wide("iiWW", 10.), 24.);
        assert!(!inter.has('漢') && inter.has('ж'));
        assert_eq!(inter.name(1).as_deref(), Some("Inter"));

        let letters: BTreeSet<char> = "Åbc é".chars().collect();
        let glyphs = letters.iter().map(|c| inter.glyph(*c)).collect();
        let small = inter.less(&glyphs, Some(&letters));
        if let Ok(path) = std::env::var("ANNIE_FONT") {
            std::fs::write(format!("{path}.ttf"), &small).unwrap();
            std::fs::write(format!("{path}.woff"), woff(&small)).unwrap();
        }
        assert!(woff(&small).len() < 20_000, "{}", woff(&small).len());
        let small = Face::new(small.into(), 0).unwrap();
        assert_eq!(small.glyph('é'), inter.glyph('é'));
        assert!(small.has('b') && !small.has('d'));
        assert_eq!(
            small.advance(small.glyph('Å')),
            inter.advance(inter.glyph('Å'))
        );
        assert_eq!(
            small.outline(small.glyph('c')),
            inter.outline(inter.glyph('c'))
        );
    }
}
