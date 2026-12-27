//! HTML in a document, drawn like the rest of the page. What could do more than show
//! something, or would fetch it, doesn't.

use super::*;
use crate::lang::say;
use crate::markup::{self, Element, Node, Tag};

/// How letters look in an element, if that is all it changes.
fn style(name: &str, look: &Look, theme: &Theme) -> Option<Look> {
    let mut inner = look.clone();
    let line = |color: Hsla| UnderlineStyle {
        thickness: HAIR,
        color: Some(color),
        wavy: false,
    };
    match name {
        "b" | "strong" => inner = inner.bold(),
        "i" | "em" | "cite" | "var" | "dfn" => inner.font.style = FontStyle::Italic,
        "u" | "ins" => inner.underline = Some(line(look.color)),
        "s" | "del" | "strike" => inner.strike = true,
        "small" => inner.size = look.size * 0.84,
        "mark" => inner.back = Some(theme.yellow.opacity(0.28)),
        "sup" | "sub" => {
            inner.size = look.size * 0.74;
            inner.raise = look.size * if name == "sup" { 0.34 } else { -0.14 };
        }
        "code" | "tt" | "samp" | "kbd" => {
            inner.font = theme::mono();
            inner.size = look.size * 0.88;
            inner.back = Some(theme.text.opacity(if name == "kbd" { 0.12 } else { 0.07 }));
        }
        "span" | "font" | "q" | "abbr" | "time" | "a" | "label" | "bdi" | "bdo" => {}
        _ => return None,
    }
    Some(inner)
}

/// A width in pixels, or in percent of what there is.
fn length(value: &str, whole: Pixels) -> Option<Pixels> {
    let value = value.trim();
    let digits = value.trim_end_matches(|c: char| !c.is_ascii_digit());
    let number: f32 = digits.parse().ok().filter(|n| *n > 0.)?;
    Some(match &value[digits.len()..] {
        "%" => whole * (number / 100.),
        "" | "px" => px(number),
        _ => return None,
    })
}

/// The width that a picture's tag asks for.
pub(super) fn width_of(get: &dyn Fn(&str) -> Option<String>, whole: Pixels) -> Option<Pixels> {
    if let Some(width) = get("width").and_then(|w| length(&w, whole)) {
        return Some(width);
    }
    let style = get("style")?;
    let width = style
        .split(';')
        .find_map(|s| s.trim().strip_prefix("width:"));
    length(width?, whole)
}

/// The words for a picture, without the width that some write after them.
pub(super) fn unsized_words(words: &str) -> &str {
    match words.rsplit_once('|') {
        Some((words, width)) if width.trim().parse::<u32>().is_ok() => words,
        _ => words,
    }
}

/// Elsewhere a picture's width comes after a bar.
pub(super) fn width_after(words: &str) -> Option<Pixels> {
    let width = words.rsplit_once('|')?.1.trim();
    width.parse::<f32>().ok().filter(|w| *w > 0.).map(px)
}

