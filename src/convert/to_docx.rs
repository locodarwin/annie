//! To the format of Word, with real styles, lists and footnotes, so that it can be worked
//! on from there.

use std::collections::HashMap;
use std::rc::Rc;

use super::{Anchors, Block, Doc, List, Media, Office, Run, Style, Table, What, columns, escaped};
use crate::flate::Zip;
use crate::html::address;
use crate::md::Align;

const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const NAMES: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

pub fn write(doc: &Doc, office: &Office) -> Vec<u8> {
    let mut anchors = Anchors::default();
    let names = super::headings(&doc.blocks).into_iter().enumerate();
    let names = names
        .map(|(i, (_, words))| (anchors.next(&words), i + 1))
        .collect();
    let mut writer = Writer {
        office,
        out: String::new(),
        links: Vec::new(),
        media: Vec::new(),
        lists: Vec::new(),
        anchors: names,
        headings: 0,
        pictures: 0,
        room: office.room(),
    };
    writer.blocks(&doc.blocks, &Place::default());
    let body = std::mem::take(&mut writer.out);
    for (i, note) in doc.notes.iter().enumerate() {
        writer.out += &format!("<w:footnote w:id=\"{}\">", i + 1);
        let place = Place {
            style: Some("FootnoteText"),
            sign: Some("<w:r><w:rPr><w:rStyle w:val=\"FootnoteReference\"/></w:rPr><w:footnoteRef/></w:r><w:r><w:t xml:space=\"preserve\"> </w:t></w:r>".into()),
            ..Place::default()
        };
        writer.blocks(note, &place);
        if note.is_empty() {
            writer.paragraph(&[], &place);
        }
        writer.out += "</w:footnote>";
    }
    let notes = std::mem::take(&mut writer.out);

    let paper = office.paper;
    let twips = |points: f32| (points * 20.).round();
    let (wide, tall, margin) = (twips(paper.wide), twips(paper.tall), twips(paper.margin));
    let body = format!(
        "{HEAD}<w:document {NAMES}><w:body>{body}<w:sectPr><w:footerReference w:type=\"default\" \
         r:id=\"rIdFooter\"/><w:pgSz w:w=\"{wide}\" w:h=\"{tall}\"/><w:pgMar w:top=\"{margin}\" \
         w:right=\"{margin}\" w:bottom=\"{margin}\" w:left=\"{margin}\" w:header=\"708\" \
         w:footer=\"708\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    let notes = format!(
        "{HEAD}<w:footnotes {NAMES}><w:footnote w:type=\"separator\" w:id=\"-1\"><w:p><w:r>\
         <w:separator/></w:r></w:p></w:footnote><w:footnote w:type=\"continuationSeparator\" \
         w:id=\"0\"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>{notes}\
         </w:footnotes>"
    );
    let footer = format!(
        "{HEAD}<w:ftr {NAMES}><w:p><w:pPr><w:pStyle w:val=\"Footer\"/><w:jc w:val=\"center\"/>\
         </w:pPr><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText \
         xml:space=\"preserve\"> PAGE </w:instrText></w:r><w:r><w:fldChar \
         w:fldCharType=\"separate\"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar \
         w:fldCharType=\"end\"/></w:r></w:p></w:ftr>"
    );

    let mut shared = String::new();
    for (i, link) in writer.links.iter().enumerate() {
        let mut to = String::new();
        address(link, &mut to);
        shared += &format!(
            "<Relationship Id=\"rIdL{i}\" Type=\"{REL}/hyperlink\" Target=\"{to}\" \
             TargetMode=\"External\"/>"
        );
    }
    for (i, media) in writer.media.iter().enumerate() {
        shared += &format!(
            "<Relationship Id=\"rIdP{i}\" Type=\"{REL}/image\" Target=\"media/image{i}.{}\"/>",
            media.kind
        );
    }
    const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006";
    let rels = |inside: &str| {
        format!("{HEAD}<Relationships xmlns=\"{PACKAGE}/relationships\">{inside}</Relationships>")
    };
    let own: String = [
        "styles",
        "numbering",
        "footnotes",
        "settings",
        "footer",
        "fontTable",
    ]
    .iter()
    .map(|part| {
        let id = if *part == "footer" { "rIdFooter" } else { part };
        format!("<Relationship Id=\"{id}\" Type=\"{REL}/{part}\" Target=\"{part}.xml\"/>")
    })
    .collect();

    let author = doc
        .fields
        .iter()
        .find(|f| f.0 == "author")
        .map_or("", |f| &f.1);
    let core = format!(
        "{HEAD}<cp:coreProperties xmlns:cp=\"{PACKAGE}/metadata/core-properties\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" \
         xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"><dc:title>{}</dc:title>\
         <dc:creator>{}</dc:creator><dcterms:created xsi:type=\"dcterms:W3CDTF\">{}\
         </dcterms:created></cp:coreProperties>",
        escaped(&doc.title),
        escaped(author),
        super::when()
    );
    let mut types = format!(
        "{HEAD}<Types xmlns=\"{PACKAGE}/content-types\"><Default Extension=\"rels\" \
         ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default \
         Extension=\"xml\" ContentType=\"application/xml\"/>"
    );
    for kind in ["png", "jpeg", "gif"] {
        types += &format!("<Default Extension=\"{kind}\" ContentType=\"image/{kind}\"/>");
    }
    for (part, kind) in [
        ("document", "document.main"),
        ("styles", "styles"),
        ("numbering", "numbering"),
        ("footnotes", "footnotes"),
        ("settings", "settings"),
        ("footer", "footer"),
        ("fontTable", "fontTable"),
    ] {
        types += &format!(
            "<Override PartName=\"/word/{part}.xml\" ContentType=\"application/\
             vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml\"/>"
        );
    }
    types += "<Override PartName=\"/docProps/core.xml\" ContentType=\"application/\
              vnd.openxmlformats-package.core-properties+xml\"/></Types>";
    let root = rels(&format!(
        "<Relationship Id=\"rId1\" Type=\"{REL}/officeDocument\" Target=\"word/document.xml\"/>\
         <Relationship Id=\"rId2\" Type=\"{PACKAGE}/relationships/metadata/core-properties\" \
         Target=\"docProps/core.xml\"/>"
    ));
    let settings = format!(
        "{HEAD}<w:settings {NAMES}><w:defaultTabStop w:val=\"720\"/><w:footnotePr><w:footnote \
         w:id=\"-1\"/><w:footnote w:id=\"0\"/></w:footnotePr><w:compat><w:compatSetting \
         w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" \
         w:val=\"15\"/></w:compat></w:settings>"
    );

    let mut zip = Zip::default();
    let mut add = |name: &str, text: &str| zip.add(name, text.as_bytes());
    add("[Content_Types].xml", &types);
    add("_rels/.rels", &root);
    add("docProps/core.xml", &core);
    add("word/document.xml", &body);
    add("word/_rels/document.xml.rels", &rels(&(own + &shared)));
    add("word/footnotes.xml", &notes);
    add("word/_rels/footnotes.xml.rels", &rels(&shared));
    add("word/styles.xml", &styles(office));
    add("word/numbering.xml", &numbering(&writer.lists));
    add("word/settings.xml", &settings);
    add("word/footer.xml", &footer);
    // What to take where there is no such font.
    let mono = escaped(
        office
            .theme
            .kind
            .code_font
            .as_ref()
            .map_or("Consolas", |n| n),
    );
    add(
        "word/fontTable.xml",
        &format!(
            "{HEAD}<w:fonts {NAMES}><w:font w:name=\"{mono}\"><w:altName w:val=\"Liberation \
             Mono\"/><w:family w:val=\"modern\"/><w:pitch w:val=\"fixed\"/></w:font></w:fonts>"
        ),
    );
    for (i, media) in writer.media.iter().enumerate() {
        zip.store(&format!("word/media/image{i}.{}", media.kind), &media.data);
    }
    zip.finish()
}

