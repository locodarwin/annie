//! From HTML: a web page, what was copied from one, or a piece of it in markdown.

use std::path::Path;
use std::rc::Rc;

use super::{Around, Block, Item, List, Picture, Run, Style, Table, What, tidy};
use crate::markup::{self, Element, Node};
use crate::md::{Align, entities};

/// The style in an element that changes only that, from the one around it.
pub fn styled<'t>(
    name: &str,
    get: &dyn Fn(&str) -> Option<&'t str>,
    mut style: Style,
) -> Option<Style> {
    match name {
        "b" | "strong" => style.bold = true,
        "i" | "em" | "cite" | "var" | "dfn" => style.italic = true,
        "u" | "ins" => style.under = true,
        "s" | "del" | "strike" => style.strike = true,
        "small" => style.small = true,
        "mark" => style.mark = true,
        "sup" => style.sup = true,
        "sub" => style.sub = true,
        "code" | "tt" | "samp" | "kbd" => style.code = true,
        "span" | "font" | "q" | "abbr" | "time" | "a" | "label" | "bdi" | "bdo" => {}
        _ => return None,
    }
    // Word processors say it all in styles.
    for part in get("style").unwrap_or("").split(';') {
        let Some((what, value)) = part.split_once(':') else {
            continue;
        };
        let value = value.trim().to_lowercase();
        match what.trim().to_lowercase().as_str() {
            "font-weight" => match value.as_str() {
                "bold" | "bolder" | "600" | "700" | "800" | "900" => style.bold = true,
                "normal" | "400" => style.bold = false,
                _ => {}
            },
            "font-style" => style.italic = value.contains("italic") || value.contains("oblique"),
            "text-decoration" | "text-decoration-line" => {
                style.strike |= value.contains("line-through");
                style.under |= value.contains("underline") && name != "a";
            }
            "vertical-align" => match value.as_str() {
                "super" => style.sup = true,
                "sub" => style.sub = true,
                _ => {}
            },
            _ => {}
        }
    }
    Some(style)
}

/// The width that a picture's tag says, in pixels.
pub fn width<'t>(get: &dyn Fn(&str) -> Option<&'t str>) -> Option<f32> {
    let pixels = |value: &str| {
        value
            .trim()
            .trim_end_matches("px")
            .trim()
            .parse::<f32>()
            .ok()
    };
    let style = || {
        let mut parts = get("style")?.split(';');
        pixels(parts.find_map(|s| s.trim().strip_prefix("width:"))?)
    };
    let width = get("width").and_then(pixels).or_else(style);
    width.filter(|w| *w >= 1.)
}

/// What a page or a piece of one shows.
pub fn blocks(html: &str, around: &Around, folder: &Path) -> Vec<Block> {
    let nodes = markup::html(html);
    let body = find(&nodes, "body");
    let mut reader = Reader {
        text: html,
        around,
        folder,
        out: Vec::new(),
        runs: Vec::new(),
        link: None,
        pre: false,
    };
    reader.nodes(body.map_or(&nodes, |b| &b.children), Style::default());
    reader.flush();
    reader.out
}

pub fn find<'n>(nodes: &'n [Node], name: &str) -> Option<&'n Element> {
    markup::elements(nodes).find_map(|e| match e.name == name {
        true => Some(e),
        false => find(&e.children, name),
    })
}

struct Reader<'a> {
    text: &'a str,
    around: &'a Around<'a>,
    folder: &'a Path,
    out: Vec<Block>,
    /// The paragraph so far.
    runs: Vec<Run>,
    link: Option<Rc<str>>,
    /// Space stays as it is.
    pre: bool,
}

