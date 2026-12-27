//! To a web page that is all in one file, and looks as the page does in annie.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use gpui::{FontWeight, Hsla};

use super::media::base64;
use super::{Anchors, Block, Doc, List, Media, Picture, Run, Style, Table, What};
use crate::code;
use crate::diagram::{Drawing, Hue, Ink, Shape, Step, Stroke};
use crate::font;
use crate::html::{address, escape};
use crate::md::Align;
use crate::page;
use crate::theme::Theme;

/// How a page goes together with what it needs.
pub struct Wish<'a> {
    pub theme: &'a Theme,
    /// Puts pictures and fonts in the file itself. Otherwise `place` says where each
    /// picture is.
    pub whole: bool,
    pub place: &'a dyn Fn(&Rc<Media>) -> String,
    /// What links lead to instead.
    pub link: &'a dyn Fn(&str) -> String,
    /// For readers of books: XML, and as few looks as the reader leaves room for.
    pub book: bool,
}

pub fn write(doc: &Doc, wish: &Wish) -> String {
    let mut page = Page::new(wish);
    page.document(doc);
    let body = page.out;
    let language = doc
        .fields
        .iter()
        .find(|f| f.0 == "lang" || f.0 == "language");
    let language = language.map_or("en", |(_, l)| l.as_str());
    let mut out = String::from("<!DOCTYPE html>\n<html lang=\"");
    escape(language, &mut out);
    out.push_str("\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    for (name, value) in &doc.fields {
        if ["author", "description", "keywords"].contains(&name.as_str()) && !value.is_empty() {
            out.push_str(&format!("<meta name=\"{name}\" content=\""));
            escape(value, &mut out);
            out.push_str("\">\n");
        }
    }
    out.push_str("<title>");
    escape(&doc.title, &mut out);
    out.push_str("</title>\n<style>\n");
    if wish.whole {
        out.push_str(&fonts(&body, wish.theme));
    }
    out.push_str(&sheet(wish.theme, false));
    out.push_str("</style>\n</head>\n<body>\n<main>\n");
    out.push_str(&body);
    out.push_str("</main>\n</body>\n</html>\n");
    out
}

pub fn css(color: Hsla) -> String {
    let c = color.to_rgb();
    let part = |v: f32| (v * 255.).round() as u8;
    match color.a >= 0.999 {
        true => format!("#{:02x}{:02x}{:02x}", part(c.r), part(c.g), part(c.b)),
        false => format!(
            "rgba({},{},{},{:.3})",
            part(c.r),
            part(c.g),
            part(c.b),
            color.a
        ),
    }
}

/// The fonts of the page with the letters that it has, if they are annie's own.
fn fonts(body: &str, theme: &Theme) -> String {
    let mut letters: BTreeSet<char> = body.chars().filter(|c| !c.is_control()).collect();
    letters.extend("•◦▪✓☐☑↩0123456789".chars());
    let (prose, heads, mono) = families(theme);
    let mut out = String::new();
    for (family, weight, leans, data) in font::OWN {
        let used = [prose.as_str(), &heads, &mono].contains(family);
        let bold = *weight > 400;
        let marks: &[&str] = match (bold, leans) {
            (false, false) => &[""],
            (false, true) => &["<em>", "class=\"tc", "italic"],
            (true, false) => &["<strong>", "<h", "<th", "class=\"title", "font-weight"],
            (true, true) => &["<em><strong>", "<strong><em>"],
        };
        let mono = *family == "JetBrains Mono";
        if !used || mono && !body.contains("<code") || !marks.iter().any(|m| body.contains(m)) {
            continue;
        }
        let Some(face) = font::Face::new((*data).into(), 0) else {
            continue;
        };
        let glyphs = letters.iter().map(|c| face.glyph(*c)).collect();
        let small = font::woff(&face.less(&glyphs, Some(&letters)));
        let weights = if bold { "500 800" } else { "400" };
        let style = if *leans { "italic" } else { "normal" };
        out.push_str(&format!(
            "@font-face{{font-family:\"{family}\";font-weight:{weights};font-style:{style};\
             src:url(data:font/woff;base64,{}) format(\"woff\")}}\n",
            base64(&small)
        ));
    }
    out
}