impl Layout<'_> {
    /// The tag that a piece of HTML in a line is.
    fn tag(&self, node: &Inline) -> Option<Tag> {
        let html = matches!(node.span, Mark::Html);
        html.then(|| Tag::read(&self.set.text[node.src.clone()]))?
    }

    /// Lays out what is between a tag and the one that closes it. Gives what comes after.
    pub(super) fn tagged(
        &mut self,
        nodes: &[Inline],
        look: &Look,
        out: &mut Vec<Span>,
    ) -> Option<usize> {
        let first = &nodes[0];
        let tag = self.tag(first).filter(|t| !t.closes && !t.alone)?;
        let mut inner = style(&tag.name, look, self.set.theme)?;
        let mut depth = 0;
        let end = nodes.iter().position(|n| {
            if let Some(other) = self.tag(n).filter(|t| t.name == tag.name && !t.alone) {
                depth += if other.closes { -1 } else { 1 };
            }
            depth == 0
        })?;
        let last = &nodes[end];
        let range = first.src.start..=last.src.end;
        let shown = self.open.is_some_and(|o| range.contains(&o));
        if let Some(url) = tag.get("href").filter(|_| tag.name == "a") {
            self.link_look(&mut inner);
            let src = first.src.start - self.start..last.src.end - self.start;
            self.laid.links.push((src, url.to_owned()));
        }
        let mark = self.mark(look);
        if shown {
            self.plain(first.src.clone(), &mark, out);
        }
        let boxed = inner.back.is_some() && look.back.is_none();
        if boxed {
            self.room(first.src.end, look, out);
        }
        self.inlines(&nodes[1..end], &inner, out);
        if boxed {
            self.room(last.src.start, look, out);
        }
        if shown {
            self.plain(last.src.clone(), &mark, out);
        }
        Some(end + 1)
    }

    pub(super) fn link_look(&self, look: &mut Look) {
        let accent = self.set.theme.accent;
        look.color = accent;
        look.underline = Some(UnderlineStyle {
            thickness: HAIR,
            color: Some(accent.opacity(0.4)),
            wavy: false,
        });
    }

    /// The picture that `<img>` in a line shows.
    pub(super) fn tag_picture(&self, node: &Inline, room: Pixels) -> Option<Shown> {
        let tag = self.tag(node).filter(|t| t.name == "img" && !t.closes)?;
        let width = width_of(&|name| tag.get(name).map(str::to_owned), room);
        self.shown(tag.get("src")?, width, node.src.clone())
    }

    /// The words that stand for a picture that can't be shown.
    pub(super) fn tag_words(&self, node: &Inline) -> Option<String> {
        let tag = self.tag(node).filter(|t| t.name == "img")?;
        let words = tag.get("alt").map(unsized_words).filter(|a| !a.is_empty());
        Some(words.or(tag.get("src"))?.to_owned())
    }

    /// A block of HTML. None if there is nothing in it to show.
    pub(super) fn html(
        &mut self,
        block: &Block,
        base: usize,
        x: Pixels,
        y: Pixels,
    ) -> Option<Pixels> {
        let flow = Flow::new(self.set.text, base, &block.lines);
        let look = self
            .set
            .look(theme::prose(), px(PROSE), self.set.theme.text);
        let nodes = markup::html(&flow.text);
        let mut pen = Pen {
            page: self,
            flow: &flow,
            spans: Vec::new(),
            row: Vec::new(),
            link: None,
            cell: false,
            top: y,
            y,
            gap: px(0.),
        };
        let place = Place {
            x,
            align: 0.,
            line: theme::line(PROSE_LINE),
            pre: false,
            look,
        };
        pen.nodes(&nodes, &place, &place.look);
        pen.flush(&place);
        let height = pen.y - y;
        (height > px(0.)).then_some(height)
    }
}

/// Where text goes, and how it looks when nothing changes that.
#[derive(Clone)]
struct Place {
    x: Pixels,
    /// How much of the room beside it goes before it.
    align: f32,
    line: Pixels,
    /// Space and line ends stay as they are.
    pre: bool,
    look: Look,
}

/// Puts one thing under the other.
struct Pen<'p, 'a> {
    page: &'p mut Layout<'a>,
    flow: &'p Flow,
    /// The paragraph so far.
    spans: Vec<Span>,
    /// Pictures that go beside each other.
    row: Vec<Shown>,
    /// This is in a table, where everything is in lines.
    cell: bool,
    /// The link that this is in.
    link: Option<String>,
    top: Pixels,
    y: Pixels,
    /// The room before what comes next.
    gap: Pixels,
}

impl Pen<'_, '_> {
    fn src(&self, range: &Range<usize>) -> Range<usize> {
        self.flow.src(range.start)..self.flow.src(range.end)
    }

    fn nodes(&mut self, nodes: &[Node], place: &Place, look: &Look) {
        for node in nodes {
            match node {
                Node::Text(range) => self.text(range.clone(), place, look),
                Node::Element(element) => self.element(element, place, look),
            }
        }
    }

