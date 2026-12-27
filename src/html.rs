//! A document as HTML.

use std::collections::HashMap;

use std::path::Path;

use crate::md::{Align, Block, Flow, Inline, Kind, Line, Markdown, Span, cells, inlines};

/// The page's content alone, with any HTML in it left as it is.
pub fn plain(text: &str) -> String {
    let markdown = Markdown::new(text);
    let mut writer = Writer {
        text,
        markdown: &markdown,
        base: 0,
        out: String::new(),
        notes: Vec::new(),
        uses: HashMap::new(),
    };
    for top in &markdown.tops {
        writer.base = top.start;
        writer.block(&top.block, false);
    }
    writer.write_notes();
    writer.out
}

/// The same with pictures by where they are on this computer, for programs that don't know
/// what folder it is from.
pub fn placed(html: &str, folder: Option<&Path>) -> String {
    const PICTURE: &str = "<img src=\"";
    let mut out = String::with_capacity(html.len());
    let mut parts = html.split(PICTURE);
    out.push_str(parts.next().unwrap_or_default());
    for part in parts {
        out.push_str(PICTURE);
        let (link, _) = part.split_once('"').unwrap_or((part, ""));
        if let Some(folder) = folder
            && !link.contains(':')
            && !link.starts_with('#')
        {
            let path = folder.join(crate::file::from_link(&link.replace("&amp;", "&")));
            let path = path.to_string_lossy().replace('\\', "/");
            let slash = if path.starts_with('/') { "" } else { "/" };
            out.push_str("file://");
            out.push_str(slash);
            out.push_str(&crate::file::to_link(&path).replace('&', "&amp;"));
            out.push_str(&part[link.len()..]);
        } else {
            out.push_str(part);
        }
    }
    out
}

struct Writer<'a> {
    text: &'a str,
    markdown: &'a Markdown,
    /// Where the top-level block being written starts.
    base: usize,
    out: String,
    /// The footnotes, by their first use.
    notes: Vec<String>,
    uses: HashMap<String, usize>,
}

pub fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

