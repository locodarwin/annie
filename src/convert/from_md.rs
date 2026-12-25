//! From markdown, as annie understands it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::from_html::{self, styled};
use super::{Around, Block, Doc, Item, List, Picture, Run, Style, Table, What, tidy};
use crate::markup::Tag;
use crate::md::{self, Flow, Inline, Kind, Markdown, Span, cells, inlines};
use crate::page::{Callout, Field};
use crate::{diagram, embed, file, files};

pub fn read(text: &str, around: &Around) -> Doc {
    let markdown = Markdown::new(text);
    let mut doc = Doc::default();
    if let Some(front) = markdown.tops.first()
        && front.block.kind == Kind::FrontMatter
    {
        for line in text[front.start..front.start + front.block.src.end].lines() {
            if let Some(field) = Field::of(line) {
                let value = line[field.value].trim_matches(['"', '\'']);
                doc.fields
                    .push((line[field.name].to_lowercase(), value.to_owned()));
            }
        }
    }
    let notes = RefCell::default();
    let folder = around.path.and_then(Path::parent).unwrap_or(Path::new(""));
    let reader = Reader {
        text,
        markdown: &markdown,
        around,
        folder,
        above: vec![(
            around.path.map(Into::into).unwrap_or_default(),
            String::new(),
        )],
        notes: &notes,
        labels: RefCell::default(),
    };
    doc.blocks = reader.all(0..text.len());
    doc.notes = notes.take();
    let title = doc.fields.iter().find(|(name, _)| name == "title");
    let title = title.map(|(_, t)| t.clone()).filter(|t| !t.is_empty());
    let first = || super::headings(&doc.blocks).into_iter().next().map(|h| h.1);
    let name = || Some(around.path?.file_stem()?.to_string_lossy().into_owned());
    doc.title = title.or_else(first).or_else(name).unwrap_or_default();
    doc
}

struct Reader<'a> {
    text: &'a str,
    markdown: &'a Markdown,
    around: &'a Around<'a>,
    folder: &'a Path,
    /// What this is embedded in.
    above: Vec<(PathBuf, String)>,
    notes: &'a RefCell<Vec<Vec<Block>>>,
    /// The numbers of this document's footnotes.
    labels: RefCell<HashMap<String, usize>>,
}

