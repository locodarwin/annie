//! Front matter as a form: a row for each field, its name and what it says.

use super::*;
use crate::lang::say;

/// A line of front matter that names a field.
pub struct Field {
    pub name: Range<usize>,
    pub value: Range<usize>,
}

impl Field {
    /// Places are from the line's start.
    pub fn of(line: &str) -> Option<Field> {
        let end = line.trim_end().len();
        let colon = line.match_indices(':').map(|(i, _)| i);
        let colon = colon.into_iter().find(|i| {
            let rest = &line[i + 1..];
            rest.is_empty() || rest.starts_with([' ', '\t', '\r'])
        })?;
        let name = &line[..colon];
        let starts = name.starts_with(|c: char| c.is_alphanumeric() || "_\"'".contains(c));
        if !starts || name.ends_with(' ') {
            return None;
        }
        let rest = &line[colon + 1..end.max(colon + 1)];
        let from = colon + 1 + rest.len() - rest.trim_start().len();
        Some(Field {
            name: 0..colon,
            value: from..end.max(from),
        })
    }
}

/// What is in `[a, "b"]`, by place, if it is a plain list.
fn listed(text: &str, src: Range<usize>) -> Option<Vec<Range<usize>>> {
    let inside = text[src.clone()].strip_prefix('[')?.strip_suffix(']')?;
    if inside.contains(['[', '{']) || inside.trim().is_empty() {
        return None;
    }
    let mut at = src.start + 1;
    let parts = inside.split(',').map(|part| {
        let from = at + part.len() - part.trim_start().len();
        at += part.len() + 1;
        unquoted(text, from..from + part.trim().len())
    });
    Some(parts.collect())
}

fn unquoted(text: &str, src: Range<usize>) -> Range<usize> {
    let value = &text[src.clone()];
    let quoted = |q: char| value.len() > 1 && value.starts_with(q) && value.ends_with(q);
    match quoted('"') || quoted('\'') {
        true => src.start + 1..src.end - 1,
        false => src,
    }
}

const ROW: f32 = 31.;
const NAMES: f32 = 150.;

impl Layout<'_> {
    pub(super) fn field(&mut self, src: Range<usize>, x: Pixels, y: Pixels) -> Pixels {
        let set = self.set;
        let (row, tall) = (px(ROW), px(ROW - 5.));
        let line = &set.text[src.clone()];
        let quiet = {
            let mut look = set.look(theme::prose(), px(13.5), set.theme.muted);
            look.font.weight = FontWeight::MEDIUM;
            look
        };
        let look = set.look(theme::prose(), px(14.5), set.theme.text);
        let put = |this: &mut Self, range: Range<usize>, look: &Look, x: Pixels| {
            let mut spans = Vec::new();
            this.plain(range.clone(), look, &mut spans);
            let width = Some(set.column - x - px(10.));
            this.part(&spans, range, look, tall, width, point(x, y))
        };
        let at = |r: &Range<usize>| src.start + r.start..src.start + r.end;
        let left = x + px(NAMES);
        let Some(field) = Field::of(line) else {
            // More of the field above, or one that is only begun.
            let more = line.starts_with([' ', '\t', '-', '#']);
            let x = if more { left + px(10.) } else { x };
            let height = put(self, src.clone(), if more { &look } else { &quiet }, x);
            if line.trim().is_empty() && self.open.is_some() {
                let faint = set.look(theme::prose(), px(13.5), set.theme.muted.opacity(0.6));
                self.label("name: value", &faint, tall, x + px(4.), false, y);
            }
            return height + px(5.);
        };
        put(self, at(&field.name), &quiet, x);
        let value = at(&field.value);
        let said = &set.text[value.clone()];
        let open = self.open.is_some();
        if let ("true" | "false", false) = (said, open) {
            let ticked = said == "true";
            let wide = px(17.);
            let area = Bounds::new(point(left, y + (tall - wide) / 2.), size(wide, wide));
            self.check(area, ticked);
            let src = value.start - self.start..value.end - self.start;
            let hot = Hot::Flip { src, on: ticked };
            self.laid.hot.push((area.dilate(px(5.)), hot));
            return row;
        }
        let parts = listed(set.text, value.clone()).filter(|_| !open);
        let mut height = tall;
        if let Some(parts) = parts {
            let (mut at, small) = (left, px(ROW - 9.));
            for part in parts {
                let mut spans = Vec::new();
                self.plain(part.clone(), &look, &mut spans);
                let text = TextLayout::new(&spans, part, &look, small, None, set.window);
                let wide = text.width + px(18.);
                if at + wide > set.column && at > left {
                    (at, height) = (left, height + small + px(5.));
                }
                let top = y + height - tall + px(2.);
                let area = Bounds::new(point(at, top), size(wide, small));
                self.quad(
                    area,
                    set.theme.accent.opacity(0.13),
                    Corners::all(small / 2.),
                );
                self.laid.parts.push(Part {
                    at: point(at + px(9.), top),
                    text,
                    own: true,
                    clip: None,
                });
                at += wide + px(6.);
            }
        } else {
            let shown = if open {
                value
            } else {
                unquoted(set.text, value)
            };
            height = put(self, shown, &look, left + px(10.)).max(tall);
            let quad = Quad {
                area: Bounds::new(point(left, y), size(set.column - left, height)),
                color: set.theme.text.opacity(0.04),
                corners: Corners::all(px(6.)),
                border: open.then(|| set.theme.accent.opacity(0.55)),
            };
            // What it says may only begin in the next line.
            let next = set.text[src.end..].trim_start_matches(['\r', '\n']);
            if open
                || !field.value.is_empty()
                || !next.starts_with([' ', '\t', '-'])
                || next.starts_with("---")
            {
                self.laid.quads.push(quad);
            }
        }
        height + row - tall
    }

    /// The line that ends front matter, where more can be put in.
    pub(super) fn add_field(&mut self, src: Range<usize>, x: Pixels, y: Pixels) -> Pixels {
        let set = self.set;
        let tall = px(ROW);
        if set.reading {
            return px(12.);
        }
        let look = set.look(theme::prose(), px(13.), set.theme.accent);
        self.label(say!("+  Add a field"), &look, tall, x, false, y);
        self.laid.blind = true;
        self.stand_in(src, x, y, px(1.));
        let area = Bounds::new(point(x, y), size(px(110.), tall));
        self.laid.hot.push((area, Hot::AddField));
        tall + px(6.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_have_names_and_values() {
        let of = |line: &'static str| Field::of(line).map(|f| (&line[f.name], &line[f.value]));
        assert_eq!(of("title: A: b  "), Some(("title", "A: b")));
        assert_eq!(of("url:x: y"), Some(("url:x", "y")));
        assert_eq!(of("tags:"), Some(("tags", "")));
        assert_eq!(of("tags: "), Some(("tags", "")));
        assert_eq!(of("- a: b"), None);
        assert_eq!(of("  a: b"), None);
        assert_eq!(of("# a: b"), None);
        assert_eq!(of("tit"), None);
        let text = "[a, \"b c\" ,d]";
        let all = listed(text, 0..text.len()).unwrap().into_iter();
        assert_eq!(all.map(|r| &text[r]).collect::<Vec<_>>(), ["a", "b c", "d"]);
    }
}