impl Reader<'_> {
    fn nodes(&mut self, nodes: &[Node], style: Style) {
        for node in nodes {
            match node {
                Node::Text(range) => self.said(&entities(&self.text[range.clone()]), style),
                Node::Element(element) => self.element(element, style),
            }
        }
    }

    fn put(&mut self, what: What, style: Style) {
        let link = self.link.clone();
        self.runs.push(Run { what, style, link });
    }

    fn said(&mut self, text: &str, style: Style) {
        if self.pre {
            return self.put(What::Text(text.to_owned()), style);
        }
        let mut out = String::new();
        let mut open = match self.runs.last().map(|r| &r.what) {
            Some(What::Text(text)) => !text.ends_with(' '),
            Some(What::Break) | None => false,
            Some(_) => true,
        };
        for c in text.chars() {
            match c {
                ' ' | '\t' | '\n' | '\r' => {
                    if std::mem::take(&mut open) {
                        out.push(' ');
                    }
                }
                c => {
                    out.push(c);
                    open = true;
                }
            }
        }
        self.put(What::Text(out), style);
    }

    /// The paragraph so far, taken out.
    fn paragraph(&mut self) -> Option<Vec<Run>> {
        let mut runs = tidy(std::mem::take(&mut self.runs));
        loop {
            match runs.last_mut().map(|r| &mut r.what) {
                Some(What::Break) => {}
                Some(What::Text(text)) => {
                    text.truncate(text.trim_end_matches([' ', '\n']).len());
                    if !text.is_empty() {
                        break;
                    }
                }
                _ => break,
            }
            runs.pop();
        }
        let shows = |r: &Run| match &r.what {
            What::Text(text) => !text.trim().is_empty(),
            What::Break => false,
            _ => true,
        };
        runs.iter().any(shows).then_some(runs)
    }

    fn flush(&mut self) {
        if let Some(runs) = self.paragraph() {
            self.out.push(Block::Paragraph(runs));
        }
    }

    /// The blocks in an element, by themselves.
    fn inside(&mut self, element: &Element, style: Style) -> Vec<Block> {
        self.flush();
        let before = std::mem::take(&mut self.out);
        self.nodes(&element.children, style);
        self.flush();
        std::mem::replace(&mut self.out, before)
    }

    fn element(&mut self, element: &Element, style: Style) {
        let name = element.name.as_str();
        let get = |name: &str| element.get(name);
        if let Some(mut inner) = styled(name, &get, style) {
            let before = self.link.clone();
            if name == "a"
                && let Some(to) = element.get("href")
            {
                self.link = Some(to.into());
            }
            // Some pages put the whole of it in a <b> that isn't.
            let whole = matches!(name, "b" | "strong" | "i" | "em");
            if whole && element.elements().any(|e| is_block(&e.name)) {
                inner = style;
            }
            self.nodes(&element.children, inner);
            self.link = before;
            return;
        }
        match name {
            "script" | "style" | "head" | "title" | "template" | "noscript" | "iframe"
            | "object" | "svg" | "canvas" | "select" | "button" | "form" | "nav" | "audio"
            | "video" => {}
            "br" => self.put(What::Break, style),
            "wbr" => {}
            "hr" => {
                self.flush();
                self.out.push(Block::Rule);
            }
            "img" => {
                let url = element.get("src").unwrap_or("").to_owned();
                let picture = Picture {
                    alt: element.get("alt").unwrap_or("").to_owned(),
                    width: width(&get),
                    media: self.around.media(&url, self.folder),
                    url,
                };
                if !picture.url.is_empty() {
                    self.put(What::Picture(picture), style);
                }
            }
            "input" => {
                if element.get("type") == Some("checkbox") {
                    let ticked = element.get("checked").is_some();
                    self.said(if ticked { "☑ " } else { "☐ " }, style);
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                self.nodes(&element.children, style);
                if let Some(mut runs) = self.paragraph() {
                    // It is bold as it is.
                    runs.iter_mut().for_each(|r| r.style.bold = false);
                    let runs = tidy(runs);
                    self.out
                        .push(Block::Heading(name.as_bytes()[1] - b'0', runs));
                }
            }
            "pre" => {
                self.flush();
                let inner = element.elements().find(|e| e.name == "code");
                let class = |e: &Element| {
                    let mut names = e.get("class")?.split_whitespace();
                    let named = |c: &str| {
                        let name = c.strip_prefix("language-").or(c.strip_prefix("lang-"));
                        name.or(c.strip_prefix("highlight-source-"))
                            .map(str::to_owned)
                    };
                    names.find_map(named)
                };
                let language = inner.and_then(class).or_else(|| class(element));
                self.pre = true;
                self.nodes(&element.children, style);
                self.pre = false;
                let mut text = String::new();
                for run in std::mem::take(&mut self.runs) {
                    match run.what {
                        What::Text(t) => text += &t,
                        What::Break => text.push('\n'),
                        _ => {}
                    }
                }
                let text = text.replace("\r\n", "\n");
                let text = text.strip_prefix('\n').unwrap_or(&text).trim_end();
                let language = language.unwrap_or_default();
                self.out.push(Block::Code(language, text.to_owned()));
            }
            "blockquote" => {
                let inside = self.inside(element, style);
                if !inside.is_empty() {
                    self.out.push(Block::Quote(inside));
                }
            }
            "ul" | "ol" | "menu" => {
                self.flush();
                let start = element.get("start").and_then(|s| s.parse().ok());
                let mut list = List {
                    start: (name == "ol").then(|| start.unwrap_or(1)),
                    tight: true,
                    items: Vec::new(),
                };
                for child in element.elements() {
                    let mut blocks = self.inside(child, style);
                    if child.name != "li" {
                        // Lists right in lists belong to the item before.
                        match list.items.last_mut() {
                            Some(item) => {
                                let within = Element {
                                    children: vec![Node::Element(child.clone())],
                                    ..child.clone()
                                };
                                item.blocks.extend(self.inside(&within, style));
                            }
                            None => list.items.push(Item { task: None, blocks }),
                        }
                        continue;
                    }
                    let mut task = None;
                    if let Some(Block::Paragraph(runs)) = blocks.first_mut()
                        && let Some(What::Text(text)) = runs.first_mut().map(|r| &mut r.what)
                    {
                        let mut signs = [("☐", false), ("☑", true), ("☒", true)].into_iter();
                        if let Some((sign, ticked)) = signs.find(|(s, _)| text.starts_with(s)) {
                            *text = text[sign.len()..].trim_start().to_owned();
                            task = Some(ticked);
                        }
                    }
                    let paragraphs = blocks.iter().filter(|b| matches!(b, Block::Paragraph(_)));
                    let loose = child.elements().any(|e| e.name == "p");
                    list.tight &= !loose && paragraphs.count() < 2;
                    list.items.push(Item { task, blocks });
                }
                if !list.items.is_empty() {
                    self.out.push(Block::List(list));
                }
            }
            "table" => {
                self.flush();
                self.table(element, style);
            }
            "dt" => {
                self.flush();
                self.nodes(
                    &element.children,
                    Style {
                        bold: true,
                        ..style
                    },
                );
                self.flush();
            }
            "dd" => {
                let inside = self.inside(element, style);
                self.out.push(Block::Quote(inside));
            }
            "summary" => {
                self.flush();
                self.nodes(
                    &element.children,
                    Style {
                        bold: true,
                        ..style
                    },
                );
                self.flush();
            }
            _ => {
                let said = element.get("style").unwrap_or("").replace(' ', "");
                let align = element.get("align").unwrap_or("");
                let middle = align.eq_ignore_ascii_case("center")
                    || name == "center"
                    || said.contains("text-align:center");
                let inside = self.inside(element, style);
                match middle && !inside.is_empty() {
                    true => self.out.push(Block::Middle(inside)),
                    false => self.out.extend(inside),
                }
            }
        }
    }

    fn table(&mut self, element: &Element, style: Style) {
        fn rows<'n>(element: &'n Element, out: &mut Vec<&'n Element>) {
            for child in element.elements() {
                match child.name.as_str() {
                    "tr" => out.push(child),
                    "thead" | "tbody" | "tfoot" => rows(child, out),
                    _ => {}
                }
            }
        }
        let mut all = Vec::new();
        rows(element, &mut all);
        let mut table = Table::default();
        for row in all {
            let mut cells = Vec::new();
            for cell in row.elements().filter(|e| matches!(&*e.name, "td" | "th")) {
                let mut runs = Vec::new();
                for (i, block) in self.inside(cell, style).into_iter().enumerate() {
                    if i > 0 {
                        runs.push(Run {
                            what: What::Break,
                            style,
                            link: None,
                        });
                    }
                    lined(block, &mut runs);
                }
                if cell.name == "th" {
                    runs.iter_mut().for_each(|r| r.style.bold = false);
                }
                let said = cell.get("style").unwrap_or("").replace(' ', "");
                let side = cell.get("align").map(str::to_lowercase);
                let side = side.or_else(|| {
                    let (_, side) = said.split_once("text-align:")?;
                    side.split(';').next().map(str::to_owned)
                });
                let align = match side.as_deref() {
                    Some("center") => Align::Center,
                    Some("right" | "end") => Align::Right,
                    Some("left" | "start") => Align::Left,
                    _ => Align::None,
                };
                if table.aligns.len() <= cells.len() {
                    table.aligns.push(align);
                }
                cells.push(tidy(runs));
                let wide = cell.get("colspan").and_then(|c| c.parse::<usize>().ok());
                for _ in 1..wide.unwrap_or(1).min(50) {
                    if table.aligns.len() <= cells.len() {
                        table.aligns.push(Align::None);
                    }
                    cells.push(Vec::new());
                }
            }
            if !cells.is_empty() {
                table.rows.push(cells);
            }
        }
        let columns = table.aligns.len();
        table
            .rows
            .iter_mut()
            .for_each(|r| r.resize(columns, Vec::new()));
        // Many a page is laid out with a table of one cell.
        if columns == 1 && table.rows.len() == 1 {
            return self
                .out
                .push(Block::Paragraph(table.rows.remove(0).remove(0)));
        }
        if columns > 0 {
            self.out.push(Block::Table(table));
        }
    }
}

