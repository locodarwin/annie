//! To the format of LibreOffice and other word processors that isn't Word's.

use std::collections::HashMap;
use std::rc::Rc;

use super::{Anchors, Block, Doc, List, Media, Office, Run, Style, Table, What, columns, escaped};
use crate::flate::Zip;
use crate::html::address;
use crate::md::Align;

const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
const NAMES: &str = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" \
xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" \
xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" \
xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\" office:version=\"1.3\"";
const KIND: &str = "application/vnd.oasis.opendocument.text";

pub fn write(doc: &Doc, office: &Office) -> Vec<u8> {
    let mut anchors = Anchors::default();
    let names = super::headings(&doc.blocks).into_iter().enumerate();
    let names = names
        .map(|(i, (_, words))| (anchors.next(&words), i + 1))
        .collect();
    let mut writer = Writer {
        doc,
        office,
        out: String::new(),
        media: Vec::new(),
        styles: Vec::new(),
        automatic: String::new(),
        anchors: names,
        headings: 0,
        tables: 0,
        room: office.room(),
    };
    writer.blocks(&doc.blocks, "Text_20_body");
    let content = format!(
        "{HEAD}<office:document-content {NAMES}><office:automatic-styles>{}\
         </office:automatic-styles><office:body><office:text>{}</office:text></office:body>\
         </office:document-content>",
        writer.automatic, writer.out
    );
    let author = doc
        .fields
        .iter()
        .find(|f| f.0 == "author")
        .map_or("", |f| &f.1);
    let meta = format!(
        "{HEAD}<office:document-meta {NAMES}><office:meta><dc:title>{}</dc:title>\
         <meta:initial-creator>{}</meta:initial-creator><meta:creation-date>{}\
         </meta:creation-date></office:meta></office:document-meta>",
        escaped(&doc.title),
        escaped(author),
        super::when()
    );
    let mut files = String::new();
    for (i, media) in writer.media.iter().enumerate() {
        files += &format!(
            "<manifest:file-entry manifest:full-path=\"Pictures/{i}.{}\" \
             manifest:media-type=\"{}\"/>",
            media.kind,
            media.mime()
        );
    }
    let manifest = format!(
        "{HEAD}<manifest:manifest \
         xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" \
         manifest:version=\"1.3\"><manifest:file-entry manifest:full-path=\"/\" \
         manifest:version=\"1.3\" manifest:media-type=\"{KIND}\"/><manifest:file-entry \
         manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/>\
         <manifest:file-entry manifest:full-path=\"styles.xml\" manifest:media-type=\"text/xml\"/>\
         <manifest:file-entry manifest:full-path=\"meta.xml\" manifest:media-type=\"text/xml\"/>\
         {files}</manifest:manifest>"
    );
    let mut zip = Zip::default();
    zip.store("mimetype", KIND.as_bytes());
    zip.add("content.xml", content.as_bytes());
    zip.add("styles.xml", styles(office).as_bytes());
    zip.add("meta.xml", meta.as_bytes());
    zip.add("META-INF/manifest.xml", manifest.as_bytes());
    for (i, media) in writer.media.iter().enumerate() {
        zip.store(&format!("Pictures/{i}.{}", media.kind), &media.data);
    }
    zip.finish()
}