fn styles(office: &Office) -> String {
    let font = |name: &Option<gpui::SharedString>, other: &str| {
        escaped(name.as_ref().map_or(other, |n| n))
    };
    let kind = &office.theme.kind;
    let prose = font(&kind.font, "Calibri");
    let heads = font(&kind.heading_font, &prose);
    let mono = font(&kind.code_font, "Consolas");
    let accent = office.color(office.theme.accent);
    let grey = office.color(gpui::black().opacity(0.045));
    let line = office.color(gpui::black().opacity(0.25));
    let fonts = |name: &str| {
        format!(
            "<w:rFonts w:ascii=\"{name}\" w:hAnsi=\"{name}\" w:cs=\"{name}\" w:eastAsia=\"{name}\"/>"
        )
    };
    let mut out = format!(
        "{HEAD}<w:styles {NAMES}><w:docDefaults><w:rPrDefault><w:rPr>{}<w:sz w:val=\"22\"/>\
         <w:szCs w:val=\"22\"/><w:lang w:val=\"en-US\"/></w:rPr></w:rPrDefault><w:pPrDefault>\
         <w:pPr><w:spacing w:after=\"160\" w:line=\"278\" w:lineRule=\"auto\"/></w:pPr>\
         </w:pPrDefault></w:docDefaults><w:style w:type=\"paragraph\" w:default=\"1\" \
         w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style><w:style \
         w:type=\"character\" w:default=\"1\" w:styleId=\"DefaultParagraphFont\"><w:name \
         w:val=\"Default Paragraph Font\"/></w:style><w:style w:type=\"table\" w:default=\"1\" \
         w:styleId=\"TableNormal\"><w:name w:val=\"Normal Table\"/><w:tblPr><w:tblInd w:w=\"0\" \
         w:type=\"dxa\"/><w:tblCellMar><w:top w:w=\"0\" w:type=\"dxa\"/><w:left w:w=\"108\" \
         w:type=\"dxa\"/><w:bottom w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"108\" w:type=\"dxa\"/>\
         </w:tblCellMar></w:tblPr></w:style>",
        fonts(&prose)
    );
    for (i, size) in [40, 32, 27, 24, 22, 22].iter().enumerate() {
        let level = i + 1;
        let before = if i < 2 { 360 } else { 280 };
        out += &format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"Heading{level}\"><w:name \
             w:val=\"heading {level}\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/>\
             <w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before=\"{before}\" \
             w:after=\"120\" w:line=\"252\" w:lineRule=\"auto\"/><w:outlineLvl w:val=\"{i}\"/>\
             </w:pPr><w:rPr>{}<w:b/><w:bCs/><w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/>\
             </w:rPr></w:style>",
            fonts(&heads)
        );
    }
    let mut style = |id: &str, name: &str, paragraph: &str, run: &str| {
        out += &format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"{id}\"><w:name w:val=\"{name}\"/>\
             <w:basedOn w:val=\"Normal\"/><w:qFormat/><w:pPr>{paragraph}</w:pPr><w:rPr>{run}\
             </w:rPr></w:style>"
        );
    };
    style(
        "Quote",
        "Quote",
        &format!(
            "<w:pBdr><w:left w:val=\"single\" w:sz=\"18\" w:space=\"12\" w:color=\"{line}\"/>\
             </w:pBdr><w:ind w:left=\"360\"/>"
        ),
        "<w:color w:val=\"505050\"/>",
    );
    style(
        "SourceCode",
        "Source Code",
        &format!(
            "<w:pBdr><w:top w:val=\"single\" w:sz=\"4\" w:space=\"6\" w:color=\"{grey}\"/><w:left \
             w:val=\"single\" w:sz=\"4\" w:space=\"6\" w:color=\"{grey}\"/><w:bottom \
             w:val=\"single\" w:sz=\"4\" w:space=\"6\" w:color=\"{grey}\"/><w:right \
             w:val=\"single\" w:sz=\"4\" w:space=\"6\" w:color=\"{grey}\"/></w:pBdr><w:shd \
             w:val=\"clear\" w:color=\"auto\" w:fill=\"{grey}\"/><w:suppressAutoHyphens/>\
             <w:spacing w:after=\"200\" w:line=\"252\" w:lineRule=\"auto\"/>"
        ),
        &format!(
            "{}<w:noProof/><w:sz w:val=\"19\"/><w:szCs w:val=\"19\"/>",
            fonts(&mono)
        ),
    );
    style(
        "ListParagraph",
        "List Paragraph",
        "<w:spacing w:after=\"60\"/>",
        "",
    );
    style(
        "FootnoteText",
        "footnote text",
        "<w:spacing w:after=\"40\" w:line=\"240\" w:lineRule=\"auto\"/>",
        "<w:sz w:val=\"19\"/><w:szCs w:val=\"19\"/>",
    );
    style(
        "Footer",
        "footer",
        "",
        "<w:color w:val=\"808080\"/><w:sz w:val=\"19\"/>",
    );
    let mut style = |id: &str, name: &str, run: &str| {
        out += &format!(
            "<w:style w:type=\"character\" w:styleId=\"{id}\"><w:name w:val=\"{name}\"/><w:basedOn \
             w:val=\"DefaultParagraphFont\"/><w:rPr>{run}</w:rPr></w:style>"
        );
    };
    style(
        "Hyperlink",
        "Hyperlink",
        &format!("<w:color w:val=\"{accent}\"/><w:u w:val=\"single\"/>"),
    );
    style(
        "FootnoteReference",
        "footnote reference",
        "<w:vertAlign w:val=\"superscript\"/>",
    );
    style(
        "VerbatimChar",
        "Verbatim Char",
        &format!(
            "{}<w:noProof/><w:sz w:val=\"20\"/><w:shd w:val=\"clear\" w:color=\"auto\" \
             w:fill=\"{grey}\"/>",
            fonts(&mono)
        ),
    );
    out + "</w:styles>"
}