fn is_block(name: &str) -> bool {
    let all = [
        "p",
        "div",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "ul",
        "ol",
        "table",
        "pre",
        "blockquote",
    ];
    all.contains(&name)
}

/// A block as text in a line, for the cells of tables.
pub fn lined(block: Block, out: &mut Vec<Run>) {
    let between = |out: &mut Vec<Run>| {
        out.push(Run {
            what: What::Break,
            style: Style::default(),
            link: None,
        })
    };
    match block {
        Block::Paragraph(runs) | Block::Heading(_, runs) => out.extend(runs),
        Block::Rule | Block::Diagram(..) => {}
        Block::Code(_, text) => {
            for (i, line) in text.lines().enumerate() {
                if i > 0 {
                    between(out);
                }
                let code = Style {
                    code: true,
                    ..Style::default()
                };
                out.push(Run::styled(line, code));
            }
        }
        Block::Quote(all) | Block::Middle(all) => {
            for (i, block) in all.into_iter().enumerate() {
                if i > 0 {
                    between(out);
                }
                lined(block, out);
            }
        }
        Block::Callout(_, title, all) => {
            out.extend(title);
            for block in all {
                between(out);
                lined(block, out);
            }
        }
        Block::List(list) => {
            for (i, item) in list.items.into_iter().enumerate() {
                if i > 0 {
                    between(out);
                }
                let sign = match list.start {
                    Some(n) => format!("{}. ", n + i as u64),
                    None => "• ".into(),
                };
                out.push(Run::text(sign));
                item.blocks.into_iter().for_each(|b| lined(b, out));
            }
        }
        Block::Table(table) => {
            for (i, row) in table.rows.into_iter().enumerate() {
                if i > 0 {
                    between(out);
                }
                for cell in row {
                    out.extend(cell);
                    out.push(Run::text(" "));
                }
            }
        }
    }
}