fn styles(office: &Office) -> String {
    let kind = &office.theme.kind;
    let font = |name: &Option<gpui::SharedString>, other: &str| {
        escaped(name.as_ref().map_or(other, |n| n))
    };
    let prose = font(&kind.font, "Liberation Sans");
    let heads = font(&kind.heading_font, &prose);
    let mono = font(&kind.code_font, "Liberation Mono");
    let grey = office.color(gpui::black().opacity(0.045));
    let line = office.color(gpui::black().opacity(0.25));
    let accent = office.color(office.theme.accent);
    let fonts = |name: &str| {
        format!(
            "fo:font-family=\"{name}\" style:font-family-asian=\"{name}\" style:font-family-complex=\"{name}\""
        )
    };
    let mut out = format!(
        "{HEAD}<office:document-styles {NAMES}><office:styles><style:default-style \
         style:family=\"paragraph\"><style:paragraph-properties fo:line-height=\"130%\" \
         style:tab-stop-distance=\"0.5in\"/><style:text-properties {} fo:font-size=\"11pt\" \
         fo:language=\"en\" fo:country=\"US\"/></style:default-style><style:style \
         style:name=\"Standard\" style:family=\"paragraph\"/>",
        fonts(&prose)
    );
    let mut style = |name: &str, shown: &str, more: &str, paragraph: &str, text: &str| {
        out += &format!(
            "<style:style style:name=\"{name}\" style:display-name=\"{shown}\" \
             style:family=\"paragraph\" style:parent-style-name=\"Standard\"{more}>\
             <style:paragraph-properties {paragraph}/><style:text-properties {text}/></style:style>"
        );
    };
    style(
        "Text_20_body",
        "Text body",
        "",
        "fo:margin-bottom=\"8pt\"",
        "",
    );
    for (i, size) in [20., 16., 13.5, 12., 11., 11.].iter().enumerate() {
        let level = i + 1;
        style(
            &format!("Heading_20_{level}"),
            &format!("Heading {level}"),
            &format!(
                " style:next-style-name=\"Text_20_body\" style:default-outline-level=\"{level}\""
            ),
            "fo:margin-top=\"16pt\" fo:margin-bottom=\"6pt\" fo:keep-with-next=\"always\" \
             fo:line-height=\"115%\"",
            &format!(
                "{} fo:font-size=\"{size}pt\" fo:font-weight=\"bold\"",
                fonts(&heads)
            ),
        );
    }
    style(
        "Quotations",
        "Quotations",
        "",
        &format!(
            "fo:margin-left=\"0.25in\" fo:margin-bottom=\"8pt\" fo:padding-left=\"0.12in\" \
             fo:border-left=\"2.2pt solid #{line}\""
        ),
        "fo:color=\"#505050\"",
    );
    style(
        "Preformatted_20_Text",
        "Preformatted Text",
        "",
        &format!(
            "fo:margin-bottom=\"10pt\" fo:padding=\"0.1in\" fo:background-color=\"#{grey}\" \
             fo:border=\"0.5pt solid #{grey}\" fo:line-height=\"120%\""
        ),
        &format!("{} fo:font-size=\"9.5pt\"", fonts(&mono)),
    );
    style(
        "Table_20_Contents",
        "Table Contents",
        "",
        "fo:margin-bottom=\"0pt\"",
        "",
    );
    style(
        "List_20_Contents",
        "List Contents",
        "",
        "fo:margin-bottom=\"3pt\"",
        "",
    );
    style(
        "Footnote",
        "Footnote",
        "",
        "fo:margin-bottom=\"2pt\" fo:line-height=\"100%\"",
        "fo:font-size=\"9.5pt\"",
    );
    style(
        "Footer",
        "Footer",
        "",
        "fo:text-align=\"center\"",
        "fo:font-size=\"9.5pt\" fo:color=\"#808080\"",
    );
    style(
        "Horizontal_20_Line",
        "Horizontal Line",
        "",
        "fo:margin-top=\"4pt\" fo:margin-bottom=\"14pt\" fo:border-bottom=\"1pt solid #c8c8c8\"",
        "fo:font-size=\"5pt\"",
    );
    let mut style = |name: &str, shown: &str, text: &str| {
        out += &format!(
            "<style:style style:name=\"{name}\" style:display-name=\"{shown}\" \
             style:family=\"text\"><style:text-properties {text}/></style:style>"
        );
    };
    style(
        "Internet_20_link",
        "Internet link",
        &format!(
            "fo:color=\"#{accent}\" style:text-underline-style=\"solid\" style:text-underline-width=\"auto\" style:text-underline-color=\"font-color\""
        ),
    );
    style(
        "Source_20_Text",
        "Source Text",
        &format!(
            "{} fo:font-size=\"10pt\" fo:background-color=\"#{grey}\"",
            fonts(&mono)
        ),
    );
    style("Footnote_20_Symbol", "Footnote Symbol", "");
    style(
        "Footnote_20_anchor",
        "Footnote anchor",
        "style:text-position=\"super 58%\"",
    );
    let kinds = [
        ("Bullets", ["•", "◦", "▪"]),
        ("Ticked", ["☑"; 3]),
        ("Unticked", ["☐"; 3]),
        ("Numbers", [""; 3]),
    ];
    for (name, bullets) in kinds {
        out += &format!("<text:list-style style:name=\"{name}\">");
        for level in 1..=10 {
            let room = format!(
                "<style:list-level-properties text:list-level-position-and-space-mode=\
                 \"label-alignment\"><style:list-level-label-alignment \
                 text:label-followed-by=\"listtab\" fo:text-indent=\"-0.25in\" \
                 fo:margin-left=\"{}in\"/></style:list-level-properties>",
                level as f32 * 0.25
            );
            out += &match name != "Numbers" {
                true => format!(
                    "<text:list-level-style-bullet text:level=\"{level}\" text:bullet-char=\"{}\">\
                     {room}</text:list-level-style-bullet>",
                    bullets[(level - 1) % 3]
                ),
                false => format!(
                    "<text:list-level-style-number text:level=\"{level}\" style:num-suffix=\".\" \
                     style:num-format=\"1\">{room}</text:list-level-style-number>"
                ),
            };
        }
        out += "</text:list-style>";
    }
    let paper = office.paper;
    out + &format!(
        "<text:notes-configuration text:note-class=\"footnote\" \
         text:citation-style-name=\"Footnote_20_Symbol\" \
         text:citation-body-style-name=\"Footnote_20_anchor\" style:num-format=\"1\" \
         text:start-value=\"0\" text:footnotes-position=\"page\"/></office:styles>\
         <office:automatic-styles><style:page-layout style:name=\"Page\">\
         <style:page-layout-properties fo:page-width=\"{}pt\" fo:page-height=\"{}pt\" \
         fo:margin=\"{}pt\"/><style:footer-style><style:header-footer-properties \
         fo:min-height=\"0.3in\" fo:margin-top=\"0.2in\"/></style:footer-style></style:page-layout>\
         </office:automatic-styles><office:master-styles><style:master-page \
         style:name=\"Standard\" style:page-layout-name=\"Page\"><style:footer><text:p \
         text:style-name=\"Footer\"><text:page-number text:select-page=\"current\">1\
         </text:page-number></text:p></style:footer></style:master-page></office:master-styles>\
         </office:document-styles>",
        paper.wide, paper.tall, paper.margin
    )
}

