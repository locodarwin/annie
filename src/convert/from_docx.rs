//! From Word's documents.

use std::collections::HashMap;
use std::rc::Rc;

use super::{
    Block, Doc, Entry, Gather, KEPT, Media, Picture, Run, Said, Style, Table, What, relink, tidy,
    trimmed, unbold,
};
use crate::flate::Unzip;
use crate::markup::{self, Element, Node};
use crate::md::{Align, entities};

/// A file in the archive, with what its links lead to.
struct Part {
    text: String,
    leads: HashMap<String, String>,
}

/// What stands before an item of a list.
#[derive(Clone, Copy, Default)]
struct Sign {
    start: Option<u64>,
    task: Option<bool>,
    /// Nothing does: it goes on with the item before.
    none: bool,
}

/// What a style changes; the rest is from the one it is based on.
#[derive(Default)]
struct Known {
    name: String,
    based: Option<String>,
    bold: Option<bool>,
    italic: Option<bool>,
    strike: Option<bool>,
    code: bool,
    level: Option<u8>,
    list: Option<(String, usize)>,
}

#[derive(Default)]
struct Field {
    said: String,
    link: Option<Rc<str>>,
    /// What it shows has begun.
    shows: bool,
}

struct Reader<'a> {
    zip: &'a Unzip<'a>,
    styles: HashMap<String, Known>,
    /// How each list numbers each of its levels: from what, or not at all.
    lists: HashMap<(String, usize), Sign>,
    fields: Vec<Field>,
    /// The footnotes by the names they have in the file, in the order they are used.
    notes: Vec<String>,
    /// The headings that links in the document lead to.
    names: HashMap<String, String>,
    pictures: HashMap<String, Option<Rc<Media>>>,
}

/// Whether a switch is on.
fn on(element: Option<&Element>) -> Option<bool> {
    let off = |v: &str| matches!(v, "0" | "false" | "off" | "none");
    element.map(|e| !e.get("w:val").is_some_and(off))
}

fn child<'e>(element: &'e Element, name: &str) -> Option<&'e Element> {
    element.elements().find(|e| e.name == name)
}

fn value<'e>(element: &'e Element, name: &str) -> Option<&'e str> {
    child(element, name)?.get("w:val")
}

/// An element however deep in another.
fn deep<'e>(element: &'e Element, names: &[&str]) -> Option<&'e Element> {
    element
        .elements()
        .find_map(|e| match names.contains(&e.name.as_str()) {
            true => Some(e),
            false => deep(e, names),
        })
}

fn mono(properties: &Element) -> bool {
    let font = child(properties, "w:rfonts").and_then(|f| f.get("w:ascii"));
    font.is_some_and(super::is_mono)
}

fn list_of(properties: &Element) -> Option<(String, usize)> {
    let list = child(properties, "w:numpr")?;
    let level = value(list, "w:ilvl").and_then(|l| l.parse().ok());
    Some((value(list, "w:numid")?.to_owned(), level.unwrap_or(0)))
}