/// An address as it goes in an attribute.
pub fn address(url: &str, out: &mut String) {
    for b in url.bytes() {
        match b {
            b'&' => out.push_str("&amp;"),
            b if b.is_ascii_alphanumeric() || b"-_.+!*(),%#@?=;:/$~'".contains(&b) => {
                out.push(b as char)
            }
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
}

impl Writer<'_> {
    fn line(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
    }

    fn raw(&self, line: &Line) -> String {
        let src = self.base + line.src.start..self.base + line.src.end;
        " ".repeat(line.pad) + &self.text[src]
    }

    fn flow(&mut self, lines: &[Line]) {
        let flow = Flow::new(self.text, self.base, lines);
        self.inlines(&inlines(&flow, &self.markdown.refs));
    }

    fn blocks(&mut self, blocks: &[Block], tight: bool) {
        for block in blocks {
            self.block(block, tight);
        }
    }

    fn block(&mut self, block: &Block, tight: bool) {
        match &block.kind {
            Kind::Paragraph if tight => self.flow(&block.lines),
            Kind::Paragraph => {
                self.line();
                self.out.push_str("<p>");
                self.flow(&block.lines);
                self.out.push_str("</p>\n");
            }
            Kind::Heading { level, underlined } => {
                self.line();
                self.out.push_str(&format!("<h{level}>"));
                self.flow(&block.lines[..block.lines.len() - *underlined as usize]);
                self.out.push_str(&format!("</h{level}>\n"));
            }
            Kind::Rule => {
                self.line();
                self.out.push_str("<hr />\n");
            }
            Kind::Code { info, .. } => {
                self.line();
                self.out.push_str("<pre><code");
                if let Some(info) = info {
                    let info = &self.text[self.base + info.start..self.base + info.end];
                    let info = crate::md::unescape(info);
                    if let Some(name) = info.split_whitespace().next() {
                        self.out.push_str(" class=\"language-");
                        escape(name, &mut self.out);
                        self.out.push('"');
                    }
                }
                self.out.push('>');
                for line in block.code() {
                    let line = self.raw(line);
                    escape(&line, &mut self.out);
                    self.out.push('\n');
                }
                self.out.push_str("</code></pre>\n");
            }
            Kind::Html => {
                self.line();
                for line in &block.lines {
                    let line = self.raw(line);
                    self.out.push_str(&line);
                    self.out.push('\n');
                }
            }
            Kind::Quote => {
                self.line();
                self.out.push_str("<blockquote>\n");
                self.blocks(&block.children, false);
                self.line();
                self.out.push_str("</blockquote>\n");
            }
            Kind::List { start, tight, .. } => {
                self.line();
                match start {
                    None => self.out.push_str("<ul>\n"),
                    Some(1) => self.out.push_str("<ol>\n"),
                    Some(n) => self.out.push_str(&format!("<ol start=\"{n}\">\n")),
                }
                self.blocks(&block.children, *tight);
                self.out.push_str(if start.is_some() {
                    "</ol>\n"
                } else {
                    "</ul>\n"
                });
            }
            Kind::Item { task, .. } => {
                self.line();
                self.out.push_str("<li>");
                let tick = |ticked: bool| match ticked {
                    true => "<input checked=\"\" disabled=\"\" type=\"checkbox\"> ",
                    false => "<input disabled=\"\" type=\"checkbox\"> ",
                };
                if let Some((_, ticked)) = task {
                    self.out.push_str(tick(*ticked));
                }
                self.blocks(&block.children, tight);
                self.out.push_str("</li>\n");
            }
            Kind::Table { aligns } => self.table(aligns, &block.lines),
            Kind::Definition | Kind::Footnote { .. } | Kind::FrontMatter => {}
        }
    }

    fn table(&mut self, aligns: &[Align], lines: &[Line]) {
        self.line();
        self.out.push_str("<table>\n<thead>\n");
        for (i, line) in lines.iter().enumerate() {
            if i == 1 {
                self.out.push_str("</thead>\n");
                if lines.len() > 2 {
                    self.out.push_str("<tbody>\n");
                }
                continue;
            }
            let cell = if i == 0 { "th" } else { "td" };
            let start = self.base + line.src.start;
            let cells = cells(&self.text[start..self.base + line.src.end]);
            self.out.push_str("<tr>\n");
            for (column, align) in aligns.iter().enumerate() {
                let side = match align {
                    Align::None => "",
                    Align::Left => " align=\"left\"",
                    Align::Center => " align=\"center\"",
                    Align::Right => " align=\"right\"",
                };
                self.out.push_str(&format!("<{cell}{side}>"));
                if let Some(range) = cells.get(column) {
                    let flow = Flow::cell(self.text, start + range.start..start + range.end);
                    self.inlines(&inlines(&flow, &self.markdown.refs));
                }
                self.out.push_str(&format!("</{cell}>\n"));
            }
            self.out.push_str("</tr>\n");
        }
        if lines.len() > 2 {
            self.out.push_str("</tbody>\n");
        }
        self.out.push_str("</table>\n");
    }

    fn inlines(&mut self, nodes: &[Inline]) {
        nodes.iter().for_each(|n| self.inline(n));
    }

    fn around(&mut self, tag: &str, nodes: &[Inline]) {
        self.out.push_str(&format!("<{tag}>"));
        self.inlines(nodes);
        self.out.push_str(&format!("</{tag}>"));
    }

    fn title(&mut self, title: &Option<String>) {
        if let Some(title) = title {
            self.out.push_str(" title=\"");
            escape(title, &mut self.out);
            self.out.push('"');
        }
    }

    fn inline(&mut self, node: &Inline) {
        match &node.span {
            Span::Text => escape(&self.text[node.src.clone()], &mut self.out),
            Span::Instead(shown) => escape(shown, &mut self.out),
            Span::Break { hard: true } => self.out.push_str("<br />\n"),
            Span::Break { hard: false } => self.out.push('\n'),
            Span::Code => {
                self.out.push_str("<code>");
                let code = &self.text[node.open..node.close];
                if !crate::colors::within(code, true).is_empty() {
                    // The square is a part of the text, so that it needs no style sheet.
                    self.out.push_str("<span style=\"color:");
                    escape(code, &mut self.out);
                    self.out.push_str("\">\u{25a0}</span> ");
                }
                self.code(&node.children);
                self.out.push_str("</code>");
            }
            Span::Math { display } => {
                self.out.push_str(match display {
                    true => "<code class=\"math display\">",
                    false => "<code class=\"math\">",
                });
                self.code(&node.children);
                self.out.push_str("</code>");
            }
            Span::Emphasis => self.around("em", &node.children),
            Span::Strong => self.around("strong", &node.children),
            Span::Strike => self.around("del", &node.children),
            Span::Link(target) => {
                self.out.push_str("<a href=\"");
                address(&target.url, &mut self.out);
                self.out.push('"');
                self.title(&target.title);
                self.out.push('>');
                self.inlines(&node.children);
                self.out.push_str("</a>");
            }
            Span::Image(target) => {
                self.out.push_str("<img src=\"");
                address(&target.url, &mut self.out);
                self.out.push_str("\" alt=\"");
                let mut alt = String::new();
                words(self.text, &node.children, &mut alt);
                escape(&alt, &mut self.out);
                self.out.push('"');
                self.title(&target.title);
                self.out.push_str(" />");
            }
            Span::Auto(url) => {
                self.out.push_str("<a href=\"");
                address(url, &mut self.out);
                self.out.push_str("\">");
                escape(&self.text[node.open..node.close], &mut self.out);
                self.out.push_str("</a>");
            }
            Span::Html => {
                for piece in &node.children {
                    match piece.span {
                        Span::Text => self.out.push_str(&self.text[piece.src.clone()]),
                        _ => self.out.push('\n'),
                    }
                }
            }
            Span::Note(label) => {
                let number = match self.notes.iter().position(|n| n == label) {
                    Some(i) => i + 1,
                    None => {
                        self.notes.push(label.clone());
                        self.notes.len()
                    }
                };
                let uses = self.uses.entry(label.clone()).or_default();
                *uses += 1;
                let id = match uses {
                    1 => format!("{number}"),
                    n => format!("{number}-{n}"),
                };
                self.out.push_str(&format!(
                    "<sup><a href=\"#fn-{number}\" id=\"fnref-{id}\">{number}</a></sup>"
                ));
            }
            Span::Wiki { target, .. } => {
                self.out.push_str("<a href=\"");
                address(target, &mut self.out);
                self.out.push_str("\">");
                self.inlines(&node.children);
                self.out.push_str("</a>");
            }
        }
    }

    fn code(&mut self, pieces: &[Inline]) {
        for piece in pieces {
            match piece.span {
                Span::Text => escape(&self.text[piece.src.clone()], &mut self.out),
                _ => self.out.push(' '),
            }
        }
    }

    fn write_notes(&mut self) {
        let mut at = 0;
        // A note can mention another, which then comes after it.
        while at < self.notes.len() {
            if at == 0 {
                self.line();
                self.out.push_str("<section class=\"footnotes\">\n<ol>\n");
            }
            let label = self.notes[at].clone();
            at += 1;
            self.out.push_str(&format!("<li id=\"fn-{at}\">\n"));
            let markdown = self.markdown;
            if let Some((base, note)) = markdown.note(self.text, &label) {
                self.base = base;
                self.blocks(&note.children, false);
            }
            self.line();
            self.out
                .push_str(&format!("<a href=\"#fnref-{at}\">↩</a></li>\n"));
        }
        if at > 0 {
            self.out.push_str("</ol>\n</section>\n");
        }
    }
}

/// Inlines as nothing but words.
pub fn words(text: &str, nodes: &[Inline], out: &mut String) {
    for node in nodes {
        match &node.span {
            Span::Text => out.push_str(&text[node.src.clone()]),
            Span::Instead(shown) => out.push_str(shown),
            Span::Break { .. } => out.push(' '),
            Span::Auto(_) => out.push_str(&text[node.open..node.close]),
            Span::Html | Span::Note(_) => {}
            _ => words(text, &node.children, out),
        }
    }
}
