//! Drawing another document in this one.

use super::*;
use crate::embed::Embed;
use crate::lang::say;

/// More than this isn't drawn in place.
const MOST: usize = 600;

impl Layout<'_> {
    /// Draws what is embedded, if it was read already, and gives its height.
    pub(super) fn embed(&mut self, target: &str, x: Pixels, y: Pixels) -> Option<Pixels> {
        let set = self.set;
        let Some(embed) = set.embeds.get(target) else {
            // In another one, everything there is was read with it.
            if set.folder.is_none() {
                set.pictures.want(target);
            }
            return None;
        };
        let theme = set.theme;
        let (beside, over) = (px(18.), px(12.));
        let quads = self.laid.quads.len();
        let mut look = set.look(theme::prose(), px(12.5), theme.muted);
        look.font.weight = FontWeight::MEDIUM;
        let line = px(20.);
        self.label(&embed.name, &look, line, x + beside, false, y + over);
        if let Some(name) = self.laid.parts.last().filter(|_| embed.note.is_ok()) {
            let area = Bounds::new(name.at, size(name.text.width, line));
            self.laid.hot.push((area, Hot::Link(embed.link.clone())));
        }
        let top = y + over + line + px(6.);
        let bottom = match &embed.note {
            Ok(_) => self.embedded(embed, point(x + beside, top), set.column - x - beside * 2.),
            Err(why) => {
                self.label(why, &look, line, x + beside, false, top);
                top + line
            }
        };
        let tall = bottom + over - y;
        let quad = Quad {
            area: Bounds::new(point(x, y), size(set.column - x, tall)),
            color: theme.text.opacity(0.028),
            corners: Corners::all(px(8.)),
            border: Some(theme.text.opacity(0.1)),
        };
        self.laid.quads.insert(quads, quad);
        Some(tall)
    }

    /// Lays out the document at a place, and gives where it ends.
    fn embedded(&mut self, embed: &Embed, at: Point<Pixels>, column: Pixels) -> Pixels {
        let Ok(note) = &embed.note else { return at.y };
        let folder = note.path.parent().unwrap_or(Path::new(""));
        let set = Setting {
            text: &note.text,
            markdown: &note.markdown,
            column,
            wrap: true,
            open: None,
            notes: &note.notes,
            copied: None,
            reading: true,
            dragged: None,
            tones: None,
            embeds: &note.embeds,
            folder: Some(folder),
            ..*self.set
        };
        let region = note.region.clone();
        let all = items(
            &note.text,
            &note.markdown,
            region,
            Mode::Reading,
            false,
            column,
        );
        let nothing = |item: &Item| {
            let leaf = item.leaf.as_ref();
            leaf.is_none_or(|l| matches!(l.kind, LeafKind::Blank | LeafKind::Hidden))
        };
        let first = all.iter().position(|i| !nothing(i)).unwrap_or(all.len());
        let last = all
            .iter()
            .rposition(|i| !nothing(i))
            .map_or(first, |i| i + 1);
        let above = all
            .get(first)
            .and_then(|i| i.leaf.as_ref())
            .map_or(0., |l| l.above);
        let mut y = at.y - px(above);
        for item in &all[first..last.min(first + MOST)] {
            let laid = set.lay(item);
            let tall = laid.height;
            self.take_in(laid, point(at.x, y), embed, folder);
            y += tall;
        }
        if last > first + MOST {
            let look = self
                .set
                .look(theme::prose(), px(12.5), self.set.theme.accent);
            y += px(8.);
            self.label(say!("Open it to read on"), &look, px(20.), at.x, false, y);
            let area = Bounds::new(point(at.x, y), size(px(120.), px(20.)));
            self.laid.hot.push((area, Hot::Link(embed.link.clone())));
            y += px(20.);
        }
        y
    }

    /// Makes something laid out by itself a part of this.
    fn take_in(&mut self, laid: Laid, by: Point<Pixels>, embed: &Embed, folder: &Path) {
        let moved = |mut area: Bounds<Pixels>| {
            area.origin += by;
            area
        };
        for (src, url) in &laid.links {
            let Some(url) = from_here(url, embed, folder) else {
                continue;
            };
            let boxes = laid.boxes(src).into_iter();
            let hot = boxes.map(|area| (moved(area), Hot::Link(url.clone())));
            self.laid.hot.extend(hot);
        }
        let hot = laid
            .hot
            .into_iter()
            .filter(|(_, h)| matches!(h, Hot::Link(_)));
        self.laid
            .hot
            .extend(hot.map(|(area, hot)| (moved(area), hot)));
        let clip = laid.wide.map(|(area, _)| moved(area));
        self.laid
            .parts
            .extend(laid.parts.into_iter().map(|part| Part {
                at: part.at + by,
                text: part.text,
                clip: if part.own { clip } else { part.clip.map(moved) },
                own: false,
            }));
        self.laid
            .quads
            .extend(laid.quads.into_iter().map(|quad| Quad {
                area: moved(quad.area),
                ..quad
            }));
        let drawings = laid.drawings.into_iter().map(|d| d.moved(by));
        self.laid.drawings.extend(drawings);
        let icons = laid.icons.into_iter();
        let icons = icons.map(|(area, icon, color)| (moved(area), icon, color));
        self.laid.icons.extend(icons);
        self.laid
            .pictures
            .extend(laid.pictures.into_iter().map(|shown| Shown {
                area: moved(shown.area),
                // It is nowhere in this document's source.
                src: None,
                ..shown
            }));
    }
}

/// A link in an embedded document, as it is followed from outside it.
fn from_here(url: &str, embed: &Embed, folder: &Path) -> Option<String> {
    if url.starts_with("[^") {
        return None;
    }
    if url.contains("://") || url.starts_with("mailto:") {
        return Some(url.to_owned());
    }
    let (file, heading) = url.split_once('#').unwrap_or((url, ""));
    let path = match file.is_empty() {
        true => embed.link.split('#').next()?.to_owned(),
        false => {
            let path = folder.join(crate::file::from_link(file));
            crate::file::to_link(&path.to_string_lossy())
        }
    };
    Some(match heading.is_empty() {
        true => path,
        false => format!("{path}#{heading}"),
    })
}