pub fn read(data: &[u8]) -> Option<Doc> {
    let zip = Unzip::new(data)?;
    let part = |name: &str| {
        let text = zip.text(name)?;
        let (folder, file) = name.rsplit_once('/').unwrap_or(("", name));
        let mut leads = HashMap::new();
        if let Some(rels) = zip.text(&format!("{folder}/_rels/{file}.rels")) {
            let nodes = markup::xml(&rels);
            for lead in markup::elements(&nodes).flat_map(Element::elements) {
                if let (Some(id), Some(to)) = (lead.get("id"), lead.get("target")) {
                    leads.insert(id.to_owned(), to.to_owned());
                }
            }
        }
        Some(Part { text, leads })
    };
    let main = part("word/document.xml")?;
    let mut reader = Reader {
        zip: &zip,
        styles: HashMap::new(),
        lists: HashMap::new(),
        fields: Vec::new(),
        notes: Vec::new(),
        names: HashMap::new(),
        pictures: HashMap::new(),
    };
    if let Some(text) = zip.text("word/styles.xml") {
        reader.read_styles(&markup::xml(&text));
    }
    if let Some(text) = zip.text("word/numbering.xml") {
        reader.read_lists(&markup::xml(&text));
    }
    let nodes = markup::xml(&main.text);
    let body = markup::elements(&nodes).find(|e| e.name == "w:document");
    let body = body.and_then(|d| child(d, "w:body"))?;
    let mut doc = Doc {
        blocks: reader.blocks(&main, &body.children),
        ..Doc::default()
    };
    // Notes can have notes of their own, in theory.
    let notes = [
        ("w:footnote", "word/footnotes.xml"),
        ("w:endnote", "word/endnotes.xml"),
    ];
    let notes = notes.map(|(name, file)| (name, part(file)));
    let mut at = 0;
    while let Some(id) = reader.notes.get(at).cloned() {
        let mut found = Vec::new();
        for (name, part) in &notes {
            let Some((id, part)) = id.strip_prefix(name).zip(part.as_ref()) else {
                continue;
            };
            let nodes = markup::xml(&part.text);
            let mut all = markup::elements(&nodes).flat_map(Element::elements);
            if let Some(note) = all.find(|e| e.get("w:id") == Some(id)) {
                found = reader.blocks(part, &note.children);
            }
        }
        doc.notes.push(found);
        at += 1;
    }
    relink(&mut doc, &reader.names);
    Some(doc)
}

/// The level of a list that an element is about, and what stands before the items there.
fn level_of(l: &Element) -> (Option<&str>, Sign) {
    let number = !matches!(value(l, "w:numfmt"), Some("bullet" | "none"));
    let start = value(l, "w:start").and_then(|s| s.parse().ok());
    let shown = value(l, "w:lvltext").unwrap_or("•");
    let sign = Sign {
        start: number.then_some(start.unwrap_or(1)),
        task: match shown {
            "☐" => Some(false),
            "☑" | "☒" => Some(true),
            _ => None,
        },
        none: shown.trim().is_empty(),
    };
    (l.get("w:ilvl"), sign)
}