struct Writer<'a> {
    doc: &'a Doc,
    office: &'a Office<'a>,
    out: String,
    media: Vec<Rc<Media>>,
    /// What the styles made for this document are, by their number.
    styles: Vec<String>,
    automatic: String,
    anchors: HashMap<String, usize>,
    headings: usize,
    tables: usize,
    room: f32,
}

impl Writer<'_> {
    /// The name of a style that says this.
    fn style(&mut self, family: &str, parent: &str, properties: &str) -> String {
        let parent = match parent {
            "" => String::new(),
            parent => format!(" style:parent-style-name=\"{parent}\""),
        };
        let what = format!("style:family=\"{family}\"{parent}>{properties}</style:style>");
        if let Some(i) = self.styles.iter().position(|s| *s == what) {
            return format!("A{i}");
        }
        let name = format!("A{}", self.styles.len());
        self.automatic += &format!("<style:style style:name=\"{name}\" {what}");
        self.styles.push(what);
        name
    }

    fn blocks(&mut self, blocks: &[Block], style: &str) {
        blocks.iter().for_each(|b| self.block(b, style));
    }

    fn block(&mut self, block: &Block, style: &str) {
        match block {
            Block::Paragraph(runs) => {
                self.out += &format!("<text:p text:style-name=\"{style}\">");
                self.runs(runs);
                self.out += "</text:p>";
            }
            Block::Heading(level, runs) => {
                self.headings += 1;
                let (n, level) = (self.headings, level.min(&6));
                self.out += &format!(
                    "<text:h text:style-name=\"Heading_20_{level}\" text:outline-level=\"{level}\">\
                     <text:bookmark text:name=\"heading-{n}\"/>"
                );
                self.runs(runs);
                self.out += "</text:h>";
            }
            Block::Rule => self.out += "<text:p text:style-name=\"Horizontal_20_Line\"/>",
            Block::Code(language, text) => {
                self.out += "<text:p text:style-name=\"Preformatted_20_Text\">";
                for (i, line) in self.office.code(language, text).into_iter().enumerate() {
                    self.out += if i > 0 { "<text:line-break/>" } else { "" };
                    for (text, color) in line {
                        let style = color.map(|c| {
                            let look = format!("<style:text-properties fo:color=\"#{c}\"/>");
                            self.style("text", "", &look)
                        });
                        self.words(&text, style.as_deref());
                    }
                }
                self.out += "</text:p>";
            }
            Block::Quote(inside) => {
                let plain = |b: &Block| matches!(b, Block::Paragraph(_));
                if inside.iter().all(plain) {
                    return self.blocks(inside, "Quotations");
                }
                let line = self.office.color(gpui::black().opacity(0.25));
                self.framed(&line, None, |w| w.blocks(inside, "Text_20_body"));
            }
            Block::Callout(callout, title, inside) => {
                let color = callout.color(self.office.theme);
                let line = self.office.color(color);
                let fill = self.office.color(color.opacity(0.09));
                self.framed(&line, Some(&fill), |w| {
                    let look = format!(
                        "<style:paragraph-properties fo:margin-bottom=\"3pt\" \
                         fo:keep-with-next=\"always\"/><style:text-properties \
                         fo:font-weight=\"bold\" fo:color=\"#{line}\"/>"
                    );
                    let style = w.style("paragraph", "Standard", &look);
                    w.block(&Block::Paragraph(title.clone()), &style);
                    w.blocks(inside, "Text_20_body");
                });
            }
            Block::List(list) => self.list(list),
            Block::Table(table) => self.table(table),
            Block::Diagram(drawing, source) => match self.office.diagram(drawing, self.room) {
                Some((media, wide, tall)) => {
                    let style = self.middle(style);
                    self.out += &format!("<text:p text:style-name=\"{style}\">");
                    self.picture(media, wide, tall, "Diagram");
                    self.out += "</text:p>";
                }
                None => self.block(&Block::Code(String::new(), source.clone()), style),
            },
            Block::Middle(inside) => {
                let style = self.middle(style);
                self.blocks(inside, &style);
            }
        }
    }

    fn middle(&mut self, style: &str) -> String {
        // Styles made here can't be the parents of others.
        let parent = if style.starts_with('A') {
            "Text_20_body"
        } else {
            style
        };
        let look = "<style:paragraph-properties fo:text-align=\"center\"/>";
        self.style("paragraph", parent, look)
    }

    /// A table of one cell, which is what holds all kinds of things together.
    fn framed(&mut self, line: &str, fill: Option<&str>, inside: impl FnOnce(&mut Self)) {
        let room = self.room;
        let table = self.style(
            "table",
            "",
            &format!(
                "<style:table-properties style:width=\"{room}pt\" table:align=\"left\" \
                 fo:margin-bottom=\"10pt\"/>"
            ),
        );
        let column = self.style(
            "table-column",
            "",
            &format!("<style:table-column-properties style:column-width=\"{room}pt\"/>"),
        );
        let fill = fill.map_or(String::new(), |f| format!(" fo:background-color=\"#{f}\""));
        let cell = self.style(
            "table-cell",
            "",
            &format!(
                "<style:table-cell-properties fo:padding=\"7pt\" fo:padding-left=\"11pt\" \
                 fo:border=\"none\" fo:border-left=\"3pt solid #{line}\"{fill}/>"
            ),
        );
        self.tables += 1;
        self.out += &format!(
            "<table:table table:name=\"Table{}\" table:style-name=\"{table}\"><table:table-column \
             table:style-name=\"{column}\"/><table:table-row><table:table-cell \
             table:style-name=\"{cell}\" office:value-type=\"string\">",
            self.tables
        );
        self.room -= 21.;
        inside(self);
        self.room = room;
        self.out += "</table:table-cell></table:table-row></table:table>";
    }

    fn list(&mut self, list: &List) {
        let name = if list.start.is_some() {
            "Numbers"
        } else {
            "Bullets"
        };
        self.out += &format!("<text:list text:style-name=\"{name}\">");
        self.room -= 18.;
        let style = if list.tight {
            "List_20_Contents"
        } else {
            "Text_20_body"
        };
        for (i, item) in list.items.iter().enumerate() {
            self.out += "<text:list-item";
            if let Some(start) = list.start.filter(|_| i == 0) {
                self.out += &format!(" text:start-value=\"{start}\"");
            }
            self.out += match item.task {
                Some(true) => " text:style-override=\"Ticked\">",
                Some(false) => " text:style-override=\"Unticked\">",
                None => ">",
            };
            // A list's item can't have a table in it.
            for block in &item.blocks {
                let framed = match block {
                    Block::Table(_) | Block::Callout(..) => true,
                    Block::Quote(inside) => {
                        !inside.iter().all(|b| matches!(b, Block::Paragraph(_)))
                    }
                    _ => false,
                };
                match framed {
                    true => {
                        let mut runs = Vec::new();
                        super::from_html::lined(block.clone(), &mut runs);
                        self.block(&Block::Paragraph(runs), style);
                    }
                    false => self.block(block, style),
                }
            }
            if item.blocks.is_empty() {
                self.out += "<text:p/>";
            }
            self.out += "</text:list-item>";
        }
        self.room += 18.;
        self.out += "</text:list>";
    }

    fn table(&mut self, table: &Table) {
        let widths = columns(table, self.room);
        let wide: f32 = widths.iter().sum();
        let look = format!(
            "<style:table-properties style:width=\"{wide:.1}pt\" table:align=\"left\" \
             fo:margin-bottom=\"10pt\"/>"
        );
        let style = self.style("table", "", &look);
        self.tables += 1;
        self.out += &format!(
            "<table:table table:name=\"Table{}\" table:style-name=\"{style}\">",
            self.tables
        );
        for wide in &widths {
            let look =
                format!("<style:table-column-properties style:column-width=\"{wide:.1}pt\"/>");
            let style = self.style("table-column", "", &look);
            self.out += &format!("<table:table-column table:style-name=\"{style}\"/>");
        }
        let side = |color: &str| {
            format!(
                "<style:table-cell-properties fo:padding=\"4pt\" fo:border=\"none\" \
                 fo:border-bottom=\"0.6pt solid #{color}\"/>"
            )
        };
        let cells = [
            self.style("table-cell", "", &side("909090")),
            self.style("table-cell", "", &side("d8d8d8")),
        ];
        for (i, row) in table.rows.iter().enumerate() {
            let own = &cells[(i > 0) as usize];
            self.out += if i == 0 {
                "<table:table-header-rows>"
            } else {
                ""
            };
            self.out += "<table:table-row>";
            for ((cell, align), wide) in row.iter().zip(&table.aligns).zip(&widths) {
                let side = match align {
                    Align::None | Align::Left => "start",
                    Align::Center => "center",
                    Align::Right => "end",
                };
                let bold = if i == 0 {
                    "<style:text-properties fo:font-weight=\"bold\"/>"
                } else {
                    ""
                };
                let look = format!("<style:paragraph-properties fo:text-align=\"{side}\"/>{bold}");
                let style = self.style("paragraph", "Table_20_Contents", &look);
                self.out += &format!(
                    "<table:table-cell table:style-name=\"{own}\" office:value-type=\"string\">\
                     <text:p text:style-name=\"{style}\">"
                );
                let room = std::mem::replace(&mut self.room, wide - 8.);
                self.runs(cell);
                self.room = room;
                self.out += "</text:p></table:table-cell>";
            }
            self.out += "</table:table-row>";
            self.out += if i == 0 {
                "</table:table-header-rows>"
            } else {
                ""
            };
        }
        self.out += "</table:table>";
    }

    fn runs(&mut self, runs: &[Run]) {
        for run in runs {
            let to = run
                .link
                .as_ref()
                .and_then(|link| match link.strip_prefix('#') {
                    Some(name) => {
                        let name = crate::md::anchor(&crate::file::from_link(name));
                        Some(format!("#heading-{}", self.anchors.get(&name)?))
                    }
                    None => Some((self.office.link)(link)),
                });
            if let Some(to) = &to {
                self.out += "<text:a xlink:type=\"simple\" xlink:href=\"";
                // Places are from the document in the package, not the package.
                let near = !to.contains(':') && !to.starts_with(['#', '/']);
                self.out += if near { "../" } else { "" };
                address(to, &mut self.out);
                self.out += "\" text:style-name=\"Internet_20_link\">";
            }
            self.run(run);
            self.out += if to.is_some() { "</text:a>" } else { "" };
        }
    }

    fn run(&mut self, run: &Run) {
        match &run.what {
            What::Text(text) => {
                let look = looks(run.style);
                let style = match (run.style.code, look.is_empty()) {
                    (true, true) => Some("Source_20_Text".to_owned()),
                    (false, true) => None,
                    (code, false) => {
                        let parent = if code { "Source_20_Text" } else { "" };
                        Some(self.style(
                            "text",
                            parent,
                            &format!("<style:text-properties {look}/>"),
                        ))
                    }
                };
                self.words(text, style.as_deref());
            }
            What::Break => self.out += "<text:line-break/>",
            What::Note(n) => {
                self.out += &format!(
                    "<text:note text:id=\"note-{n}\" text:note-class=\"footnote\">\
                     <text:note-citation>{n}</text:note-citation><text:note-body>"
                );
                // One that mentions itself would never end.
                let note = self.doc.notes.get(n - 1).filter(|n| !mentions(n));
                match note {
                    Some(note) => {
                        self.blocks(note, "Footnote");
                    }
                    None => self.out += "<text:p/>",
                }
                self.out += "</text:note-body></text:note>";
            }
            What::Picture(picture) => match self.office.picture(picture, self.room) {
                Some((media, wide, tall)) => self.picture(media, wide, tall, &picture.alt),
                None => self.words(&picture.alt, None),
            },
        }
    }

    fn words(&mut self, text: &str, style: Option<&str>) {
        if let Some(style) = style {
            self.out += &format!("<text:span text:style-name=\"{style}\">");
        }
        // More than one space has to be said.
        let mut spaces = 0;
        let mut plain = String::new();
        for c in text.chars().chain(['\0']) {
            if c == ' ' {
                spaces += 1;
                continue;
            }
            if spaces > 0 {
                plain.push(' ');
                if spaces > 1 || self.out.ends_with('>') && plain == " " {
                    self.out += &escaped(plain.trim_end_matches(' '));
                    plain.clear();
                    self.out += &format!("<text:s text:c=\"{spaces}\"/>");
                }
                spaces = 0;
            }
            match c {
                '\0' => {}
                '\t' => {
                    self.out += &escaped(&std::mem::take(&mut plain));
                    self.out += "<text:tab/>";
                }
                c => plain.push(c),
            }
        }
        self.out += &escaped(&plain);
        self.out += if style.is_some() { "</text:span>" } else { "" };
    }

    fn picture(&mut self, media: Rc<Media>, wide: f32, tall: f32, alt: &str) {
        let known = self.media.iter().position(|m| Rc::ptr_eq(m, &media));
        let kind = media.kind;
        let i = known.unwrap_or_else(|| {
            self.media.push(media);
            self.media.len() - 1
        });
        self.out += &format!(
            "<draw:frame text:anchor-type=\"as-char\" svg:width=\"{wide:.1}pt\" \
             svg:height=\"{tall:.1}pt\"><draw:image xlink:href=\"Pictures/{i}.{kind}\" \
             xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/><svg:desc>{}\
             </svg:desc></draw:frame>",
            escaped(alt)
        );
    }
}