fn families(theme: &Theme) -> (String, String, String) {
    let named = |font: &Option<gpui::SharedString>, other: &str| {
        font.as_ref()
            .map_or(other.to_owned(), |f| f.replace(['"', '\\', '<'], ""))
    };
    let prose = named(&theme.kind.font, "Inter");
    let heads = named(&theme.kind.heading_font, &prose);
    (prose, heads, named(&theme.kind.code_font, "JetBrains Mono"))
}

/// The style sheet for a theme. A book's reader has its own page and colors.
pub fn sheet(theme: &Theme, book: bool) -> String {
    let text = |much: f32| css(theme.text.opacity(much));
    let (prose, heads, mono) = families(theme);
    let line = 27. / 16.5 * theme.kind.line_spacing.map_or(1., |s| s / (27. / 16.5));
    let size = theme.kind.text_size.unwrap_or(16.5);
    let weight = theme.kind.heading_weight.unwrap_or(FontWeight::SEMIBOLD).0;
    let mut out = String::new();
    let mut put = |rule: String| {
        out.push_str(&rule);
        out.push('\n');
    };
    if !book {
        let scheme = if theme.background.l < 0.5 {
            "dark"
        } else {
            "light"
        };
        put(format!(
            "html{{color-scheme:{scheme};background:{};-webkit-text-size-adjust:100%}}",
            css(theme.background)
        ));
        put(format!(
            "body{{margin:0;color:{};font:{size}px/{line:.3} \"{prose}\",system-ui,\"Segoe UI\",\
             Roboto,sans-serif;overflow-wrap:break-word}}",
            css(theme.text)
        ));
        put("main{max-width:43em;margin:0 auto;padding:3.5em 1.5em 6em}".into());
        put(format!(
            "::selection{{background:{}}}",
            css(theme.selection)
        ));
    }
    put("p,ul,ol,table,pre,blockquote,figure,.callout{margin:0 0 1.15em}".into());
    put(format!(
        "h1,h2,h3,h4,h5,h6{{font-family:\"{heads}\",system-ui,sans-serif;font-weight:{weight};\
         line-height:1.35;margin:1.7em 0 .6em;break-after:avoid}}"
    ));
    put("main>:first-child{margin-top:0}".into());
    let sizes = [1.76, 1.39, 1.18, 1.03, 0.91, 0.91];
    for (i, size) in sizes.iter().enumerate() {
        put(format!("h{}{{font-size:{size}em}}", i + 1));
    }
    put(format!(
        "a{{color:{0};text-decoration-color:{1};text-underline-offset:.18em}}",
        css(theme.accent),
        css(theme.accent.opacity(0.4))
    ));
    put(format!(
        "hr{{border:0;border-top:1.5px solid {};margin:2em 0}}",
        text(0.16)
    ));
    put(format!(
        "code,pre{{font-family:\"{mono}\",ui-monospace,Consolas,monospace;font-size:.88em;\
         font-variant-ligatures:none}}"
    ));
    put(format!(
        "code{{background:{};border-radius:4px;padding:.12em .3em}}",
        text(0.07)
    ));
    put(format!(
        "pre{{background:{};border-radius:8px;padding:.9em 1.1em;line-height:1.55;\
         overflow-x:auto;font-size:.85em}}",
        text(0.045)
    ));
    put("pre code{background:none;padding:0;font-size:1em}".into());
    put(format!(
        "blockquote{{margin-left:0;padding-left:1.2em;border-left:3px solid {}}}",
        css(theme.accent.opacity(0.45))
    ));
    put("blockquote>:last-child,.callout>:last-child,li>:last-child{margin-bottom:0}".into());
    put(".callout{border-radius:8px;padding:.8em 1.1em}".into());
    put(".callout .title{font-weight:600;margin-bottom:.4em}".into());
    for callout in page::Callout::ALL {
        let color = callout.color(theme);
        put(format!(
            ".{0}{{background:{1}}}.{0} .title{{color:{2}}}",
            callout.name(),
            css(color.opacity(0.09)),
            css(color)
        ));
    }
    put("ul,ol{padding-left:1.7em}li{margin:.3em 0}li>ul,li>ol{margin:.3em 0}".into());
    put("li.task{list-style:none}li.task>.box,li.task>p>.box{margin-left:-1.55em;margin-right:.5em}".into());
    put(format!(".box{{color:{}}}", css(theme.accent)));
    put("table{border-collapse:collapse;font-size:.95em;display:block;overflow-x:auto}".into());
    put(format!(
        "th,td{{padding:.45em .9em;border-bottom:1px solid {};text-align:left;vertical-align:top}}\
         th{{font-weight:600;border-bottom-color:{}}}",
        text(0.12),
        text(0.3)
    ));
    put("img,svg{max-width:100%;height:auto;border-radius:6px;vertical-align:middle}".into());
    put("p>img:only-child{display:block}".into());
    put(format!(
        "mark{{background:{};color:inherit;border-radius:3px;padding:.05em .2em}}",
        css(theme.yellow.opacity(0.28))
    ));
    put("sup,sub{line-height:0;font-size:.74em}.middle{text-align:center}".into());
    put(".middle img,.middle table{display:inline-block}.diagram{text-align:center}".into());
    put(format!(
        ".notes{{margin-top:3em;border-top:1px solid {};padding-top:1em;font-size:.9em}}",
        text(0.2)
    ));
    if !book {
        put(".diagram svg text{white-space:pre}".into());
        put(
            "@media print{html{background:none}main{max-width:none;padding:0}\
             pre,table,.callout,.diagram,img{break-inside:avoid}pre{white-space:pre-wrap}}"
                .into(),
        );
    }
    out
}