    fn text(&mut self, range: Range<usize>, place: &Place, look: &Look) {
        let flow = self.flow;
        let text = &flow.text[range.clone()];
        if place.pre {
            for (i, line) in text.split_inclusive('\n').enumerate() {
                let start = range.start
                    + text
                        .split_inclusive('\n')
                        .take(i)
                        .map(str::len)
                        .sum::<usize>();
                let end = start + line.trim_end_matches(['\n', '\r']).len();
                // A line's end just inside the tag isn't a line.
                if end == start && self.spans.is_empty() {
                    continue;
                }
                if end > start {
                    self.page
                        .plain(self.src(&(start..end)), look, &mut self.spans);
                }
                if line.ends_with('\n') {
                    let src = self.src(&(end..start + line.len()));
                    self.page.line_break(&src, look, &mut self.spans);
                }
            }
            return;
        }
        // Any space is one space, and there is none at the start of a line.
        let mut at = 0;
        while at < text.len() {
            let rest = &text[at..];
            let space = rest.len() - rest.trim_start_matches([' ', '\t', '\n', '\r']).len();
            let here = range.start + at;
            if space > 0 {
                let after = self.spans.last().is_some_and(|s| match &s.content {
                    Content::Text(t) | Content::Instead(t) => !t.ends_with(' '),
                    _ => false,
                });
                if after {
                    let src = self.src(&(here..here + space));
                    self.page.instead(" ", &src, look, &mut self.spans);
                }
                at += space;
                continue;
            }
            let ends = |(i, c): (usize, char)| {
                let next = rest[i + c.len_utf8()..].starts_with([' ', '\t', '\n', '\r']);
                matches!(c, '\t' | '\n' | '\r') || c == ' ' && next || c == '&' && i > 0
            };
            let end = rest
                .char_indices()
                .find(|p| ends(*p))
                .map_or(rest.len(), |(i, _)| i);
            let src = self.src(&(here..here + end));
            let word = &rest[..end];
            if !self.row.is_empty() {
                self.pictures(place);
            }
            match crate::md::entity(word).filter(|_| word.starts_with('&')) {
                Some((len, letter)) => {
                    let src = src.start..src.start + len;
                    self.page.instead(letter, &src, look, &mut self.spans);
                    at += len;
                }
                None => {
                    self.page.plain(src, look, &mut self.spans);
                    at += end;
                }
            }
        }
    }

    /// Ends the paragraph.
    fn flush(&mut self, place: &Place) {
        self.pictures(place);
        let mut spans = std::mem::take(&mut self.spans);
        while spans
            .last()
            .is_some_and(|s| matches!(s.content, Content::Break))
        {
            spans.pop();
        }
        let inked = |s: &Span| match &s.content {
            Content::Text(t) | Content::Instead(t) => !t.trim().is_empty(),
            Content::Thing(..) => true,
            _ => false,
        };
        if !spans.iter().any(inked) {
            return;
        }
        let start = self.page.start;
        let src = spans[0].src.start + start..spans[spans.len() - 1].src.end + start;
        let width = self.page.set.column - place.x;
        self.space();
        let at = point(place.x, self.y);
        self.y += self
            .page
            .part(&spans, src, &place.look, place.line, Some(width), at);
        if place.align > 0.
            && let Some(part) = self.page.laid.parts.last_mut()
        {
            part.text.align(width, place.align);
        }
    }

    fn space(&mut self) {
        let gap = std::mem::take(&mut self.gap);
        if self.y > self.top {
            self.y += gap;
        }
    }

    /// Puts down the pictures so far, as many beside each other as fit.
    fn pictures(&mut self, place: &Place) {
        let room = self.page.set.column - place.x;
        let mut row = std::mem::take(&mut self.row);
        while !row.is_empty() {
            let (mut wide, mut fits) = (px(0.), 0);
            for shown in &row {
                let with = wide + shown.area.size.width;
                if fits > 0 && with > room {
                    break;
                }
                (wide, fits) = (with + px(8.), fits + 1);
            }
            let rest = row.split_off(fits);
            let tall = row
                .iter()
                .map(|s| s.area.size.height)
                .fold(px(0.), Pixels::max);
            self.space();
            let mut x = place.x + ((room - wide + px(8.)) * place.align).max(px(0.));
            for mut shown in row {
                let size = shown.area.size;
                shown.area.origin = point(x, self.y + tall - size.height);
                shown.share = place.align;
                x += size.width + px(8.);
                self.page.laid.pictures.push(shown);
            }
            self.y += tall;
            self.gap = px(8.);
            row = rest;
        }
    }

