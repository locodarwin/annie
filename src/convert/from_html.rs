//! From HTML: a web page, what was copied from one, or a piece of it in markdown.

use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use super::{Around, Block, Entry, Item, List, Picture, Run, Style, Table, What, nested, tidy};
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
        "font" => style.code |= get("face").is_some_and(super::is_mono),
        "span" | "q" | "abbr" | "time" | "a" | "label" | "bdi" | "bdo" => {}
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
            "font-family" if name != "a" => {
                let first = value.split(',').next().unwrap_or("");
                style.code |= super::is_mono(first);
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

/// What a page is about, without its menus and what else is around that. None if it doesn't
/// say.
fn main(nodes: &[Node]) -> Option<&Element> {
    fn all<'n>(nodes: &'n [Node], is: &dyn Fn(&Element) -> bool, out: &mut Vec<&'n Element>) {
        for element in markup::elements(nodes) {
            match is(element) {
                true => out.push(element),
                false => all(&element.children, is, out),
            }
        }
    }
    let ways: [&dyn Fn(&Element) -> bool; 3] = [
        &|e| e.name == "article",
        &|e| e.get("id") == Some("bodyContent"),
        &|e| e.name == "main" || e.get("role") == Some("main"),
    ];
    ways.into_iter().find_map(|is| {
        let mut out = Vec::new();
        all(nodes, is, &mut out);
        match out[..] {
            [one] => Some(one),
            _ => None,
        }
    })
}

/// What a page or a piece of one shows.
pub fn blocks(html: &str, around: &Around, folder: &Path) -> Vec<Block> {
    page(html, around, folder, false).blocks
}

pub struct Page {
    pub title: String,
    pub blocks: Vec<Block>,
    pub notes: Vec<Vec<Block>>,
    /// The headings by the names that links have for them.
    pub names: HashMap<String, String>,
    /// The names of each footnote.
    pub marks: Vec<Vec<String>>,
}

/// Whether an element is for this, by its class, its role or what books say.
fn is_for(element: &Element, names: &[&str]) -> bool {
    ["class", "role", "epub:type"].iter().any(|kind| {
        let all = element.get(kind).unwrap_or("").split_whitespace();
        all.map(|n| n.strip_prefix("doc-").unwrap_or(n))
            .any(|n| names.contains(&n))
    })
}

/// The footnotes of a page, and what is there for them alone.
fn notes<'n>(nodes: &'n [Node], out: &mut Vec<&'n Element>, apart: &mut Vec<*const Element>) {
    let lists = [
        "footnotes",
        "endnotes",
        "notes",
        "footnote-list",
        "references",
    ];
    for element in markup::elements(nodes) {
        let id = element.get("id").unwrap_or("");
        let single = is_for(element, &["footnote", "endnote", "rearnote"])
            || id.starts_with("sdfootnote")
            || id.starts_with("sdendnote");
        if single && matches!(element.name.as_str(), "div" | "aside" | "li" | "p") {
            out.push(element);
            apart.push(element);
            continue;
        }
        let before = out.len();
        if is_for(element, &lists) {
            let list = find(&element.children, "ol");
            let list = list.or(Some(element).filter(|e| e.name == "ol"));
            let items = list.into_iter().flat_map(Element::elements);
            out.extend(items.filter(|e| e.name == "li" && e.get("id").is_some()));
            if out.len() == before {
                notes(&element.children, out, apart);
            }
            if out.len() > before {
                apart.push(element);
            }
        } else {
            notes(&element.children, out, apart);
        }
    }
}

/// All names that links can have for an element or what is in it.
fn marks(element: &Element, out: &mut Vec<String>) {
    let names = [element.get("id"), element.get("name")];
    out.extend(names.into_iter().flatten().map(str::to_owned));
    element.elements().for_each(|e| marks(e, out));
}