pub struct Page<'a> {
    wish: &'a Wish<'a>,
    pub out: String,
    anchors: Anchors,
    /// How often each footnote was mentioned.
    pub uses: BTreeMap<usize, usize>,
}

impl<'a> Page<'a> {
    pub fn new(wish: &'a Wish<'a>) -> Self {
        Page {
            wish,
            out: String::new(),
            anchors: Anchors::default(),
            uses: BTreeMap::new(),
        }
    }

    fn put(&mut self, text: &str) {
        self.out.push_str(text);
    }

    pub fn document(&mut self, doc: &Doc) {
        self.blocks(&doc.blocks);
        if doc.notes.is_empty() {
            return;
        }
        self.put("<section class=\"notes\">\n");
        self.notes(&doc.notes, &|_| String::new());
        self.put("</section>\n");
    }

    /// `file` has the place of the page that each is mentioned on.
    pub fn notes(&mut self, notes: &[Vec<Block>], file: &dyn Fn(usize) -> String) {
        self.put("<ol>\n");
        for (i, note) in notes.iter().enumerate() {
            let n = i + 1;
            self.put(&format!("<li id=\"note-{n}\">\n"));
            let back = format!("<a href=\"{}#use-{n}\">↩</a>", file(n));
            self.blocks(note);
            // In the last paragraph, not under it.
            match self.out.strip_suffix("</p>\n") {
                Some(rest) => {
                    self.out.truncate(rest.len());
                    self.put(&format!(" {back}</p>\n"));
                }
                None => self.put(&back),
            }
            self.put("</li>\n");
        }
        self.put("</ol>\n");
    }

    pub fn blocks(&mut self, blocks: &[Block]) {
        blocks.iter().for_each(|b| self.block(b));
    }