    fn element(&mut self, element: &Element, place: &Place, look: &Look) {
        let name = element.name.as_str();
        let theme = self.page.set.theme;
        let src = self.src(&element.src);
        if let Some(mut inner) = style(name, look, theme) {
            if let Some(url) = element.get("href").filter(|_| name == "a") {
                self.page.link_look(&mut inner);
                let start = self.page.start;
                let src = src.start - start..src.end - start;
                self.page.laid.links.push((src, url.to_owned()));
            }
            let outer = self.link.clone();
            if name == "a" {
                self.link = element.get("href").map(str::to_owned);
            }
            self.nodes(&element.children, place, &inner);
            self.link = outer;
            return;
        }
        let mut inside = place.clone();
        inside.align = match element.get("align") {
            Some("center" | "middle") => 0.5,
            Some("right") => 1.,
            Some("left") => 0.,
            _ if name == "center" => 0.5,
            _ => match element.get("style").map(|s| s.replace(' ', "")) {
                Some(s) if s.contains("text-align:center") => 0.5,
                Some(s) if s.contains("text-align:right") => 1.,
                _ => place.align,
            },
        };
        let mut gap = px(12.);
        match name {
            "br" => {
                if !self.row.is_empty() {
                    return self.pictures(place);
                }
                return self.page.line_break(&src, look, &mut self.spans);
            }
            "img" => {
                let room = self.page.set.column - place.x;
                let width = width_of(&|name| element.get(name).map(str::to_owned), room);
                let url = element.get("src").unwrap_or("");
                match self.page.shown(url, width, src.clone()) {
                    Some(mut shown) => {
                        shown.link = self.link.clone();
                        let started = self
                            .spans
                            .iter()
                            .any(|s| matches!(&s.content, Content::Text(_) | Content::Instead(_)));
                        if started || self.cell {
                            return self.page.stand(shown, look, &mut self.spans);
                        }
                        self.row.push(shown);
                    }
                    None => {
                        let words = element.get("alt").filter(|a| !a.is_empty()).unwrap_or(url);
                        let mut inner = look.clone();
                        inner.color = theme.muted;
                        inner.back = Some(theme.text.opacity(0.06));
                        let words = say!("Picture: {words}", words);
                        self.page.instead(words, &src, &inner, &mut self.spans);
                    }
                }
                return;
            }
            // These do something, or show what can't be shown here.
            "script" | "style" | "head" | "title" | "template" | "iframe" | "object" | "embed"
            | "video" | "audio" | "canvas" | "svg" | "input" | "select" | "textarea" | "button"
            | "link" | "meta" | "base" | "source" | "track" | "wbr" | "col" | "colgroup" => return,
            "hr" => {
                self.flush(place);
                self.gap = gap;
                self.space();
                let room = self.page.set.column - place.x;
                let area = Bounds::new(
                    point(place.x, self.y + px(6.)),
                    size(room, px(1.5).max(HAIR)),
                );
                self.page
                    .quad(area, theme.text.opacity(0.16), Corners::default());
                self.y += px(13.);
                self.gap = gap;
                return;
            }
            "table" => {
                self.flush(place);
                self.gap = self.gap.max(gap);
                self.space();
                self.table(element, place, src.start);
                self.gap = gap;
                return;
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let (tall, line) = heading(name.as_bytes()[1] - b'0');
                inside.look = self.page.set.look(theme::heading(), px(tall), theme.text);
                inside.line = theme::line(line);
                self.gap = self.gap.max(px(18.));
            }
            "summary" => inside.look = place.look.clone().bold(),
            "blockquote" => {
                inside.x += px(22.);
                inside.look.color = theme.text.opacity(0.78);
            }
            "ul" | "ol" | "dd" => {
                inside.x += px(STEP);
                if matches!(name, "ul" | "ol") && place.x > px(0.) {
                    gap = px(4.);
                }
            }
            "li" => gap = px(4.),
            "pre" => {
                inside.pre = true;
                inside.look = self.page.set.look(theme::mono(), px(CODE), theme.text);
                inside.line = theme::line(CODE_LINE);
                inside.x += px(14.);
            }
            _ => {}
        }
        self.flush(place);
        self.gap = self.gap.max(gap);
        let from = self.y;
        let parts = self.page.laid.parts.len();
        let quads = self.page.laid.quads.len();
        let look = inside.look.clone();
        if name == "ol" {
            let first = element
                .get("start")
                .and_then(|s| s.parse().ok())
                .unwrap_or(1);
            let items = element
                .children
                .iter()
                .filter(|n| matches!(n, Node::Element(e) if e.name == "li"));
            for (n, item) in (first..).zip(items) {
                let sign = Some(format!("{n}."));
                self.item(item, &inside, sign);
            }
        } else if name == "ul" {
            let items = element
                .children
                .iter()
                .filter(|n| matches!(n, Node::Element(e) if e.name == "li"));
            items.for_each(|item| self.item(item, &inside, None));
        } else {
            self.nodes(&element.children, &inside, &look);
        }
        self.flush(&inside);
        let first = self.page.laid.parts.get(parts).map(|p| p.at.y);
        let from = first.unwrap_or(from).max(from);
        match name {
            "blockquote" if self.y > from => {
                let area = Bounds::new(point(place.x, from), size(px(3.), self.y - from));
                let color = theme.accent.opacity(0.45);
                self.page.quad(area, color, Corners::default());
            }
            "pre" if self.y > from => {
                let top = from - px(4.);
                self.y += px(8.);
                let room = self.page.set.column - place.x;
                let area = Bounds::new(point(place.x, top), size(room, self.y - top));
                let quad = Quad {
                    area,
                    color: theme.text.opacity(0.05),
                    corners: Corners::all(px(8.)),
                    border: None,
                };
                self.page.laid.quads.insert(quads, quad);
            }
            _ => {}
        }
        self.gap = self.gap.max(gap);
    }