impl Reader<'_> {
    fn all(&self, region: Range<usize>) -> Vec<Block> {
        let mut out = Vec::new();
        let first = self
            .markdown
            .tops
            .partition_point(|t| t.start < region.start);
        // Where what is in the middle begins, if a tag by itself began it.
        let mut middle = None;
        for top in &self.markdown.tops[first..] {
            if top.start >= region.end {
                break;
            }
            let own = self.text[top.start..top.start + top.block.src.end].trim();
            let html = top.block.kind == Kind::Html;
            let tag = Tag::read(own).filter(|t| html && t.len == own.len());
            match (tag, middle) {
                (Some(tag), None) if tag.get("align") == Some("center") => middle = Some(out.len()),
                (Some(tag), Some(from)) if tag.closes => {
                    let inside = out.split_off(from);
                    out.push(Block::Middle(inside));
                    middle = None;
                }
                _ => self.block(&top.block, top.start, &mut out),
            }
        }
        // A note can mention another, which then comes after it.
        let mut done: Vec<usize> = Vec::new();
        loop {
            let labels = self.labels.borrow();
            let next = labels.iter().find(|(_, n)| !done.contains(n));
            let Some((label, number)) = next.map(|(l, n)| (l.clone(), *n)) else {
                break;
            };
            drop(labels);
            done.push(number);
            if let Some((base, note)) = self.markdown.note(self.text, &label) {
                let note = self.blocks(&note.children, base);
                self.notes.borrow_mut()[number] = note;
            }
        }
        out
    }

    fn blocks(&self, blocks: &[md::Block], base: usize) -> Vec<Block> {
        let mut out = Vec::new();
        blocks.iter().for_each(|b| self.block(b, base, &mut out));
        out
    }

    fn flow(&self, lines: &[md::Line], base: usize) -> Vec<Run> {
        let flow = Flow::new(self.text, base, lines);
        self.runs(&inlines(&flow, &self.markdown.refs))
    }

    fn runs(&self, nodes: &[Inline]) -> Vec<Run> {
        let mut out = Vec::new();
        self.inlines(nodes, Style::default(), None, &mut out);
        tidy(out)
    }

    fn block(&self, block: &md::Block, base: usize, out: &mut Vec<Block>) {
        let source = |line: &md::Line| {
            " ".repeat(line.pad) + &self.text[base + line.src.start..base + line.src.end]
        };
        match &block.kind {
            Kind::Paragraph => {
                if let Some(embedded) = self.embedded(&block.lines, base) {
                    return out.extend(embedded);
                }
                out.push(Block::Paragraph(self.flow(&block.lines, base)))
            }
            Kind::Heading { level, underlined } => {
                let lines = &block.lines[..block.lines.len() - *underlined as usize];
                out.push(Block::Heading(*level, self.flow(lines, base)));
            }
            Kind::Rule => out.push(Block::Rule),
            Kind::Code { info, .. } => {
                let info = info
                    .as_ref()
                    .map(|i| &self.text[base + i.start..base + i.end]);
                let info = info.and_then(|i| i.split([' ', ',']).next()).unwrap_or("");
                let code: Vec<String> = block.code().iter().map(source).collect();
                let code = code.join("\n");
                if diagram::is_diagram(info)
                    && let Ok(drawing) = diagram::draw(&code, self.around.measure)
                {
                    return out.push(Block::Diagram(Rc::new(drawing), code));
                }
                out.push(Block::Code(info.to_owned(), code));
            }
            Kind::Html => {
                let html: Vec<String> = block.lines.iter().map(source).collect();
                let html = from_html::blocks(&html.join("\n"), self.around, self.folder);
                out.extend(html);
            }
            Kind::Quote => out.push(self.quote(block, base)),
            Kind::List { start, tight, .. } => {
                let items = block.children.iter().map(|item| Item {
                    task: match &item.kind {
                        Kind::Item { task, .. } => task.as_ref().map(|t| t.1),
                        _ => None,
                    },
                    blocks: self.blocks(&item.children, base),
                });
                out.push(Block::List(List {
                    start: *start,
                    tight: *tight,
                    items: items.collect(),
                }));
            }
            Kind::Table { aligns } => {
                let mut rows = Vec::new();
                for (_, line) in block.lines.iter().enumerate().filter(|(i, _)| *i != 1) {
                    let start = base + line.src.start;
                    let cells = cells(&self.text[start..base + line.src.end]);
                    let row = (0..aligns.len()).map(|i| {
                        let Some(cell) = cells.get(i) else {
                            return Vec::new();
                        };
                        let flow = Flow::cell(self.text, start + cell.start..start + cell.end);
                        self.runs(&inlines(&flow, &self.markdown.refs))
                    });
                    rows.push(row.collect());
                }
                out.push(Block::Table(Table {
                    aligns: aligns.clone(),
                    rows,
                }));
            }
            Kind::Item { .. } => out.extend(self.blocks(&block.children, base)),
            Kind::Definition | Kind::Footnote { .. } | Kind::FrontMatter => {}
        }
    }

    fn quote(&self, block: &md::Block, base: usize) -> Block {
        let first = block.children.first().filter(|b| b.kind == Kind::Paragraph);
        let source =
            |base: usize, line: &md::Line| &self.text[base + line.src.start..base + line.src.end];
        let title = first.and_then(|paragraph| {
            let line = &paragraph.lines[0];
            let (callout, len) = Callout::of(source(base, line))?;
            Some((callout, paragraph, line, len))
        });
        let Some((callout, paragraph, line, len)) = title else {
            return Block::Quote(self.blocks(&block.children, base));
        };
        let rest = &source(base, line)[len..];
        let from = base + line.src.end - rest.trim_start().len();
        let flow = Flow::cell(self.text, from..base + line.src.end);
        let mut title = self.runs(&inlines(&flow, &self.markdown.refs));
        if super::words(&title).trim().is_empty() {
            let source = &source(base, line)[2..len];
            title = vec![Run::text(crate::page::named(
                source.trim_matches([']', '+', '-']),
            ))];
        }
        let mut inside = Vec::new();
        if paragraph.lines.len() > 1 {
            inside.push(Block::Paragraph(self.flow(&paragraph.lines[1..], base)));
        }
        inside.extend(self.blocks(&block.children[1..], base));
        Block::Callout(callout, title, inside)
    }

    /// The other documents that a paragraph shows, if that is all it does.
    fn embedded(&self, lines: &[md::Line], base: usize) -> Option<Vec<Block>> {
        let flow = Flow::new(self.text, base, lines);
        let nodes = inlines(&flow, &self.markdown.refs);
        let mut out = Vec::new();
        for node in &nodes {
            match &node.span {
                Span::Wiki {
                    target,
                    embed: true,
                } if embed::is_note(target) => out.extend(self.embed(target)?),
                Span::Break { .. } => {}
                Span::Text if self.text[node.src.clone()].trim().is_empty() => {}
                _ => return None,
            }
        }
        (!out.is_empty()).then_some(out)
    }

    fn embed(&self, target: &str) -> Option<Vec<Block>> {
        let (name, heading) = target.split_once('#').unwrap_or((target, ""));
        let path = match name.is_empty() {
            true => self.above.last()?.0.clone(),
            false => files::lead(name, self.folder, self.around.home)?,
        };
        let here = (path.clone(), md::anchor(&file::from_link(heading)));
        if self.above.contains(&here) || self.above.len() > 4 {
            return None;
        }
        let (text, _) = file::read(&path).ok()?;
        let kind = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !crate::document::is_markdown(kind) && crate::code::is_known(kind) {
            return Some(vec![Block::Code(kind.into(), text.trim_end().into())]);
        }
        let markdown = Markdown::new(&text);
        let region = embed::section(&text, &markdown, heading)?;
        let mut above = self.above.clone();
        above.push(here);
        let reader = Reader {
            text: &text,
            markdown: &markdown,
            around: self.around,
            folder: path.parent().unwrap_or(Path::new("")),
            above,
            notes: self.notes,
            labels: RefCell::default(),
        };
        Some(vec![Block::Quote(reader.all(region))])
    }

    fn picture(&self, url: &str, alt: &str, width: Option<f32>) -> What {
        let (alt, width) = match alt.rsplit_once('|') {
            Some((rest, wide)) if width.is_none() && wide.trim().parse::<f32>().is_ok() => {
                (rest, wide.trim().parse().ok())
            }
            _ => (alt, width),
        };
        What::Picture(Picture {
            url: url.to_owned(),
            alt: alt.to_owned(),
            width,
            media: self.around.media(url, self.folder),
        })
    }

    fn inlines(&self, nodes: &[Inline], style: Style, link: Option<&Rc<str>>, out: &mut Vec<Run>) {
        let mut at = 0;
        while let Some(node) = nodes.get(at) {
            at += 1;
            if node.span == Span::Html
                && let Some(after) = self.tagged(&nodes[at - 1..], style, link, out)
            {
                at += after - 1;
                continue;
            }
            self.inline(node, style, link, out);
        }
    }

    /// What is between a tag and the one that closes it, and how many that were.
    fn tagged(
        &self,
        nodes: &[Inline],
        style: Style,
        link: Option<&Rc<str>>,
        out: &mut Vec<Run>,
    ) -> Option<usize> {
        let tag = |node: &Inline| {
            let html = node.span == Span::Html;
            html.then(|| Tag::read(&self.text[node.src.clone()]))
                .flatten()
        };
        let first = tag(&nodes[0]).filter(|t| !t.closes && !t.alone)?;
        let inner = styled(&first.name, &|name| first.get(name), style)?;
        let mut depth = 0;
        let end = nodes.iter().position(|n| {
            if let Some(other) = tag(n).filter(|t| t.name == first.name && !t.alone) {
                depth += if other.closes { -1 } else { 1 };
            }
            depth == 0
        })?;
        let to = first
            .get("href")
            .filter(|_| first.name == "a")
            .map(Rc::from);
        self.inlines(&nodes[1..end], inner, to.as_ref().or(link), out);
        Some(end + 1)
    }

    fn inline(&self, node: &Inline, style: Style, link: Option<&Rc<str>>, out: &mut Vec<Run>) {
        let mut put = |what: What, style: Style| {
            let link = link.cloned();
            out.push(Run { what, style, link })
        };
        let inside = |change: &dyn Fn(&mut Style), out: &mut Vec<Run>| {
            let mut style = style;
            change(&mut style);
            self.inlines(&node.children, style, link, out);
        };
        match &node.span {
            Span::Text => put(What::Text(self.text[node.src.clone()].to_owned()), style),
            Span::Instead(shown) => put(What::Text(shown.clone()), style),
            Span::Break { hard: true } => put(What::Break, style),
            Span::Break { hard: false } => put(What::Text(" ".into()), style),
            Span::Code | Span::Math { .. } => {
                let mut code = String::new();
                for piece in &node.children {
                    match piece.span {
                        Span::Text => code += &self.text[piece.src.clone()],
                        _ => code.push(' '),
                    }
                }
                put(
                    What::Text(code),
                    Style {
                        code: true,
                        ..style
                    },
                );
            }
            Span::Emphasis => inside(&|s| s.italic = true, out),
            Span::Strong => inside(&|s| s.bold = true, out),
            Span::Strike => inside(&|s| s.strike = true, out),
            Span::Link(target) => {
                let to: Rc<str> = target.url.as_str().into();
                self.inlines(&node.children, style, Some(&to), out);
            }
            Span::Auto(url) => out.push(Run {
                what: What::Text(self.text[node.open..node.close].to_owned()),
                style,
                link: Some(url.as_str().into()),
            }),
            Span::Image(target) => {
                let mut alt = String::new();
                crate::html::words(self.text, &node.children, &mut alt);
                put(self.picture(&target.url, &alt, None), style);
            }
            Span::Html => {
                let Some(tag) = Tag::read(&self.text[node.src.clone()]) else {
                    return;
                };
                match tag.name.as_str() {
                    "br" => put(What::Break, style),
                    "img" => {
                        let width = from_html::width(&|name| tag.get(name));
                        let (url, alt) = (tag.get("src").unwrap_or(""), tag.get("alt"));
                        put(self.picture(url, alt.unwrap_or(""), width), style);
                    }
                    _ => {}
                }
            }
            Span::Note(label) => {
                let mut labels = self.labels.borrow_mut();
                let number = *labels.entry(label.clone()).or_insert_with(|| {
                    let mut notes = self.notes.borrow_mut();
                    notes.push(Vec::new());
                    notes.len() - 1
                });
                put(What::Note(number + 1), style);
            }
            Span::Wiki {
                target,
                embed: true,
            } if !embed::is_note(target) => {
                let source = &self.text[node.src.clone()];
                let width = source.trim_end_matches(']').rsplit_once('|');
                let width = width.and_then(|(_, w)| w.trim().parse().ok());
                let lead = || files::lead(target, self.folder, self.around.home);
                let near = self.folder.join(file::from_link(target)).is_file();
                let url = match near {
                    true => target.clone(),
                    false => lead().map_or(target.clone(), |p| file::to_link(&p.to_string_lossy())),
                };
                put(self.picture(&url, "", width), style);
            }
            Span::Wiki { target, .. } => {
                let (name, place) = target.split_once('#').unwrap_or((target, ""));
                let file = match name.is_empty() {
                    true => String::new(),
                    false => match files::lead(name, self.folder, self.around.home) {
                        Some(path) => file::to_link(&files::between(self.folder, &path)),
                        None => name.to_owned(),
                    },
                };
                let place = match place.is_empty() {
                    true => String::new(),
                    false => format!("#{}", md::anchor(&file::from_link(place))),
                };
                let to: Rc<str> = format!("{file}{place}").into();
                self.inlines(&node.children, style, Some(&to), out);
            }
        }
    }
}
