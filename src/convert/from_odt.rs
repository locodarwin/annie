//! From OpenDocument texts, as LibreOffice writes them.

use std::collections::HashMap;
use std::rc::Rc;

use super::{
    Block, Doc, Item, KEPT, List, Media, Picture, Run, Said, Style, Table, What, relink, tidy,
    trimmed, unbold,
};
use crate::flate::Unzip;
use crate::markup::{self, Element, Node};
use crate::md::{Align, entities};

#[derive(Default)]
struct Known {
    name: String,
    based: Option<String>,
    bold: Option<bool>,
    italic: Option<bool>,
    under: Option<bool>,
    strike: Option<bool>,
    mark: Option<bool>,
    raised: Option<i8>,
    code: bool,
    align: Align,
}

/// What stands before the items of a list, at one of its levels.
#[derive(Clone, Copy)]
enum Sign {
    Bullet,
    Number(u64),
    Box(bool),
}

struct Reader<'a> {
    zip: &'a Unzip<'a>,
    text: &'a str,
    styles: HashMap<String, Known>,
    lists: HashMap<(String, usize), Sign>,
    /// The number that comes next in each list, for those that go on further down.
    next: HashMap<String, u64>,
    notes: Vec<Vec<Block>>,
    names: HashMap<String, String>,
    pictures: HashMap<String, Option<Rc<Media>>>,
}

pub fn read(data: &[u8]) -> Option<Doc> {
    let zip = Unzip::new(data)?;
    let text = zip.text("content.xml")?;
    let nodes = markup::xml(&text);
    let mut reader = Reader {
        zip: &zip,
        text: &text,
        styles: HashMap::new(),
        lists: HashMap::new(),
        next: HashMap::new(),
        notes: Vec::new(),
        names: HashMap::new(),
        pictures: HashMap::new(),
    };
    if let Some(text) = zip.text("styles.xml") {
        reader.read_styles(&markup::xml(&text));
    }
    reader.read_styles(&nodes);
    let body = super::from_html::find(&nodes, "office:text")?;
    let mut doc = Doc {
        blocks: reader.blocks(&body.children, 0),
        ..Doc::default()
    };
    doc.notes = std::mem::take(&mut reader.notes);
    relink(&mut doc, &reader.names);
    Some(doc)
}