    fn item(&mut self, item: &Node, place: &Place, sign: Option<String>) {
        let parts = self.page.laid.parts.len();
        self.nodes(std::slice::from_ref(item), place, &place.look);
        let Some(at) = self.page.laid.parts.get(parts).map(|p| p.at.y) else {
            return;
        };
        let theme = self.page.set.theme;
        match sign {
            Some(sign) => {
                let mut look = place.look.clone();
                look.color = theme.muted;
                let x = place.x - px(8.);
                self.page.label(&sign, &look, place.line, x, true, at);
            }
            None => {
                let wide = px(6.);
                let middle = at + place.line / 2.;
                let at = point(place.x - px(15.), (middle - wide / 2.).round());
                let area = Bounds::new(at, size(wide, wide));
                self.page
                    .quad(area, theme.text.opacity(0.55), Corners::all(wide / 2.));
            }
        }
    }

    fn table(&mut self, table: &Element, place: &Place, start: usize) {
        fn rows<'e>(element: &'e Element, out: &mut Vec<&'e Element>) {
            for inside in element.elements() {
                match inside.name.as_str() {
                    "tr" => out.push(inside),
                    "thead" | "tbody" | "tfoot" => rows(inside, out),
                    _ => {}
                }
            }
        }
        let mut lines = Vec::new();
        rows(table, &mut lines);
        let mut aligns: Vec<Align> = Vec::new();
        let look = self
            .page
            .set
            .look(theme::prose(), px(15.), place.look.color);
        let mut made = Vec::new();
        let mut head = false;
        for (i, line) in lines.iter().enumerate() {
            let cells = line
                .elements()
                .filter(|e| matches!(e.name.as_str(), "td" | "th"));
            let mut row = Vec::new();
            for (column, cell) in cells.enumerate() {
                if aligns.len() == column {
                    aligns.push(match cell.get("align") {
                        Some("center") => Align::Center,
                        Some("right") => Align::Right,
                        _ => Align::None,
                    });
                }
                head |= i == 0 && cell.name == "th";
                let look = match cell.name.as_str() {
                    "th" => look.clone().bold(),
                    _ => look.clone(),
                };
                self.cell = true;
                self.words(&cell.children, place, &look);
                self.cell = false;
                let spans = std::mem::take(&mut self.spans);
                let whole = self.src(&cell.src);
                let from = self.page.start;
                let src = match (spans.first(), spans.last()) {
                    (Some(a), Some(b)) => a.src.start + from..b.src.end + from,
                    _ => whole.start..whole.start,
                };
                row.push((src, spans));
            }
            made.push(row);
        }
        if !aligns.is_empty() {
            let block = start as isize - self.page.start as isize;
            self.y = self.page.grid(made, &aligns, head, block, place.x, self.y);
        }
    }

    /// What is in a cell, all in one paragraph.
    fn words(&mut self, nodes: &[Node], place: &Place, look: &Look) {
        for node in nodes {
            match node {
                Node::Text(range) => self.text(range.clone(), place, look),
                Node::Element(e) if style(&e.name, look, self.page.set.theme).is_some() => {
                    let spans = self.spans.len();
                    self.element(e, place, look);
                    debug_assert!(self.spans.len() >= spans || self.spans.is_empty());
                }
                Node::Element(e) if matches!(e.name.as_str(), "br" | "img") => {
                    self.element(e, place, look)
                }
                Node::Element(e) => {
                    if !self.spans.is_empty() {
                        let src = self.src(&(e.src.start..e.src.start));
                        self.page.line_break(&src, look, &mut self.spans);
                    }
                    self.words(&e.children, place, look);
                }
            }
        }
    }
}