/// The kinds of lists, and each list that there is: its level, and its first number.
fn numbering(lists: &[(usize, Option<u64>)]) -> String {
    let mut out = format!("{HEAD}<w:numbering {NAMES}>");
    for kind in 0..2 {
        out += &format!(
            "<w:abstractNum w:abstractNumId=\"{kind}\"><w:multiLevelType \
             w:val=\"hybridMultilevel\"/>"
        );
        for level in 0..9 {
            let (format, text) = match kind {
                0 => ("bullet", ["•", "◦", "▪"][level % 3].to_owned()),
                _ => ("decimal", format!("%{}.", level + 1)),
            };
            out += &format!(
                "<w:lvl w:ilvl=\"{level}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{format}\"/>\
                 <w:lvlText w:val=\"{text}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind \
                 w:left=\"{}\" w:hanging=\"360\"/></w:pPr></w:lvl>",
                (level + 1) * 360
            );
        }
        out += "</w:abstractNum>";
    }
    for (i, (level, start)) in lists.iter().enumerate() {
        out += &format!(
            "<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"{}\"/>",
            i + 1,
            start.is_some() as u8
        );
        if let Some(start) = start {
            out += &format!(
                "<w:lvlOverride w:ilvl=\"{level}\"><w:startOverride w:val=\"{start}\"/>\
                 </w:lvlOverride>"
            );
        }
        out += "</w:num>";
    }
    out + "</w:numbering>"
}