    fn block(&mut self, block: &Block) {
        match block {
            Block::Paragraph(runs) => {
                self.put("<p>");
                self.runs(runs);
                self.put("</p>\n");
            }
            Block::Heading(level, runs) => {
                let id = self.anchors.next(&super::words(runs));
                self.put(&format!("<h{level} id=\""));
                escape(&id, &mut self.out);
                self.put("\">");
                self.runs(runs);
                self.put(&format!("</h{level}>\n"));
            }
            Block::Rule => self.put(if self.wish.book { "<hr/>\n" } else { "<hr>\n" }),
            Block::Code(language, text) => self.code(language, text),
            Block::Quote(inside) => {
                self.put("<blockquote>\n");
                self.blocks(inside);
                self.put("</blockquote>\n");
            }
            Block::Callout(callout, title, inside) => {
                let name = callout.name();
                self.put(&format!(
                    "<div class=\"callout {name}\">\n<p class=\"title\">"
                ));
                self.runs(title);
                self.put("</p>\n");
                self.blocks(inside);
                self.put("</div>\n");
            }
            Block::List(list) => self.list(list),
            Block::Table(table) => self.table(table),
            Block::Diagram(drawing, _) => {
                self.put("<figure class=\"diagram\">\n");
                let svg = svg(drawing, self.wish.theme, None);
                self.put(&svg);
                self.put("</figure>\n");
            }
            Block::Middle(inside) => {
                self.put("<div class=\"middle\">\n");
                self.blocks(inside);
                self.put("</div>\n");
            }
        }
    }

