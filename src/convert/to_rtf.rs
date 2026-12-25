//! To rich text, which every word processor has read for decades.

use std::collections::HashMap;

use super::{Anchors, Block, Doc, List, Media, Office, Run, Style, Table, What, columns};
use crate::md::Align;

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
        colors: Vec::new(),
        lists: Vec::new(),
        anchors: names,
        headings: 0,
        room: office.room(),
    };
    writer.color("000000");
    writer.blocks(&doc.blocks, &Place::default());

    let kind = &office.theme.kind;
    let font = |name: &Option<gpui::SharedString>, other: &str| {
        let mut out = String::new();
        said(name.as_ref().map_or(other, |n| n), &mut out);
        out
    };
    let prose = font(&kind.font, "Calibri");
    let heads = font(&kind.heading_font, &prose);
    let mono = font(&kind.code_font, "Consolas");
    let mut out = format!(
        "{{\\rtf1\\ansi\\ansicpg1252\\deff0\\uc1\n{{\\fonttbl{{\\f0\\fswiss\\fcharset0 {prose};}}\
         {{\\f1\\fmodern\\fprq1\\fcharset0 {mono}{{\\*\\falt Liberation Mono}};}}{{\\f2\\fswiss\\fcharset0 {heads};}}\
         {{\\f3\\fnil\\fcharset0 Segoe UI Symbol;}}}}\n{{\\colortbl;"
    );
    for color in &writer.colors {
        let part = |i: usize| u8::from_str_radix(&color[i..i + 2], 16).unwrap_or(0);
        out += &format!("\\red{}\\green{}\\blue{};", part(0), part(2), part(4));
    }
    out += "}\n{\\stylesheet{\\s0\\f0\\fs22 Normal;}";
    for (i, size) in SIZES.iter().enumerate() {
        out += &format!(
            "{{\\s{0}\\sbasedon0\\snext0\\outlinelevel{i}\\keepn\\f2\\b\\fs{size} heading {0};}}",
            i + 1
        );
    }
    out += "{\\s10\\sbasedon0\\f0\\fs22 Quote;}{\\s11\\sbasedon0\\f1\\fs19 Source Code;}}\n";
    if !writer.lists.is_empty() {
        let mut overrides = String::new();
        out += "{\\*\\listtable";
        for (i, start) in writer.lists.iter().enumerate() {
            out += &format!("{{\\list\\listtemplateid{}\\listhybrid", i + 1);
            for level in 0..9 {
                let left = (level + 1) * 360;
                let (kind, text) = match start {
                    None => (
                        23,
                        format!(
                            "\\'01{};",
                            ["\\u8226 ?", "\\u9702 ?", "\\u9642 ?"][level % 3]
                        ),
                    ),
                    Some(_) => (0, format!("\\'02\\'{level:02x}.;")),
                };
                let places = if start.is_some() { "\\'01" } else { "" };
                out += &format!(
                    "{{\\listlevel\\levelnfc{kind}\\leveljc0\\levelfollow0\\levelstartat{}\
                     {{\\leveltext{text}}}{{\\levelnumbers{places};}}\\fi-360\\li{left}}}",
                    start.unwrap_or(1)
                );
            }
            out += &format!("\\listid{}}}\n", 1000 + i);
            overrides += &format!(
                "{{\\listoverride\\listid{}\\listoverridecount0\\ls{}}}",
                1000 + i,
                i + 1
            );
        }
        out += &format!("}}\n{{\\*\\listoverridetable{overrides}}}\n");
    }
    out += "{\\info{\\title ";
    said(&doc.title, &mut out);
    out += "}}\n";
    let twips = |points: f32| (points * 20.).round();
    let margin = twips(office.paper.margin);
    out += &format!(
        "\\paperw{}\\paperh{}\\margl{margin}\\margr{margin}\\margt{margin}\\margb{margin}\n\
         {{\\footer\\pard\\qc\\f0\\fs19 {{\\field{{\\*\\fldinst PAGE}}{{\\fldrslt 1}}}}\\par}}\n",
        twips(office.paper.wide),
        twips(office.paper.tall)
    );
    out += &writer.out;
    out += "}\n";
    out.into_bytes()
}