/// What a paragraph is in.
#[derive(Clone, Default)]
struct Place {
    style: Option<&'static str>,
    /// How far in it is, in twentieths of a point.
    left: i32,
    level: usize,
    /// The list that the next paragraph is an item of.
    number: Option<usize>,
    /// What goes before the next paragraph's words.
    sign: Option<String>,
    middle: bool,
    tight: bool,
}

struct Writer<'a> {
    office: &'a Office<'a>,
    out: String,
    links: Vec<String>,
    media: Vec<Rc<Media>>,
    lists: Vec<(usize, Option<u64>)>,
    anchors: HashMap<String, usize>,
    headings: usize,
    pictures: usize,
    /// In points.
    room: f32,
}

impl Writer<'_> {
    fn blocks(&mut self, blocks: &[Block], place: &Place) {
        let mut place = place.clone();
        for block in blocks {
            self.block(block, &place);
            // A list's sign is only on the first line.
            (place.number, place.sign) = (None, None);
        }
    }

    fn block(&mut self, block: &Block, place: &Place) {
        match block {
            Block::Paragraph(runs) => self.paragraph(runs, place),
            Block::Heading(level, runs) => {
                self.headings += 1;
                let (n, level) = (self.headings, level.min(&6));
                self.start(place, &format!("Heading{level}"), "");
                self.out += &format!("<w:bookmarkStart w:id=\"{n}\" w:name=\"heading-{n}\"/>");
                self.runs(runs);
                self.out += &format!("<w:bookmarkEnd w:id=\"{n}\"/></w:p>");
            }
            Block::Rule => {
                self.start(
                    place,
                    "",
                    "<w:pBdr><w:bottom w:val=\"single\" w:sz=\"8\" w:space=\"1\" \
                     w:color=\"C8C8C8\"/></w:pBdr>",
                );
                self.out += "</w:p>";
            }
            Block::Code(language, text) => {
                self.start(place, "SourceCode", "");
                for (i, line) in self.office.code(language, text).into_iter().enumerate() {
                    if i > 0 {
                        self.out += "<w:r><w:br/></w:r>";
                    }
                    for (text, color) in line {
                        let color =
                            color.map(|c| format!("<w:rPr><w:color w:val=\"{c}\"/></w:rPr>"));
                        self.words(&text, &color.unwrap_or_default());
                    }
                }
                self.out += "</w:p>";
            }
            Block::Quote(inside) => {
                let plain = |b: &Block| matches!(b, Block::Paragraph(_));
                if inside.iter().all(plain) && place.style.is_none() {
                    let place = Place {
                        style: Some("Quote"),
                        ..place.clone()
                    };
                    return self.blocks(inside, &place);
                }
                let line = self.office.color(gpui::black().opacity(0.25));
                self.framed(place, &line, None, |w, place| w.blocks(inside, place));
            }
            Block::Callout(callout, title, inside) => {
                let color = callout.color(self.office.theme);
                let line = self.office.color(color);
                let fill = self.office.color(color.opacity(0.09));
                self.framed(place, &line, Some(&fill), |w, place| {
                    let mut title = title.clone();
                    title.iter_mut().for_each(|r| r.style.bold = true);
                    w.start(place, "", "<w:keepNext/><w:spacing w:after=\"60\"/>");
                    let color = format!("<w:color w:val=\"{line}\"/>");
                    title.iter().for_each(|r| w.run(r, &color));
                    w.out += "</w:p>";
                    w.blocks(inside, place);
                });
            }
            Block::List(list) => self.list(list, place),
            Block::Table(table) => self.table(table, place),
            Block::Diagram(drawing, source) => {
                let room = self.room - place.left as f32 / 20.;
                match self.office.diagram(drawing, room) {
                    Some((media, wide, tall)) => {
                        self.start(place, "", "<w:jc w:val=\"center\"/>");
                        self.picture(media, wide, tall, "Diagram");
                        self.out += "</w:p>";
                    }
                    None => self.block(&Block::Code(String::new(), source.clone()), place),
                }
            }
            Block::Middle(inside) => {
                let place = Place {
                    middle: true,
                    ..place.clone()
                };
                self.blocks(inside, &place);
            }
        }
    }

    /// Begins a paragraph. `more` is what its properties are besides.
    fn start(&mut self, place: &Place, style: &str, more: &str) {
        let style = match style {
            "" => place.style.unwrap_or(match place.level {
                0 => "",
                _ => "ListParagraph",
            }),
            style => style,
        };
        self.out += "<w:p><w:pPr>";
        if !style.is_empty() {
            self.out += &format!("<w:pStyle w:val=\"{style}\"/>");
        }
        // Their order matters to Word.
        let first = ["<w:keepNext/>"];
        let (before, more) = match first.iter().find_map(|f| Some((f, more.strip_prefix(f)?))) {
            Some((first, rest)) => (*first, rest),
            None => ("", more),
        };
        self.out += before;
        if let Some(number) = place.number {
            let level = self.lists[number].0;
            self.out += &format!(
                "<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{}\"/></w:numPr>",
                number + 1
            );
        }
        let (border, more) = match more.starts_with("<w:pBdr>") {
            true => (more, ""),
            false => ("", more),
        };
        self.out += border;
        let (spacing, more) = match more.starts_with("<w:spacing") {
            true => (more, ""),
            false => ("", more),
        };
        self.out += spacing;
        if spacing.is_empty() && place.level > 0 && !place.tight {
            self.out += "<w:spacing w:after=\"120\"/>";
        }
        let hang = if place.number.is_some() || place.sign.is_some() {
            360
        } else {
            0
        };
        if place.level > 0 {
            self.out += &format!("<w:ind w:left=\"{}\" w:hanging=\"{hang}\"/>", place.left);
        }
        self.out += match more.is_empty() && place.middle {
            true => "<w:jc w:val=\"center\"/>",
            false => more,
        };
        self.out += "</w:pPr>";
        if let Some(sign) = &place.sign {
            self.out += sign;
        }
    }

    fn paragraph(&mut self, runs: &[Run], place: &Place) {
        self.start(place, "", "");
        self.runs(runs);
        self.out += "</w:p>";
    }

    /// A table of one cell, which is what holds all kinds of things together.
    fn framed(
        &mut self,
        place: &Place,
        line: &str,
        fill: Option<&str>,
        inside: impl FnOnce(&mut Self, &Place),
    ) {
        let wide = (self.room * 20.) as i32 - place.left;
        let shade = fill.map_or(String::new(), |f| {
            format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{f}\"/>")
        });
        self.out += &format!(
            "<w:tbl><w:tblPr><w:tblW w:w=\"{wide}\" w:type=\"dxa\"/><w:tblInd w:w=\"{}\" \
             w:type=\"dxa\"/><w:tblBorders><w:left w:val=\"single\" w:sz=\"24\" w:space=\"0\" \
             w:color=\"{line}\"/></w:tblBorders><w:tblLayout w:type=\"fixed\"/><w:tblCellMar><w:top \
             w:w=\"120\" w:type=\"dxa\"/><w:left w:w=\"200\" w:type=\"dxa\"/><w:bottom w:w=\"40\" \
             w:type=\"dxa\"/><w:right w:w=\"200\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr>\
             <w:tblGrid><w:gridCol w:w=\"{wide}\"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW \
             w:w=\"{wide}\" w:type=\"dxa\"/>{shade}</w:tcPr>",
            place.left
        );
        let room = std::mem::replace(&mut self.room, wide as f32 / 20. - 20.);
        inside(self, &Place::default());
        self.room = room;
        self.ended();
        self.out += "</w:tc></w:tr></w:tbl>";
        self.after();
    }

    /// Word wants a paragraph at the end of every cell.
    fn ended(&mut self) {
        if !self.out.ends_with("</w:p>") {
            self.out += "<w:p/>";
        }
    }

    /// Some room under a table, which also keeps two from becoming one.
    fn after(&mut self) {
        self.out += "<w:p><w:pPr><w:spacing w:after=\"0\" w:line=\"160\" w:lineRule=\"exact\"/>\
                     </w:pPr></w:p>";
    }

    fn list(&mut self, list: &List, place: &Place) {
        let level = place.level.min(8);
        self.lists.push((level, list.start));
        let number = self.lists.len() - 1;
        for item in &list.items {
            let mut inner = Place {
                left: place.left + 360,
                level: place.level + 1,
                number: Some(number),
                sign: None,
                tight: list.tight,
                ..place.clone()
            };
            if let Some(ticked) = item.task {
                inner.number = None;
                inner.sign = Some(format!(
                    "<w:r><w:rPr><w:rFonts w:ascii=\"Segoe UI Symbol\" w:hAnsi=\"Segoe UI \
                     Symbol\" w:eastAsia=\"Segoe UI Symbol\"/></w:rPr><w:t>{}</w:t></w:r><w:r>\
                     <w:tab/></w:r>",
                    if ticked { "☑" } else { "☐" }
                ));
            }
            // One that begins with something else has its sign on a line of its own.
            let starts = matches!(item.blocks.first(), Some(Block::Paragraph(_)));
            if !starts {
                self.paragraph(&[], &inner);
                (inner.number, inner.sign) = (None, None);
            }
            self.blocks(&item.blocks, &inner);
        }
    }

    fn table(&mut self, table: &Table, place: &Place) {
        let room = self.room - place.left as f32 / 20.;
        let widths: Vec<i32> = columns(table, room)
            .iter()
            .map(|w| (w * 20.) as i32)
            .collect();
        let line = "D0D0D0";
        self.out += &format!(
            "<w:tbl><w:tblPr><w:tblW w:w=\"{}\" w:type=\"dxa\"/>{}<w:tblBorders><w:top \
             w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"{line}\"/><w:bottom \
             w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"{line}\"/><w:insideH \
             w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"{line}\"/></w:tblBorders>\
             <w:tblCellMar><w:top w:w=\"60\" w:type=\"dxa\"/><w:bottom w:w=\"60\" w:type=\"dxa\"/>\
             </w:tblCellMar></w:tblPr><w:tblGrid>",
            widths.iter().sum::<i32>(),
            match place.middle {
                true => "<w:jc w:val=\"center\"/>".into(),
                false => format!("<w:tblInd w:w=\"{}\" w:type=\"dxa\"/>", place.left),
            }
        );
        for wide in &widths {
            self.out += &format!("<w:gridCol w:w=\"{wide}\"/>");
        }
        self.out += "</w:tblGrid>";
        for (i, row) in table.rows.iter().enumerate() {
            self.out += "<w:tr><w:trPr><w:cantSplit/>";
            self.out += if i == 0 {
                "<w:tblHeader/></w:trPr>"
            } else {
                "</w:trPr>"
            };
            for ((cell, align), wide) in row.iter().zip(&table.aligns).zip(&widths) {
                let side = match align {
                    Align::None | Align::Left => "left",
                    Align::Center => "center",
                    Align::Right => "right",
                };
                self.out += &format!(
                    "<w:tc><w:tcPr><w:tcW w:w=\"{wide}\" w:type=\"dxa\"/></w:tcPr><w:p><w:pPr>\
                     <w:spacing w:after=\"0\"/><w:jc w:val=\"{side}\"/></w:pPr>"
                );
                let mut cell = cell.clone();
                if i == 0 {
                    cell.iter_mut().for_each(|r| r.style.bold = true);
                }
                let room = std::mem::replace(&mut self.room, *wide as f32 / 20. - 11.);
                self.runs(&cell);
                self.room = room;
                self.out += "</w:p></w:tc>";
            }
            self.out += "</w:tr>";
        }
        self.out += "</w:tbl>";
        self.after();
    }

    fn runs(&mut self, runs: &[Run]) {
        let mut at = 0;
        while let Some(run) = runs.get(at) {
            let same = runs[at..].iter().take_while(|r| r.link == run.link).count();
            let ends = match &run.link {
                Some(link) => self.link(link),
                None => "",
            };
            let more = if ends.is_empty() {
                ""
            } else {
                "<w:rStyle w:val=\"Hyperlink\"/>"
            };
            runs[at..at + same].iter().for_each(|r| self.run(r, more));
            self.out += ends;
            at += same;
        }
    }

    /// Begins a link, and says how it ends; not at all if it leads nowhere.
    fn link(&mut self, link: &str) -> &'static str {
        if let Some(name) = link.strip_prefix('#') {
            let Some(n) = self
                .anchors
                .get(&crate::md::anchor(&crate::file::from_link(name)))
            else {
                return "";
            };
            self.out += &format!("<w:hyperlink w:anchor=\"heading-{n}\">");
            return "</w:hyperlink>";
        }
        let link = (self.office.link)(link);
        let known = self.links.iter().position(|l| *l == link);
        let i = known.unwrap_or_else(|| {
            self.links.push(link);
            self.links.len() - 1
        });
        self.out += &format!("<w:hyperlink r:id=\"rIdL{i}\">");
        "</w:hyperlink>"
    }

    /// `more` is what else there is to say about how it looks.
    fn run(&mut self, run: &Run, more: &str) {
        let looks = looks(run.style, more);
        match &run.what {
            What::Text(text) => self.words(text, &looks),
            What::Break => self.out += "<w:r><w:br/></w:r>",
            What::Note(n) => {
                self.out += &format!(
                    "<w:r><w:rPr><w:rStyle w:val=\"FootnoteReference\"/></w:rPr>\
                     <w:footnoteReference w:id=\"{n}\"/></w:r>"
                );
            }
            What::Picture(picture) => match self.office.picture(picture, self.room) {
                Some((media, wide, tall)) => self.picture(media, wide, tall, &picture.alt),
                None => self.words(&picture.alt, &looks),
            },
        }
    }

    fn words(&mut self, text: &str, looks: &str) {
        for (i, part) in text.split('\t').enumerate() {
            if i > 0 {
                self.out += "<w:r><w:tab/></w:r>";
            }
            if !part.is_empty() {
                let text = escaped(part);
                self.out += &format!("<w:r>{looks}<w:t xml:space=\"preserve\">{text}</w:t></w:r>");
            }
        }
    }

    fn picture(&mut self, media: Rc<Media>, wide: f32, tall: f32, alt: &str) {
        let known = self.media.iter().position(|m| Rc::ptr_eq(m, &media));
        let i = known.unwrap_or_else(|| {
            self.media.push(media);
            self.media.len() - 1
        });
        self.pictures += 1;
        let (n, alt) = (self.pictures, escaped(alt));
        // Its own unit, of which there are 12700 in a point.
        let (wide, tall) = ((wide * 12_700.) as i64, (tall * 12_700.) as i64);
        self.out += &format!(
            "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent \
             cx=\"{wide}\" cy=\"{tall}\"/><wp:docPr id=\"{n}\" name=\"Picture {n}\" \
             descr=\"{alt}\"/><a:graphic><a:graphicData \
             uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr>\
             <pic:cNvPr id=\"{n}\" name=\"Picture {n}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill>\
             <a:blip r:embed=\"rIdP{i}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
             <pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{wide}\" cy=\"{tall}\"/></a:xfrm>\
             <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData>\
             </a:graphic></wp:inline></w:drawing></w:r>"
        );
    }
}