    fn code(&mut self, language: &str, text: &str) {
        self.put("<pre><code");
        if !language.is_empty() {
            self.put(" class=\"language-");
            escape(language, &mut self.out);
            self.put("\"");
        }
        self.put(">");
        let tones = code::tones(language, text.split('\n'));
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                self.put("\n");
            }
            let mut at = 0;
            for (range, tone) in tones.get(i).map_or(&[][..], |t| t) {
                escape(&line[at..range.start], &mut self.out);
                let (color, bold, italic) = self.wish.theme.look_of(*tone);
                // A book's reader has colors of its own.
                let color = if self.wish.book {
                    "inherit".into()
                } else {
                    css(color)
                };
                self.put(&format!("<span style=\"color:{color}"));
                self.put(if bold { ";font-weight:700" } else { "" });
                self.put(if italic { ";font-style:italic" } else { "" });
                self.put("\">");
                escape(&line[range.clone()], &mut self.out);
                self.put("</span>");
                at = range.end;
            }
            escape(&line[at..], &mut self.out);
        }
        self.put("\n</code></pre>\n");
    }

    fn list(&mut self, list: &List) {
        let name = if list.start.is_some() { "ol" } else { "ul" };
        match list.start {
            Some(n) if n != 1 => self.put(&format!("<ol start=\"{n}\">\n")),
            _ => self.put(&format!("<{name}>\n")),
        }
        for item in &list.items {
            self.put(if item.task.is_some() {
                "<li class=\"task\">"
            } else {
                "<li>"
            });
            let mut sign = item.task.map(|ticked| match ticked {
                true => "<span class=\"box\">☑</span>",
                false => "<span class=\"box\">☐</span>",
            });
            for (i, block) in item.blocks.iter().enumerate() {
                match block {
                    Block::Paragraph(runs) => {
                        self.put(if list.tight { "" } else { "<p>" });
                        self.put(sign.take().unwrap_or(""));
                        self.runs(runs);
                        self.put(if list.tight { "" } else { "</p>" });
                        self.put(if i + 1 < item.blocks.len() { "\n" } else { "" });
                    }
                    block => {
                        self.put(sign.take().unwrap_or(""));
                        self.block(block);
                    }
                }
            }
            self.put(sign.take().unwrap_or(""));
            self.put("</li>\n");
        }
        self.put(&format!("</{name}>\n"));
    }

    fn table(&mut self, table: &Table) {
        self.put("<table>\n<thead>\n");
        for (i, row) in table.rows.iter().enumerate() {
            let name = if i == 0 { "th" } else { "td" };
            self.put("<tr>");
            for (cell, align) in row.iter().zip(&table.aligns) {
                let side = match align {
                    Align::None | Align::Left => "",
                    Align::Center => " style=\"text-align:center\"",
                    Align::Right => " style=\"text-align:right\"",
                };
                self.put(&format!("<{name}{side}>"));
                self.runs(cell);
                self.put(&format!("</{name}>"));
            }
            self.put("</tr>\n");
            if i == 0 {
                self.put("</thead>\n<tbody>\n");
            }
        }
        self.put("</tbody>\n</table>\n");
    }

    fn runs(&mut self, runs: &[Run]) {
        let mut link: Option<&Rc<str>> = None;
        for run in runs {
            if run.link.as_ref() != link {
                if link.is_some() {
                    self.put("</a>");
                }
                link = run.link.as_ref();
                if let Some(to) = link {
                    self.put("<a href=\"");
                    address(&(self.wish.link)(to), &mut self.out);
                    self.put("\">");
                }
            }
            self.run(run);
        }
        if link.is_some() {
            self.put("</a>");
        }
    }

    fn run(&mut self, run: &Run) {
        let tags = tags(run.style);
        match &run.what {
            What::Text(text) => {
                tags.iter().for_each(|t| self.put(&format!("<{t}>")));
                escape(text, &mut self.out);
                tags.iter().rev().for_each(|t| self.put(&format!("</{t}>")));
            }
            What::Break => self.put(if self.wish.book { "<br/>\n" } else { "<br>\n" }),
            What::Note(number) => {
                let uses = self.uses.entry(*number).or_default();
                *uses += 1;
                let id = match uses {
                    1 => format!("use-{number}"),
                    n => format!("use-{number}-{n}"),
                };
                let (file, kind) = match self.wish.book {
                    true => ("notes.xhtml", " epub:type=\"noteref\""),
                    false => ("", ""),
                };
                self.put(&format!(
                    "<sup><a href=\"{file}#note-{number}\" id=\"{id}\"{kind}>{number}</a></sup>"
                ));
            }
            What::Picture(picture) => self.picture(picture),
        }
    }

    fn picture(&mut self, picture: &Picture) {
        // A book has to have everything in it.
        if self.wish.book && picture.media.is_none() {
            return escape(&picture.alt, &mut self.out);
        }
        self.put("<img src=\"");
        match &picture.media {
            Some(media) if self.wish.whole => {
                let data = base64(&media.data);
                self.put(&format!("data:{};base64,{data}", media.mime()));
            }
            Some(media) => {
                let place = (self.wish.place)(media);
                address(&place, &mut self.out);
            }
            None => address(&picture.url, &mut self.out),
        }
        self.put("\" alt=\"");
        escape(&picture.alt, &mut self.out);
        self.put("\"");
        if let Some(width) = picture.width {
            self.put(&format!(" width=\"{}\"", width.round()));
        }
        self.put(if self.wish.book { "/>" } else { ">" });
    }
}

fn tags(style: Style) -> Vec<&'static str> {
    let all = [
        (style.mark, "mark"),
        (style.italic, "em"),
        (style.bold, "strong"),
        (style.strike, "del"),
        (style.under, "u"),
        (style.small, "small"),
        (style.sup, "sup"),
        (style.sub, "sub"),
        (style.code, "code"),
    ];
    all.into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, tag)| tag)
        .collect()
}

/// Steps as an SVG path has them, moved and made larger.
pub fn path(steps: &[Step], x: f32, y: f32, size: f32, out: &mut String) {
    let mut put = |letter: char, spots: &[&crate::diagram::Spot]| {
        out.push(letter);
        for (i, spot) in spots.iter().enumerate() {
            let gap = if i > 0 { " " } else { "" };
            out.push_str(&format!(
                "{gap}{:.2} {:.2}",
                spot.x * size + x,
                spot.y * size + y
            ));
        }
    };
    for step in steps {
        match step {
            Step::Move(a) => put('M', &[a]),
            Step::Line(a) => put('L', &[a]),
            Step::Curve(a, b, c) => put('C', &[a, b, c]),
            Step::Close => put('Z', &[]),
        }
    }
}