impl Reader<'_> {
    fn read_styles(&mut self, nodes: &[Node]) {
        for style in markup::elements(nodes).flat_map(Element::elements) {
            let Some(id) = style.get("w:styleid").filter(|_| style.name == "w:style") else {
                continue;
            };
            let mut known = Known {
                name: value(style, "w:name").unwrap_or(id).to_lowercase(),
                based: value(style, "w:basedon").map(str::to_owned),
                ..Known::default()
            };
            if let Some(look) = child(style, "w:rpr") {
                known.bold = on(child(look, "w:b"));
                known.italic = on(child(look, "w:i"));
                known.strike = on(child(look, "w:strike"));
                known.code = mono(look);
            }
            if let Some(place) = child(style, "w:ppr") {
                let level = value(place, "w:outlinelvl").and_then(|l| l.parse::<u8>().ok());
                known.level = level.filter(|l| *l < 9);
                known.list = list_of(place);
            }
            self.styles.insert(id.to_owned(), known);
        }
    }

    fn read_lists(&mut self, nodes: &[Node]) {
        let mut kinds = HashMap::new();
        for list in markup::elements(nodes).flat_map(Element::elements) {
            if list.name == "w:abstractnum" {
                let levels = list.elements().filter(|e| e.name == "w:lvl");
                let levels: Vec<_> = levels.map(level_of).collect();
                kinds.insert(list.get("w:abstractnumid"), levels);
            } else if list.name == "w:num"
                && let Some(levels) = kinds.get(&value(list, "w:abstractnumid"))
            {
                let id = list.get("w:numid").unwrap_or("");
                for (level, sign) in levels {
                    let at = level.and_then(|l| l.parse().ok()).unwrap_or(0);
                    let other = list
                        .elements()
                        .find(|e| e.name == "w:lvloverride" && e.get("w:ilvl") == *level);
                    let other = other.and_then(|o| value(o, "w:startoverride"));
                    let other = other.and_then(|s| s.parse().ok());
                    let start = sign.start.map(|s| other.unwrap_or(s));
                    let own = list.elements().filter(|e| e.get("w:ilvl") == *level);
                    let own = own.filter_map(|o| child(o, "w:lvl")).map(level_of).next();
                    let sign = match own {
                        Some((_, sign)) => sign,
                        None => Sign { start, ..*sign },
                    };
                    self.lists.insert((id.to_owned(), at), sign);
                }
            }
        }
    }

    /// A style and those it is based on.
    fn chain(&self, id: Option<&str>) -> Vec<&Known> {
        let mut out: Vec<&Known> = Vec::new();
        let mut next = id;
        while let Some(known) = next.and_then(|id| self.styles.get(id)) {
            out.push(known);
            next = known.based.as_deref().filter(|_| out.len() < 12);
        }
        out
    }

    /// The look of a style, on top of the one around it.
    fn styled(&self, id: Option<&str>, mut style: Style) -> Style {
        let chain = self.chain(id);
        let first = |of: fn(&Known) -> Option<bool>| chain.iter().find_map(|k| of(k));
        style.bold = first(|k| k.bold).unwrap_or(style.bold);
        style.italic = first(|k| k.italic).unwrap_or(style.italic);
        style.strike = first(|k| k.strike).unwrap_or(style.strike);
        style.code |= chain.iter().any(|k| k.code);
        style
    }

    fn blocks(&mut self, part: &Part, nodes: &[Node]) -> Vec<Block> {
        let mut gather = Gather::default();
        self.gather(part, nodes, &mut gather);
        gather.done()
    }

    fn gather(&mut self, part: &Part, nodes: &[Node], out: &mut Gather) {
        for element in markup::elements(nodes) {
            match element.name.as_str() {
                "w:p" => self.paragraph(part, element, out),
                "w:tbl" => {
                    if let Some(block) = self.table(part, element) {
                        out.put(Said::Block(block));
                    }
                }
                "w:sdt" | "w:sdtcontent" | "w:ins" | "w:customxml" | "w:smarttag" => {
                    self.gather(part, &element.children, out)
                }
                _ => {}
            }
        }
    }

    fn paragraph(&mut self, part: &Part, element: &Element, out: &mut Gather) {
        let place = child(element, "w:ppr");
        let style = place.and_then(|p| value(p, "w:pstyle"));
        let chain = self.chain(style);
        let name = chain.first().map_or(String::new(), |k| k.name.clone());
        // A table of contents is made anew where it is wanted.
        if name.starts_with("toc ") || name == "toc heading" || name == "table of figures" {
            return;
        }
        let own = place
            .and_then(|p| value(p, "w:outlinelvl"))
            .and_then(|l| l.parse().ok());
        let named = chain.iter().find_map(|k| {
            let level = k.name.strip_prefix("heading ")?;
            level.trim().parse::<u8>().ok()
        });
        let level = match name.as_str() {
            "title" => Some(1),
            _ => named.or_else(|| {
                let level = own.or_else(|| chain.iter().find_map(|k| k.level));
                level.filter(|l| *l < 9).map(|l| l + 1)
            }),
        };
        let list = place.and_then(list_of);
        let list = list.or_else(|| chain.iter().find_map(|k| k.list.clone()));
        let list = list.filter(|l| l.0 != "0");
        let is = |what: &[&str]| {
            what.iter()
                .any(|w| chain.iter().any(|k| k.name.contains(w)))
        };
        let quote = is(&["quote", "quotation", "block text"]);
        let code = is(&["code", "preformatted", "source", "listing"]) && !is(&["char"]);
        let base = match level.is_some() || quote || code {
            true => Style::default(),
            false => self.styled(style, Style::default()),
        };
        let mut runs = Vec::new();
        let mut others = Vec::new();
        self.runs(part, &element.children, base, None, &mut runs, &mut others);
        let text = || super::words(&runs);
        let whole = |r: &Run| match &r.what {
            What::Text(text) => r.style.code || text.trim().is_empty(),
            What::Break => true,
            _ => false,
        };
        if level.is_none() && list.is_none() && (code || runs.iter().any(|r| r.style.code)) {
            let line = |r: &Run| match &r.what {
                What::Text(text) => text.clone(),
                What::Break => "\n".into(),
                _ => String::new(),
            };
            if code || runs.iter().all(whole) {
                let all: String = runs.iter().map(line).collect();
                return out.put(Said::Code(all));
            }
        }
        if text().trim().is_empty() && !runs.iter().any(|r| matches!(r.what, What::Picture(_))) {
            // Words that go on in the next paragraph of code have an empty one between.
            let line = place.and_then(|p| child(p, "w:pbdr"));
            let line = line.and_then(|b| child(b, "w:bottom").or_else(|| child(b, "w:top")));
            if line.is_some() {
                out.put(Said::Block(Block::Rule));
            }
        } else if let Some(level) = level {
            let mut runs = trimmed(runs);
            unbold(&mut runs);
            for mark in element.elements().filter(|e| e.name == "w:bookmarkstart") {
                if let Some(name) = mark.get("w:name") {
                    self.names.insert(name.to_owned(), super::words(&runs));
                }
            }
            out.put(Said::Block(Block::Heading(level.min(6), tidy(runs))));
        } else if let Some((id, level)) = list {
            let mut runs = trimmed(runs);
            let sign = self.lists.get(&(id, level)).copied().unwrap_or_default();
            if sign.none {
                return out.put(Said::More(Block::Paragraph(runs)));
            }
            out.put(Said::Item(Entry {
                level,
                start: sign.start,
                task: sign.task.or_else(|| super::ticked(&mut runs)),
                blocks: vec![Block::Paragraph(runs)],
            }));
        } else {
            let runs = trimmed(runs);
            let indent = place.and_then(|p| child(p, "w:ind"));
            let indent = indent.and_then(|i| i.get("w:left").or_else(|| i.get("w:start")));
            let indent: i32 = indent.and_then(|i| i.parse().ok()).unwrap_or(0);
            let block = Block::Paragraph(runs);
            out.put(match quote {
                true => Said::Quote(Box::new(Said::Block(block))),
                false if indent >= 300 => Said::More(block),
                false => Said::Block(block),
            });
        }
        for block in others {
            out.put(Said::Block(block));
        }
    }

    fn runs(
        &mut self,
        part: &Part,
        nodes: &[Node],
        style: Style,
        link: Option<Rc<str>>,
        out: &mut Vec<Run>,
        others: &mut Vec<Block>,
    ) {
        for element in markup::elements(nodes) {
            match element.name.as_str() {
                "w:r" => {
                    let mut style = style;
                    if let Some(look) = child(element, "w:rpr") {
                        style = self.styled(value(look, "w:rstyle"), style);
                        let has = |name: &str| on(child(look, name));
                        style.bold = has("w:b").unwrap_or(style.bold);
                        style.italic = has("w:i").unwrap_or(style.italic);
                        let strike = has("w:strike").or(has("w:dstrike"));
                        style.strike = strike.unwrap_or(style.strike);
                        style.under = has("w:u").unwrap_or(false);
                        style.mark = has("w:highlight").unwrap_or(false);
                        style.code |= mono(look);
                        match value(look, "w:vertalign") {
                            Some("superscript") => style.sup = true,
                            Some("subscript") => style.sub = true,
                            _ => {
                                let up = value(look, "w:position").and_then(|p| p.parse().ok());
                                let up: i32 = up.unwrap_or(0);
                                (style.sup, style.sub) = (up > 0, up < 0);
                            }
                        }
                        if has("w:vanish") == Some(true) {
                            continue;
                        }
                    }
                    let field = self.fields.iter().rev().find_map(|f| f.link.clone());
                    let link = link.clone().or(field);
                    self.run(part, element, style, link, out, others);
                }
                "w:hyperlink" => {
                    let to = element.get("r:id").and_then(|id| part.leads.get(id));
                    let place = element.get("w:anchor");
                    let to = match (to, place) {
                        (Some(to), Some(place)) => Some(format!("{to}#{place}")),
                        (Some(to), None) => Some(to.clone()),
                        (None, place) => place.map(|p| format!("#{p}")),
                    };
                    let to = to.map(Rc::from).or(link.clone());
                    self.runs(part, &element.children, style, to, out, others);
                }
                "w:fldsimple" => {
                    let to = element.get("w:instr").and_then(leads_to).or(link.clone());
                    self.runs(part, &element.children, style, to, out, others);
                }
                "w:sdt" => {
                    let link = link.clone();
                    let content = child(element, "w:sdtcontent");
                    let content = content.map_or(&[][..], |c| &c.children);
                    self.runs(part, content, style, link, out, others);
                }
                "w:ins" | "w:smarttag" | "w:customxml" | "w:moveto" | "w:bdo" | "w:dir" => {
                    self.runs(part, &element.children, style, link.clone(), out, others)
                }
                "m:omath" | "m:omathpara" => {
                    let mut text = String::new();
                    words(&part.text, element, "m:t", &mut text);
                    let link = link.clone();
                    let what = What::Text(text);
                    out.push(Run { what, style, link });
                }
                _ => {}
            }
        }
    }

    fn run(
        &mut self,
        part: &Part,
        run: &Element,
        style: Style,
        link: Option<Rc<str>>,
        out: &mut Vec<Run>,
        others: &mut Vec<Block>,
    ) {
        // Links are underlined as it is.
        let style = Style {
            under: style.under && link.is_none(),
            ..style
        };
        for element in run.elements() {
            let text = || {
                let mut text = String::new();
                for node in &element.children {
                    if let Node::Text(range) = node {
                        text += &entities(&part.text[range.clone()]);
                    }
                }
                text
            };
            let what = match element.name.as_str() {
                "w:fldchar" => {
                    match element.get("w:fldchartype") {
                        Some("begin") => self.fields.push(Field::default()),
                        Some("separate") => {
                            if let Some(field) = self.fields.last_mut() {
                                field.link = leads_to(&field.said);
                                field.shows = true;
                            }
                        }
                        _ => drop(self.fields.pop()),
                    }
                    continue;
                }
                "w:instrtext" => {
                    if let Some(field) = self.fields.last_mut() {
                        field.said += &text();
                    }
                    continue;
                }
                _ if self.fields.last().is_some_and(|f| !f.shows) => continue,
                "w:t" => What::Text(text()),
                "w:tab" => What::Text(if style.code { "    " } else { " " }.into()),
                "w:br" | "w:cr" => match element.get("w:type") {
                    Some("page" | "column") => continue,
                    _ => What::Break,
                },
                "w:nobreakhyphen" => What::Text("-".into()),
                "w:sym" => {
                    let code = element
                        .get("w:char")
                        .and_then(|c| u32::from_str_radix(c, 16).ok());
                    What::Text(match code.map(|c| c & 0xFFF) {
                        Some(0xFC | 0xFE) => "☑".into(),
                        Some(0xA8 | 0x6F | 0xA3) => "☐".into(),
                        Some(0xE0) => "→".into(),
                        Some(0xDF) => "←".into(),
                        Some(0x4A) => "☺".into(),
                        _ => "•".into(),
                    })
                }
                "w:footnotereference" | "w:endnotereference" => {
                    let kind = element.name.trim_end_matches("reference");
                    let name = format!("{kind}{}", element.get("w:id").unwrap_or(""));
                    let at = self.notes.iter().position(|n| *n == name);
                    What::Note(
                        1 + at.unwrap_or_else(|| {
                            self.notes.push(name);
                            self.notes.len() - 1
                        }),
                    )
                }
                "w:drawing" | "w:pict" | "w:object" | "mc:alternatecontent" => {
                    // The same is there twice, for older programs too.
                    let element = child(element, "mc:choice").unwrap_or(element);
                    let line = deep(element, &["v:rect"]).and_then(|r| r.get("o:hr"));
                    if line.is_some_and(|l| l != "f") {
                        others.push(Block::Rule);
                    }
                    if let Some(inside) = deep(element, &["w:txbxcontent"]) {
                        others.extend(self.blocks(part, &inside.children));
                    }
                    match self.picture(part, element) {
                        Some(picture) => What::Picture(picture),
                        None => continue,
                    }
                }
                _ => continue,
            };
            let style = match what {
                What::Note(_) => Style::default(),
                _ => style,
            };
            let link = link.clone();
            out.push(Run { what, style, link });
        }
    }

    fn picture(&mut self, part: &Part, element: &Element) -> Option<Picture> {
        let found = deep(element, &["a:blip", "v:imagedata"])?;
        let id = ["r:embed", "r:id", "r:link"]
            .iter()
            .find_map(|n| found.get(n))?;
        let to = part.leads.get(id)?;
        let name = match to.strip_prefix('/') {
            Some(whole) => whole.to_owned(),
            None => format!("word/{to}"),
        };
        let zip = self.zip;
        let media = self.pictures.entry(name.clone()).or_insert_with(|| {
            let media = Media::new(zip.read(&name)?)?;
            Some(Rc::new(media))
        });
        let about = deep(element, &["wp:docpr"]);
        let alt = about.and_then(|a| a.get("descr")).unwrap_or("");
        let wide = deep(element, &["wp:extent"]).and_then(|e| e.get("cx")?.parse::<f32>().ok());
        Some(Picture {
            url: match media {
                Some(_) => format!("{KEPT}{name}"),
                None => to.clone(),
            },
            alt: alt.to_owned(),
            width: wide.map(|w| w / 9525.).filter(|w| *w >= 1.),
            media: media.clone(),
        })
    }

    fn table(&mut self, part: &Part, element: &Element) -> Option<Block> {
        let mut table = Table::default();
        let mut only = Vec::new();
        for row in element.elements().filter(|e| e.name == "w:tr") {
            let mut cells = Vec::new();
            let sdt = |e: &'_ Element| e.name == "w:tc";
            for cell in row.elements().filter(|e| sdt(e)) {
                let about = child(cell, "w:tcpr");
                let merged = about.and_then(|a| child(a, "w:vmerge"));
                let goes_on = merged.is_some_and(|m| m.get("w:val") != Some("restart"));
                let blocks = match goes_on {
                    true => Vec::new(),
                    false => self.blocks(part, &cell.children),
                };
                let paragraph = child(cell, "w:p").and_then(|p| child(p, "w:ppr"));
                let align = match paragraph.and_then(|p| value(p, "w:jc")) {
                    Some("center") => Align::Center,
                    Some("right" | "end") => Align::Right,
                    _ => Align::None,
                };
                let wide = about.and_then(|a| value(a, "w:gridspan")?.parse::<usize>().ok());
                super::put_cell(&mut table, &mut cells, &blocks, align, wide.unwrap_or(1));
                only = blocks;
            }
            if !cells.is_empty() {
                table.rows.push(cells);
            }
        }
        super::table_of(table, only)
    }
}

/// The text in all elements of a name.
fn words(text: &str, element: &Element, name: &str, out: &mut String) {
    for inner in element.elements() {
        if inner.name == name {
            for node in &inner.children {
                if let Node::Text(range) = node {
                    out.push_str(&entities(&text[range.clone()]));
                }
            }
        } else {
            words(text, inner, name, out);
        }
    }
}

/// Where a field leads that is a link.
pub fn leads_to(field: &str) -> Option<Rc<str>> {
    let rest = field.trim_start().strip_prefix("HYPERLINK")?;
    let mut parts = rest.split('"').skip(1).step_by(2);
    let place = rest.split('"').next().is_some_and(|b| b.contains("\\l"));
    let first = parts.next()?;
    Some(
        match (place, parts.next().filter(|_| rest.contains("\\l"))) {
            (true, _) => format!("#{first}").into(),
            (false, Some(place)) => format!("{first}#{place}").into(),
            (false, None) => first.into(),
        },
    )
}