impl Reader<'_> {
    fn read_styles(&mut self, nodes: &[Node]) {
        for element in markup::elements(nodes) {
            let name = element.get("style:name").unwrap_or("").to_owned();
            match element.name.as_str() {
                "style:style" => {
                    let known = known(element);
                    self.styles.insert(name, known);
                }
                "text:list-style" => {
                    for level in element.elements() {
                        let at = level.get("text:level").and_then(|l| l.parse().ok());
                        let start = level.get("text:start-value").and_then(|s| s.parse().ok());
                        let sign = match level.name.as_str() {
                            "text:list-level-style-number" => match level.get("style:num-format") {
                                None | Some("") => Sign::Bullet,
                                _ => Sign::Number(start.unwrap_or(1)),
                            },
                            _ => match level.get("text:bullet-char") {
                                Some("☐" | "□") => Sign::Box(false),
                                Some("☑" | "☒") => Sign::Box(true),
                                _ => Sign::Bullet,
                            },
                        };
                        self.lists.insert((name.clone(), at.unwrap_or(1)), sign);
                    }
                }
                _ => self.read_styles(&element.children),
            }
        }
    }

    fn chain(&self, name: Option<&str>) -> Vec<&Known> {
        let mut out: Vec<&Known> = Vec::new();
        let mut next = name;
        while let Some(known) = next.and_then(|id| self.styles.get(id)) {
            out.push(known);
            next = known.based.as_deref().filter(|_| out.len() < 12);
        }
        out
    }

    fn styled(&self, name: Option<&str>, mut style: Style) -> Style {
        let chain = self.chain(name);
        let first = |of: fn(&Known) -> Option<bool>| chain.iter().find_map(|k| of(k));
        style.bold = first(|k| k.bold).unwrap_or(style.bold);
        style.italic = first(|k| k.italic).unwrap_or(style.italic);
        style.under = first(|k| k.under).unwrap_or(style.under);
        style.strike = first(|k| k.strike).unwrap_or(style.strike);
        style.mark = first(|k| k.mark).unwrap_or(style.mark);
        style.code |= chain.iter().any(|k| k.code);
        if let Some(raised) = chain.iter().find_map(|k| k.raised) {
            (style.sup, style.sub) = (raised > 0, raised < 0);
        }
        style
    }

    fn blocks(&mut self, nodes: &[Node], depth: usize) -> Vec<Block> {
        let mut gather = super::Gather::default();
        self.gather(nodes, depth, &mut gather);
        gather.done()
    }

    fn gather(&mut self, nodes: &[Node], depth: usize, out: &mut super::Gather) {
        for element in markup::elements(nodes) {
            match element.name.as_str() {
                "text:p" | "text:h" => self.paragraph(element, out),
                "text:list" => {
                    if let Some(list) = self.list(element, depth, None) {
                        out.put(Said::Block(Block::List(list)));
                    }
                }
                "table:table" => {
                    if let Some(block) = self.table(element) {
                        out.put(Said::Block(block));
                    }
                }
                "text:section" | "text:list-item" | "text:list-header" => {
                    self.gather(&element.children, depth, out)
                }
                _ => {}
            }
        }
    }

    fn paragraph(&mut self, element: &Element, out: &mut super::Gather) {
        let style = element.get("text:style-name");
        let chain = self.chain(style);
        let is = |what: &[&str]| {
            let own = || style.unwrap_or("").to_lowercase();
            what.iter().any(|w| match chain.is_empty() {
                true => own().contains(w),
                false => chain.iter().any(|k| k.name.contains(w)),
            })
        };
        let code = is(&["preformatted", "code", "source"]);
        let quote = is(&["quot"]);
        let rule = is(&["horizontal", "rule"]);
        let level = element
            .get("text:outline-level")
            .and_then(|l| l.parse::<u8>().ok());
        let level = match element.name == "text:h" {
            true => level.or(Some(1)),
            false => is(&["title"]).then_some(1).filter(|_| !is(&["subtitle"])),
        };
        let base = match code || quote || level.is_some() {
            true => Style::default(),
            false => self.styled(style, Style::default()),
        };
        let mut runs = Vec::new();
        let mut others = Vec::new();
        self.runs(&element.children, base, None, &mut runs, &mut others);
        if code {
            let line = |r: &Run| match &r.what {
                What::Text(text) => text.clone(),
                What::Break => "\n".into(),
                _ => String::new(),
            };
            // Breaks in the file around the first and the last of it are space.
            let blank = |node: Option<&Node>| match node {
                Some(Node::Text(range)) => self.text[range.clone()].trim().is_empty(),
                _ => false,
            };
            let all: String = runs.iter().map(line).collect();
            let mut line = all.as_str();
            if blank(element.children.first()) {
                line = line.strip_prefix(' ').unwrap_or(line);
            }
            if blank(element.children.last()) {
                line = line.strip_suffix(' ').unwrap_or(line);
            }
            return out.put(Said::Code(line.to_owned()));
        }
        let mut runs = trimmed(runs);
        if let Some(level) = level.filter(|_| !runs.is_empty()) {
            unbold(&mut runs);
            let words = super::words(&runs);
            let marks = element
                .elements()
                .filter(|e| e.name.starts_with("text:bookmark"));
            for name in marks.filter_map(|m| m.get("text:name")) {
                self.names.insert(name.to_owned(), words.clone());
            }
            self.names.insert(format!("{words}|outline"), words);
            out.put(Said::Block(Block::Heading(level.clamp(1, 6), tidy(runs))));
        } else if !runs.is_empty() {
            let block = Block::Paragraph(runs);
            out.put(match quote {
                true => Said::Quote(Box::new(Said::Block(block))),
                false => Said::Block(block),
            });
        } else if rule {
            out.put(Said::Block(Block::Rule));
        }
        others.into_iter().for_each(|b| out.put(Said::Block(b)));
    }

    fn list(&mut self, element: &Element, depth: usize, style: Option<&str>) -> Option<List> {
        let style = element.get("text:style-name").or(style);
        let sign = |reader: &Self, style: Option<&str>| {
            let key = (style.unwrap_or("").to_owned(), depth + 1);
            reader.lists.get(&key).copied().unwrap_or(Sign::Bullet)
        };
        let own = sign(self, style);
        let mut list = List {
            tight: true,
            ..List::default()
        };
        let name = style.unwrap_or("").to_owned();
        if let Sign::Number(start) = own {
            let on = element.get("text:continue-numbering") == Some("true")
                || element.get("text:continue-list").is_some();
            let next = self.next.get(&name).copied().filter(|_| on && depth == 0);
            list.start = Some(next.unwrap_or(start));
        }
        for item in element.elements() {
            if !matches!(item.name.as_str(), "text:list-item" | "text:list-header") {
                continue;
            }
            if list.items.is_empty()
                && let Some(start) = item.get("text:start-value").and_then(|s| s.parse().ok())
                && list.start.is_some()
            {
                list.start = Some(start);
            }
            let mut blocks = Vec::new();
            for child in &item.children {
                match child {
                    Node::Element(e) if e.name == "text:list" => {
                        let within = self.list(e, depth + 1, style);
                        blocks.extend(within.map(Block::List));
                    }
                    node => blocks.extend(self.blocks(std::slice::from_ref(node), depth + 1)),
                }
            }
            // A box to tick makes a list of its own out of a paragraph.
            let mut boxed = None;
            if let Some(Block::List(first)) = blocks.first_mut()
                && item.elements().next().is_some_and(|e| e.name == "text:p")
                && let Some(mut first) = first.items.pop()
            {
                boxed = first.task;
                blocks.splice(..1, first.blocks.drain(..));
            }
            // An item that has only a list in it is there for its depth alone.
            if let ([Block::List(within)], Some(last)) = (&blocks[..], list.items.last_mut()) {
                last.blocks.push(Block::List(within.clone()));
                continue;
            }
            let task = match sign(self, item.get("text:style-override").or(style)) {
                Sign::Box(ticked) => Some(ticked),
                _ => boxed,
            };
            let words = |b: &&Block| !matches!(b, Block::List(_));
            list.tight &= blocks.iter().filter(words).count() < 2;
            list.items.push(Item { task, blocks });
        }
        if let Some(start) = list.start.filter(|_| depth == 0) {
            self.next.insert(name, start + list.items.len() as u64);
        }
        (!list.items.is_empty()).then_some(list)
    }

    fn runs(
        &mut self,
        nodes: &[Node],
        style: Style,
        link: Option<Rc<str>>,
        out: &mut Vec<Run>,
        others: &mut Vec<Block>,
    ) {
        for node in nodes {
            let element = match node {
                Node::Text(range) => {
                    // Space counts once, as in HTML; more of it has elements of its own.
                    let text = entities(&self.text[range.clone()]);
                    let mut words = String::new();
                    for c in text.chars() {
                        match c {
                            ' ' | '\n' | '\t' | '\r' if words.ends_with(' ') => {}
                            '\n' | '\t' | '\r' => words.push(' '),
                            c => words.push(c),
                        }
                    }
                    let (what, link) = (What::Text(words), link.clone());
                    out.push(Run { what, style, link });
                    continue;
                }
                Node::Element(element) => element,
            };
            let count = || {
                element
                    .get("text:c")
                    .and_then(|c| c.parse().ok())
                    .unwrap_or(1)
            };
            let what = match element.name.as_str() {
                "text:span" => {
                    let inner = self.styled(element.get("text:style-name"), style);
                    self.runs(&element.children, inner, link.clone(), out, others);
                    continue;
                }
                "text:a" => {
                    let to = element.get("xlink:href").map(Rc::from).or(link.clone());
                    self.runs(&element.children, style, to, out, others);
                    continue;
                }
                "text:s" => What::Text(" ".repeat(usize::min(count(), 400))),
                "text:tab" => What::Text(if style.code { "    " } else { " " }.into()),
                "text:line-break" => What::Break,
                "text:note" => {
                    let body = element.elements().find(|e| e.name == "text:note-body");
                    // Its number is known before what is in it, which can't have others.
                    self.notes.push(Vec::new());
                    let n = self.notes.len();
                    let body = body.map_or(Vec::new(), |b| self.blocks(&b.children, 0));
                    self.notes[n - 1] = body;
                    out.push(Run {
                        what: What::Note(n),
                        style: Style::default(),
                        link: None,
                    });
                    continue;
                }
                "draw:frame" => {
                    if let Some(inside) = element.elements().find(|e| e.name == "draw:text-box") {
                        let inside = self.blocks(&inside.children, 0);
                        others.extend(inside);
                    }
                    match self.picture(element) {
                        Some(picture) => What::Picture(picture),
                        None => continue,
                    }
                }
                "office:annotation"
                | "office:annotation-end"
                | "text:note-citation"
                | "text:tracked-changes"
                | "text:ruby-text" => continue,
                // Fields: the page's number, the date, and others that show some text.
                _ => {
                    self.runs(&element.children, style, link.clone(), out, others);
                    continue;
                }
            };
            let link = link.clone();
            out.push(Run { what, style, link });
        }
        // Links are underlined as it is.
        let linked = out.iter_mut().filter(|r| r.link.is_some());
        linked.for_each(|r| r.style.under = false);
    }

    fn picture(&mut self, frame: &Element) -> Option<Picture> {
        let image = frame.elements().find(|e| e.name == "draw:image")?;
        let name = image.get("xlink:href")?.trim_start_matches("./").to_owned();
        let zip = self.zip;
        let media = self.pictures.entry(name.clone()).or_insert_with(|| {
            let media = Media::new(zip.read(&name)?)?;
            Some(Rc::new(media))
        });
        let said = |what: &str| {
            let found = frame.elements().find(|e| e.name == what)?;
            let Some(Node::Text(range)) = found.children.first() else {
                return None;
            };
            Some(entities(&self.text[range.clone()]))
        };
        let alt = said("svg:desc").or_else(|| said("svg:title"));
        Some(Picture {
            url: match media {
                Some(_) => format!("{KEPT}{name}"),
                None => name,
            },
            alt: alt.unwrap_or_default(),
            width: frame.get("svg:width").and_then(pixels),
            media: media.clone(),
        })
    }

    fn table(&mut self, element: &Element) -> Option<Block> {
        fn rows<'e>(element: &'e Element, out: &mut Vec<&'e Element>) {
            for child in element.elements() {
                match child.name.as_str() {
                    "table:table-row" => out.push(child),
                    "table:table-header-rows" | "table:table-row-group" | "table:table-rows" => {
                        rows(child, out)
                    }
                    _ => {}
                }
            }
        }
        let mut all = Vec::new();
        rows(element, &mut all);
        let mut table = Table::default();
        let mut only = Vec::new();
        for row in all {
            let mut cells = Vec::new();
            for cell in row.elements() {
                let times = cell.get("table:number-columns-repeated");
                let times: usize = times.and_then(|t| t.parse().ok()).unwrap_or(1);
                let blocks = match cell.name.as_str() {
                    "table:table-cell" => self.blocks(&cell.children, 0),
                    "table:covered-table-cell" => Vec::new(),
                    _ => continue,
                };
                let paragraph = cell.elements().find(|e| e.name == "text:p");
                let style = paragraph.and_then(|p| p.get("text:style-name"));
                let chain = self.chain(style);
                let align = chain.iter().map(|k| k.align).find(|a| *a != Align::None);
                let align = align.unwrap_or(Align::None);
                for _ in 0..times.min(60) {
                    super::put_cell(&mut table, &mut cells, &blocks, align, 1);
                }
                only = blocks;
            }
            if !cells.is_empty() {
                table.rows.push(cells);
            }
        }
        super::table_of(table, only)
    }
}