/// A diagram as a picture with more pixels than it is wide, and its words as shapes, so
/// that it looks the same everywhere.
pub fn drawn(drawing: &Drawing, theme: &Theme, decode: super::Decode) -> Option<Media> {
    let faces = [font::own(0), font::own(2)];
    let svg = svg(drawing, theme, Some(&faces));
    let media = Media::new(svg.into_bytes())?;
    let (wide, tall, pixels) = decode(&media)?;
    Some(Media {
        data: super::media::png(wide, tall, &pixels),
        kind: "png",
        ..media
    })
}

/// A diagram as a picture of lines and words, or of lines only if there are fonts to make
/// them from.
pub fn svg(drawing: &Drawing, theme: &Theme, faces: Option<&[font::Face; 2]>) -> String {
    let (wide, tall) = (drawing.wide.ceil(), drawing.tall.ceil());
    let family = families(theme).0;
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{wide}\" height=\"{tall}\" \
         viewBox=\"0 0 {wide} {tall}\" font-family=\"{family},system-ui,sans-serif\">\n"
    );
    let ink = |what: &str, Ink(hue, much): Ink| {
        let color = page::diagram::color(theme, Ink(hue, 1.));
        let much = much
            * if matches!(hue, Hue::Rgb(_)) {
                1.
            } else {
                color.a
            };
        let color = css(color.opacity(1.));
        match much < 0.999 {
            true => format!(" {what}=\"{color}\" {what}-opacity=\"{much:.2}\""),
            false => format!(" {what}=\"{color}\""),
        }
    };
    let looks = |fill: &Option<Ink>, stroke: &Option<Stroke>| {
        let mut out = fill.map_or(" fill=\"none\"".into(), |f| ink("fill", f));
        if let Some(stroke) = stroke {
            out += &ink("stroke", stroke.ink);
            out += &format!(" stroke-width=\"{}\"", stroke.width);
            out += if stroke.dashed {
                " stroke-dasharray=\"4.5 3.6\""
            } else {
                ""
            };
        }
        out
    };
    for shape in &drawing.shapes {
        match shape {
            Shape::Rect {
                area,
                round,
                fill,
                stroke,
            } => {
                let round = round.min(area.w / 2.).min(area.h / 2.);
                out += &format!(
                    "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"{round:.1}\"{}/>\n",
                    area.x,
                    area.y,
                    area.w,
                    area.h,
                    looks(fill, stroke)
                );
            }
            Shape::Path {
                steps,
                fill,
                stroke,
            } => {
                out += "<path d=\"";
                path(steps, 0., 0., 1., &mut out);
                out += &format!("\"{}/>\n", looks(fill, stroke));
            }
            Shape::Text {
                at,
                text,
                size,
                bold,
                ink: color,
                align,
            } => {
                if let Some(faces) = faces {
                    let face = &faces[*bold as usize];
                    let (glyphs, wide) = face.set(text);
                    out += "<path d=\"";
                    for (glyph, x) in glyphs {
                        let x = at.x + (x - wide * align) * size;
                        path(&face.drawn(glyph), x, at.y + size * 0.36, *size, &mut out);
                    }
                    out += &format!("\"{}/>\n", ink("fill", *color));
                    continue;
                }
                let anchor = match *align {
                    a if a < 0.25 => "",
                    a if a < 0.75 => " text-anchor=\"middle\"",
                    _ => " text-anchor=\"end\"",
                };
                let weight = if *bold { " font-weight=\"600\"" } else { "" };
                out += &format!(
                    "<text x=\"{:.1}\" y=\"{:.1}\" font-size=\"{size}\"{weight}{anchor}{}>",
                    at.x,
                    at.y + size * 0.36,
                    ink("fill", *color)
                );
                escape(text, &mut out);
                out += "</text>\n";
            }
        }
    }
    out + "</svg>\n"
}