/// How a run looks, in the order that Word wants.
fn looks(style: Style, more: &str) -> String {
    let mut out = String::new();
    let named = more.starts_with("<w:rStyle");
    out += if named { more } else { "" };
    if style.code && !named {
        out += "<w:rStyle w:val=\"VerbatimChar\"/>";
    } else if style.code {
        out += "<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\" w:cs=\"Consolas\"/>";
    }
    out += if style.bold { "<w:b/><w:bCs/>" } else { "" };
    out += if style.italic { "<w:i/><w:iCs/>" } else { "" };
    out += if style.strike { "<w:strike/>" } else { "" };
    out += if named { "" } else { more };
    out += if style.small {
        "<w:sz w:val=\"18\"/>"
    } else {
        ""
    };
    out += if style.mark {
        "<w:highlight w:val=\"yellow\"/>"
    } else {
        ""
    };
    out += if style.under {
        "<w:u w:val=\"single\"/>"
    } else {
        ""
    };
    out += match (style.sup, style.sub) {
        (true, _) => "<w:vertAlign w:val=\"superscript\"/>",
        (_, true) => "<w:vertAlign w:val=\"subscript\"/>",
        _ => "",
    };
    match out.is_empty() {
        true => out,
        false => format!("<w:rPr>{out}</w:rPr>"),
    }
}