fn known(element: &Element) -> Known {
    let name = element
        .get("style:display-name")
        .or(element.get("style:name"));
    let mut known = Known {
        name: name.unwrap_or("").to_lowercase(),
        based: element.get("style:parent-style-name").map(str::to_owned),
        align: Align::None,
        ..Known::default()
    };
    for part in element.elements() {
        if part.name == "style:paragraph-properties" {
            known.align = match part.get("fo:text-align") {
                Some("center") => Align::Center,
                Some("end" | "right") => Align::Right,
                _ => Align::None,
            };
        }
        if part.name != "style:text-properties" {
            continue;
        }
        let drawn = |name: &str| part.get(name).map(|v| v != "none");
        known.bold = part.get("fo:font-weight").map(|w| match w.parse::<u32>() {
            Ok(weight) => weight >= 600,
            Err(_) => w == "bold",
        });
        known.italic = part.get("fo:font-style").map(|s| s != "normal");
        known.under = drawn("style:text-underline-style");
        known.strike = drawn("style:text-line-through-style");
        known.mark = part.get("fo:background-color").map(|c| c != "transparent");
        known.raised = part.get("style:text-position").map(|p| {
            let up = p.split(' ').next().unwrap_or("");
            match up.trim_end_matches('%').parse::<i32>() {
                Ok(up) => up.signum() as i8,
                Err(_) => (up == "super") as i8 - (up == "sub") as i8,
            }
        });
        let font = part.get("style:font-name").or(part.get("fo:font-family"));
        known.code = font.is_some_and(super::is_mono);
        // Code has a tint, which doesn't mark it.
        if known.code {
            known.mark = None;
        }
    }
    known
}

/// A length in pixels.
fn pixels(length: &str) -> Option<f32> {
    let at = length.find(|c: char| c.is_ascii_alphabetic())?;
    let number: f32 = length[..at].parse().ok()?;
    let inches = match &length[at..] {
        "in" => 1.,
        "cm" => 1. / 2.54,
        "mm" => 1. / 25.4,
        "pt" => 1. / 72.,
        "px" => 1. / 96.,
        _ => return None,
    };
    Some(number * inches * 96.).filter(|w| *w >= 1.)
}