/// A footnote without what leads back from it.
fn mend(mut note: Vec<Block>) -> Vec<Block> {
    let back = |run: &Run| {
        let What::Text(text) = &run.what else {
            return false;
        };
        let text = text.trim().trim_end_matches('\u{FE0E}');
        run.link.is_some() && matches!(text, "↩" | "↵" | "↑" | "^" | "⏎" | "↖")
    };
    for block in &mut note {
        if let Block::Paragraph(runs) = block {
            runs.retain(|r| !back(r));
            *runs = super::trimmed(std::mem::take(runs));
        }
    }
    if let Some(Block::Paragraph(runs)) = note.first_mut()
        && let Some(What::Text(text)) = runs.first_mut().map(|r| &mut r.what)
    {
        *text = text
            .trim_start_matches(['.', ')', ' ', '\u{A0}'])
            .to_owned();
    }
    note.retain(|b| !matches!(b, Block::Paragraph(runs) if runs.is_empty()));
    note
}

/// A page with its footnotes.
///
/// `whole` is for a page that is kept, of which only what it is about is wanted.
pub fn page(html: &str, around: &Around, folder: &Path, whole: bool) -> Page {
    let nodes = markup::html(html);
    let body = find(&nodes, "body");
    let mut found = Vec::new();
    let mut apart = Vec::new();
    notes(&nodes, &mut found, &mut apart);
    let title = find(&nodes, "title").and_then(|t| match t.children.first() {
        Some(Node::Text(range)) => Some(entities(&html[range.clone()]).trim().to_owned()),
        _ => None,
    });
    let named = |e: &&Element| {
        let mut out = Vec::new();
        marks(e, &mut out);
        out
    };
    let mut reader = Reader {
        text: html,
        around,
        folder,
        out: Vec::new(),
        runs: Vec::new(),
        link: None,
        pre: false,
        notes: found.iter().map(named).collect(),
        apart,
        names: HashMap::new(),
        ahead: Vec::new(),
        office: html.contains("content=\"LibreOffice") || html.contains("content=\"OpenOffice"),
    };
    let main = main(&nodes).filter(|_| whole);
    if let Some(main) = main
        && find(&main.children, "h1").is_none()
        && let Some(title) = find(&nodes, "h1")
        && find(&main.children, "h2").is_some()
    {
        reader.element(title, Style::default());
    }
    let shown = main.or(body).map_or(&nodes, |b| &b.children);
    reader.nodes(shown, Style::default());
    reader.flush();
    let blocks = std::mem::take(&mut reader.out);
    let notes = found.iter().map(|note| {
        reader.nodes(&note.children, Style::default());
        reader.flush();
        mend(std::mem::take(&mut reader.out))
    });
    Page {
        title: title.unwrap_or_default(),
        blocks,
        notes: notes.collect(),
        names: reader.names,
        marks: reader.notes,
    }
}

/// An item of a list as Word puts it on the clipboard: a paragraph that says so in its style.
fn listed(element: &Element) -> Option<usize> {
    let style = element.get("style").filter(|_| element.name == "p")?;
    let (_, list) = style.split_once("mso-list:")?;
    let list = list.split(';').next()?;
    let level = list
        .split_whitespace()
        .find_map(|p| p.strip_prefix("level"))?;
    level.parse::<usize>().ok()?.checked_sub(1)
}

fn ignored(element: &Element) -> bool {
    let style = element
        .get("style")
        .unwrap_or("")
        .to_lowercase()
        .replace(' ', "");
    style.contains("mso-list:ignore")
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
    /// The names of the footnotes, in their order.
    notes: Vec<Vec<String>>,
    /// What is there for the footnotes, and isn't shown where it stands.
    apart: Vec<*const Element>,
    names: HashMap<String, String>,
    /// Names since the last words, which may be for the heading that comes.
    ahead: Vec<String>,
    /// It is from a word processor, which has a paragraph in every item of a list.
    office: bool,
}