/// Whether a footnote has footnotes in it, which this format doesn't allow.
fn mentions(blocks: &[Block]) -> bool {
    let has = |runs: &[Run]| runs.iter().any(|r| matches!(r.what, What::Note(_)));
    blocks.iter().any(|block| match block {
        Block::Paragraph(runs) | Block::Heading(_, runs) => has(runs),
        Block::Quote(inside) | Block::Middle(inside) => mentions(inside),
        Block::Callout(_, title, inside) => has(title) || mentions(inside),
        Block::List(list) => list.items.iter().any(|i| mentions(&i.blocks)),
        Block::Table(table) => table.rows.iter().flatten().any(|c| has(c)),
        _ => false,
    })
}

fn looks(style: Style) -> String {
    let all = [
        (style.bold, "fo:font-weight=\"bold\""),
        (style.italic, "fo:font-style=\"italic\""),
        (style.strike, "style:text-line-through-style=\"solid\""),
        (style.under, "style:text-underline-style=\"solid\""),
        (style.mark, "fo:background-color=\"#fff3a3\""),
        (style.small, "fo:font-size=\"85%\""),
        (style.sup, "style:text-position=\"super 62%\""),
        (style.sub, "style:text-position=\"sub 62%\""),
    ];
    let on = all.into_iter().filter(|(on, _)| *on).map(|(_, look)| look);
    on.collect::<Vec<_>>().join(" ")
}