const SIZES: [u8; 6] = [40, 32, 27, 24, 22, 22];

/// Words, with the letters that aren't English by their numbers.
fn said(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '\\' | '{' | '}' => {
                out.push('\\');
                out.push(c);
            }
            '\t' => out.push_str("\\tab "),
            '\u{a0}' => out.push_str("\\~"),
            c if c.is_control() => {}
            c if c.is_ascii() => out.push(c),
            c => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{}?", *unit as i16));
                }
            }
        }
    }
}

#[derive(Clone, Default)]
struct Place {
    /// How far in it is, in twentieths of a point.
    left: i32,
    level: usize,
    /// The list that the next paragraph is an item of, or what stands in place of its sign.
    sign: Option<String>,
    /// What else its paragraphs are.
    look: String,
    tight: bool,
}

struct Writer<'a> {
    doc: &'a Doc,
    office: &'a Office<'a>,
    out: String,
    colors: Vec<String>,
    /// The first number of each.
    lists: Vec<Option<u64>>,
    anchors: HashMap<String, usize>,
    headings: usize,
    room: f32,
}

impl Writer<'_> {
    fn color(&mut self, color: &str) -> usize {
        let known = self.colors.iter().position(|c| c == color);
        1 + known.unwrap_or_else(|| {
            self.colors.push(color.to_owned());
            self.colors.len() - 1
        })
    }

    fn blocks(&mut self, blocks: &[Block], place: &Place) {
        let mut place = place.clone();
        for block in blocks {
            self.block(block, &place);
            place.sign = None;
        }
    }

    /// Begins a paragraph, with the room after it.
    fn start(&mut self, place: &Place, more: &str, after: u32) {
        self.out += &format!(
            "\\pard\\plain\\f0\\fs22\\sl278\\slmult1\\sa{after}{}{more}",
            place.look
        );
        self.out += &format!("\\li{}", place.left);
        match &place.sign {
            Some(sign) => self.out += &format!("\\fi-360{sign}"),
            None => self.out.push(' '),
        }
    }

    fn block(&mut self, block: &Block, place: &Place) {
        let after = match place.level {
            0 => 160,
            _ if place.tight => 60,
            _ => 120,
        };
        match block {
            Block::Paragraph(runs) => {
                self.start(place, "", after);
                self.runs(runs);
                self.out += "\\par\n";
            }
            Block::Heading(level, runs) => {
                self.headings += 1;
                let (n, level) = (self.headings, *level.min(&6) as usize);
                let look = format!(
                    "\\s{level}\\outlinelevel{}\\keepn\\sb320\\f2\\b\\fs{}",
                    level - 1,
                    SIZES[level - 1]
                );
                self.start(place, &look, 120);
                self.out += &format!("{{\\*\\bkmkstart heading{n}}}");
                self.runs(runs);
                self.out += &format!("{{\\*\\bkmkend heading{n}}}\\par\n");
            }
            Block::Rule => {
                let color = self.color("C8C8C8");
                self.start(
                    place,
                    &format!("\\brdrb\\brdrs\\brdrw15\\brdrcf{color}\\fs8"),
                    240,
                );
                self.out += "\\par\n";
            }
            Block::Code(language, text) => {
                let fill = self.office.color(gpui::black().opacity(0.045));
                let fill = self.color(&fill);
                let edge = format!("\\brdrs\\brdrw5\\brsp100\\brdrcf{fill}");
                let look = format!(
                    "\\s11\\f1\\fs19\\sl250\\cbpat{fill}\\brdrt{edge}\\brdrl{edge}\\brdrb{edge}\\brdrr{edge}"
                );
                self.start(place, &look, 200);
                for (i, line) in self.office.code(language, text).into_iter().enumerate() {
                    self.out += if i > 0 { "\\line\n" } else { "" };
                    for (text, color) in line {
                        match color {
                            Some(color) => {
                                let color = self.color(&color);
                                self.out += &format!("{{\\cf{color} ");
                                said(&text, &mut self.out);
                                self.out.push('}');
                            }
                            None => said(&text, &mut self.out),
                        }
                    }
                }
                self.out += "\\par\n";
            }
            Block::Quote(inside) => {
                let line = self.office.color(gpui::black().opacity(0.25));
                let (line, grey) = (self.color(&line), self.color("505050"));
                let look = format!("\\s10\\brdrl\\brdrs\\brdrw45\\brsp160\\brdrcf{line}\\cf{grey}");
                let place = Place {
                    left: place.left + 360,
                    look,
                    ..Place::default()
                };
                self.blocks(inside, &place);
            }
            Block::Callout(callout, title, inside) => {
                let color = callout.color(self.office.theme);
                let line = self.office.color(color);
                let fill = self.office.color(color.opacity(0.09));
                let (line, fill) = (self.color(&line), self.color(&fill));
                let place = Place {
                    left: place.left + 240,
                    look: format!("\\cbpat{fill}\\brdrl\\brdrs\\brdrw60\\brsp160\\brdrcf{line}"),
                    ..Place::default()
                };
                self.start(&place, &format!("\\keepn\\b\\cf{line}"), 0);
                self.runs(title);
                self.out += "\\par\n";
                self.blocks(inside, &place);
            }
            Block::List(list) => self.list(list, place),
            Block::Table(table) => self.table(table, place),
            Block::Diagram(drawing, source) => {
                let room = self.room - place.left as f32 / 20.;
                match self.office.diagram(drawing, room) {
                    Some((media, wide, tall)) => {
                        self.start(place, "\\qc", 200);
                        self.picture(&media, wide, tall);
                        self.out += "\\par\n";
                    }
                    None => self.block(&Block::Code(String::new(), source.clone()), place),
                }
            }
            Block::Middle(inside) => {
                let mut place = place.clone();
                place.look += "\\qc";
                self.blocks(inside, &place);
            }
        }
    }

    fn list(&mut self, list: &List, place: &Place) {
        self.lists.push(list.start);
        let (number, level) = (self.lists.len(), place.level.min(8));
        for (i, item) in list.items.iter().enumerate() {
            let sign = match (item.task, list.start) {
                (Some(ticked), _) => {
                    let sign = if ticked { 9745 } else { 9744 };
                    format!(" {{\\f3\\u{sign}?}}\\tab ")
                }
                (None, start) => {
                    let sign = match start {
                        Some(start) => format!("{}.", start + i as u64),
                        None => "\\u8226?".into(),
                    };
                    format!("\\ls{number}\\ilvl{level}{{\\listtext {sign}\\tab}}")
                }
            };
            let mut inner = Place {
                left: place.left + 360,
                level: place.level + 1,
                sign: Some(sign),
                tight: list.tight,
                look: place.look.clone(),
            };
            if !matches!(item.blocks.first(), Some(Block::Paragraph(_))) {
                self.block(&Block::Paragraph(Vec::new()), &inner);
                inner.sign = None;
            }
            self.blocks(&item.blocks, &inner);
        }
    }

    fn table(&mut self, table: &Table, place: &Place) {
        let widths = columns(table, self.room - place.left as f32 / 20.);
        let (dark, pale) = (self.color("909090"), self.color("D8D8D8"));
        for (i, row) in table.rows.iter().enumerate() {
            let line = if i == 0 { dark } else { pale };
            self.out += &format!(
                "\\trowd\\trgaph100\\trleft{}\\trpaddt60\\trpaddb60\\trpaddft3\\trpaddfb3",
                place.left
            );
            self.out += if i == 0 { "\\trhdr" } else { "" };
            let mut at = place.left as f32;
            for wide in &widths {
                at += wide * 20.;
                self.out += &format!(
                    "\\clbrdrb\\brdrs\\brdrw10\\brdrcf{line}\\cellx{}",
                    at as i32
                );
            }
            for ((cell, align), wide) in row.iter().zip(&table.aligns).zip(&widths) {
                let side = match align {
                    Align::None | Align::Left => "\\ql",
                    Align::Center => "\\qc",
                    Align::Right => "\\qr",
                };
                let bold = if i == 0 { "\\b" } else { "" };
                self.out += &format!("\n\\pard\\plain\\intbl\\f0\\fs22{side}{bold} ");
                let room = std::mem::replace(&mut self.room, wide - 11.);
                self.runs(cell);
                self.room = room;
                self.out += "\\cell";
            }
            self.out += "\\row\n";
        }
        self.out += "\\pard\\plain\\fs12\\par\n";
    }

    fn runs(&mut self, runs: &[Run]) {
        for run in runs {
            let to = run
                .link
                .as_ref()
                .and_then(|link| match link.strip_prefix('#') {
                    Some(name) => {
                        let name = crate::md::anchor(&crate::file::from_link(name));
                        Some(format!("\\\\l \"heading{}\"", self.anchors.get(&name)?))
                    }
                    None => {
                        let mut to = String::new();
                        crate::html::address(&(self.office.link)(link), &mut to);
                        let mut out = String::new();
                        said(&to.replace("&amp;", "&"), &mut out);
                        Some(format!("\"{out}\""))
                    }
                });
            let accent = self.office.color(self.office.theme.accent);
            if let Some(to) = &to {
                let color = self.color(&accent);
                self.out += &format!(
                    "{{\\field{{\\*\\fldinst HYPERLINK {to}}}{{\\fldrslt {{\\ul\\cf{color} "
                );
            }
            self.run(run);
            self.out += if to.is_some() { "}}}" } else { "" };
        }
    }

    fn run(&mut self, run: &Run) {
        match &run.what {
            What::Text(text) => {
                let looks = self.looks(run.style);
                if looks.is_empty() {
                    return said(text, &mut self.out);
                }
                self.out += &format!("{{{looks} ");
                said(text, &mut self.out);
                self.out.push('}');
            }
            What::Break => self.out += "\\line\n",
            What::Note(n) => {
                self.out += "{\\super\\chftn}{\\footnote\\pard\\plain\\f0\\fs19{\\super\\chftn} ";
                let mut runs = Vec::new();
                for block in self.doc.notes.get(n - 1).into_iter().flatten() {
                    if !runs.is_empty() {
                        runs.push(Run {
                            what: What::Break,
                            style: Style::default(),
                            link: None,
                        });
                    }
                    super::from_html::lined(block.clone(), &mut runs);
                }
                // One in another isn't allowed.
                runs.retain(|r| !matches!(r.what, What::Note(_)));
                self.runs(&runs);
                self.out.push('}');
            }
            What::Picture(picture) => match self.office.picture(picture, self.room) {
                Some((media, wide, tall)) => self.picture(&media, wide, tall),
                None => said(&picture.alt, &mut self.out),
            },
        }
    }

    fn looks(&mut self, style: Style) -> String {
        let mark = if style.mark { self.color("FFF3A3") } else { 0 };
        let marked = format!("\\chshdng0\\chcbpat{mark}\\cb{mark}\\highlight{mark}");
        let all = [
            (style.bold, "\\b"),
            (style.italic, "\\i"),
            (style.strike, "\\strike"),
            (style.under, "\\ul"),
            (style.code, "\\f1\\fs20"),
            (style.small, "\\fs18"),
            (style.sup, "\\super"),
            (style.sub, "\\sub"),
            (style.mark, &marked),
        ];
        all.into_iter()
            .filter(|(on, _)| *on)
            .map(|(_, look)| look)
            .collect()
    }

    fn picture(&mut self, media: &std::rc::Rc<Media>, wide: f32, tall: f32) {
        // It knows no GIF.
        let png;
        let media = match media.kind {
            "gif" => match (self.office.decode)(media) {
                Some((w, h, pixels)) => {
                    png = super::media::png(w, h, &pixels);
                    &png
                }
                None => return,
            },
            _ => &media.data,
        };
        let kind = if media.starts_with(b"\x89PNG") {
            "pngblip"
        } else {
            "jpegblip"
        };
        self.out += &format!(
            "{{\\pict\\{kind}\\picwgoal{}\\pichgoal{}\n",
            (wide * 20.) as i32,
            (tall * 20.) as i32
        );
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        for (i, byte) in media.iter().enumerate() {
            self.out.push(DIGITS[(byte >> 4) as usize] as char);
            self.out.push(DIGITS[(byte & 15) as usize] as char);
            self.out.push_str(if i % 64 == 63 { "\n" } else { "" });
        }
        self.out.push('}');
    }
}