impl Reader<'_> {
    fn nodes(&mut self, nodes: &[Node], style: Style) {
        let mut entries: Vec<Entry> = Vec::new();
        for node in nodes {
            if let Node::Element(element) = node
                && let Some(level) = listed(element)
            {
                self.flush();
                let sign = find(&element.children, "span").filter(|s| ignored(s));
                let sign =
                    sign.or_else(|| markup::elements(&element.children).find(|e| ignored(e)));
                let mut words = String::new();
                if let Some(sign) = sign {
                    self.nodes(&sign.children, style);
                    words = super::words(&std::mem::take(&mut self.runs));
                }
                let number = words.trim().trim_end_matches(['.', ')']);
                let digits = number.parse().ok();
                let letter = number.len() < 4
                    && number != "o"
                    && !number.is_empty()
                    && number.chars().all(|c| c.is_ascii_alphabetic());
                self.nodes(&element.children, style);
                entries.push(Entry {
                    level,
                    start: digits.or(letter.then_some(1)),
                    task: None,
                    blocks: self.paragraph().map(Block::Paragraph).into_iter().collect(),
                });
                continue;
            }
            if !entries.is_empty() {
                if let Node::Text(range) = node
                    && self.text[range.clone()].trim().is_empty()
                {
                    continue;
                }
                self.out.extend(nested(std::mem::take(&mut entries)));
            }
            match node {
                Node::Text(range) => self.said(&entities(&self.text[range.clone()]), style),
                Node::Element(element) => self.element(element, style),
            }
        }
        self.out.extend(nested(entries));
    }

    fn put(&mut self, what: What, style: Style) {
        let link = self.link.clone();
        self.runs.push(Run { what, style, link });
    }

    fn said(&mut self, text: &str, style: Style) {
        if !text.trim().is_empty() && !self.ahead.is_empty() && self.runs.is_empty() {
            // They were for these words, unless this is a heading.
            self.ahead.push(String::new());
        }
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
        let hidden = element.get("style").unwrap_or("").replace(' ', "");
        let running = matches!(element.get("title"), Some("footer" | "header")) && name == "div";
        if ignored(element)
            || running
            || self.apart.iter().any(|e| std::ptr::eq(element, *e))
            || is_for(element, &["mw-cite-backlink", "mw-editsection"])
            || hidden.contains("display:none")
            || element.get("aria-hidden") == Some("true") && name != "img"
        {
            return;
        }
        if let Some(id) = element
            .get("id")
            .or(element.get("name").filter(|_| name == "a"))
        {
            self.ahead.push(id.to_owned());
        }
        if name == "a"
            && let Some(to) = element
                .get("href")
                .and_then(|h| h.split_once('#'))
                .map(|h| h.1)
        {
            // From the text to its note, and from there back.
            if let Some(at) = self.notes.iter().position(|n| n.iter().any(|n| n == to)) {
                return self.runs.push(Run {
                    what: What::Note(at + 1),
                    style: Style::default(),
                    link: None,
                });
            }
            let class = element.get("class").unwrap_or("");
            if class.contains("back") || class.contains("notesym") || is_for(element, &["backlink"])
            {
                return;
            }
        }
        if let Some(mut inner) = styled(name, &get, style) {
            let before = self.link.clone();
            if name == "a"
                && let Some(to) = element.get("href")
                && !to.trim_start().to_lowercase().starts_with("javascript:")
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
                // Pages that load pictures late have the real one elsewhere.
                let url = element.get("data-src").or(element.get("src"));
                let url = url.unwrap_or("").to_owned();
                if element.get("width") == Some("1") {
                    return;
                }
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
                let names = std::mem::take(&mut self.ahead);
                let from = names
                    .iter()
                    .rposition(String::is_empty)
                    .map_or(0, |i| i + 1);
                self.nodes(&element.children, style);
                let within = std::mem::take(&mut self.ahead);
                if let Some(mut runs) = self.paragraph() {
                    let words = super::words(&runs);
                    let names = names[from..].iter().chain(&within);
                    for name in names.filter(|n| !n.is_empty()) {
                        self.names.insert(name.clone(), words.clone());
                    }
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
            "div" | "aside" if self.callout(element, style) => {}
            "blockquote" => {
                let inside = self.inside(element, style);
                if !inside.is_empty() {
                    self.out.push(Block::Quote(inside));
                }
            }
            "ul" | "ol" | "menu" => {
                self.flush();
                let first = element.elements().next().and_then(|e| e.get("value"));
                let start = element.get("start").or(first).and_then(|s| s.parse().ok());
                let mut list = List {
                    start: (name == "ol").then(|| start.unwrap_or(1)),
                    tight: true,
                    items: Vec::new(),
                };
                for child in element.elements() {
                    if child.name != "li" {
                        // Lists right in lists belong to the item before, which can be in
                        // the list before.
                        let before = std::mem::take(&mut self.out);
                        self.element(child, style);
                        self.flush();
                        let within = std::mem::replace(&mut self.out, before);
                        let items = match (list.items.is_empty(), self.out.last_mut()) {
                            (true, Some(Block::List(last))) => &mut last.items,
                            _ => &mut list.items,
                        };
                        match items.last_mut() {
                            Some(item) => item.blocks.extend(within),
                            None => self.out.extend(within),
                        }
                        continue;
                    }
                    let mut blocks = self.inside(child, style);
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
                    // Google's documents have every item in a paragraph.
                    let loose = child
                        .elements()
                        .any(|e| e.name == "p" && e.get("role").is_none());
                    let loose = loose && !self.office;
                    list.tight &= !loose && paragraphs.count() < 2;
                    list.items.push(Item { task, blocks });
                }
                if list.items.is_empty() {
                    return;
                }
                // Word processors break lists up, and go on with them.
                if let Some(Block::List(last)) = self.out.last_mut()
                    && last.start.map(|s| s + last.items.len() as u64) == list.start
                {
                    last.items.append(&mut list.items);
                    last.tight &= list.tight;
                } else {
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

    /// A callout as GitHub shows them, and annie's own pages. False if it is none.
    fn callout(&mut self, element: &Element, style: Style) -> bool {
        let class = element.get("class").unwrap_or("").to_lowercase();
        let mut names = class.split_whitespace();
        if !names.any(|n| matches!(n, "callout" | "markdown-alert" | "admonition")) {
            return false;
        }
        let all = crate::page::Callout::ALL;
        let named = |c: &crate::page::Callout| {
            let name = c.name().to_lowercase();
            class.split([' ', '-']).any(|n| n == name)
        };
        let Some(callout) = all.into_iter().find(named) else {
            return false;
        };
        let mut blocks = self.inside(element, style);
        let first = element.elements().next();
        let titled = first.is_some_and(|e| e.get("class").is_some_and(|c| c.contains("title")));
        let title = match blocks.first() {
            Some(Block::Paragraph(_)) if titled => match blocks.remove(0) {
                Block::Paragraph(runs) => runs,
                _ => Vec::new(),
            },
            _ => vec![Run::text(crate::page::named(callout.name()))],
        };
        self.out.push(Block::Callout(callout, title, blocks));
        true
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
        let mut only = Vec::new();
        for row in all {
            let mut cells = Vec::new();
            for cell in row.elements().filter(|e| matches!(&*e.name, "td" | "th")) {
                let mut runs = Vec::new();
                only = self.inside(cell, style);
                for (i, block) in only.iter().cloned().enumerate() {
                    if i > 0 {
                        runs.push(Run {
                            what: What::Break,
                            style,
                            link: None,
                        });
                    }
                    lined(block, &mut runs);
                }
                if cell.name == "th" || table.rows.is_empty() {
                    super::unbold(&mut runs);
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
            return self.out.extend(only);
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
