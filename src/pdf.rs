//! Pages of letters, shapes and pictures, and writing them down as a PDF.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use gpui::Hsla;

use crate::convert::{Decode, Media};
use crate::diagram::{Area, Step};
use crate::flate::zlib;
use crate::font::Face;

/// Something on a page. Measures are points from its top left corner.
#[derive(Clone, Debug)]
pub enum Mark {
    /// Letters on a line: each glyph, how far it is from `x`, and what it stands for.
    Text {
        face: usize,
        size: f32,
        color: Hsla,
        x: f32,
        y: f32,
        glyphs: Vec<(u16, f32, char)>,
    },
    Shape {
        steps: Vec<Step>,
        fill: Option<Hsla>,
        /// Its width, and whether it is dashed.
        stroke: Option<(Hsla, f32, bool)>,
    },
    Picture(Rc<Media>, Area),
    /// Where a click leads: `#` and a name for a place in the document, or an address.
    Link(Area, Rc<str>),
}

/// A heading, and where it is.
#[derive(Clone, Debug)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    pub name: String,
    pub page: usize,
    pub y: f32,
}

pub struct Print {
    pub wide: f32,
    pub tall: f32,
    pub pages: Vec<Vec<Mark>>,
    pub faces: Vec<Rc<Face>>,
    /// Behind it all, if the paper isn't white.
    pub background: Option<Hsla>,
    pub headings: Vec<Heading>,
}

/// What a PDF says about itself.
pub struct About<'a> {
    pub title: &'a str,
    pub author: &'a str,
    pub language: &'a str,
    /// Whether readers can show the headings beside the pages.
    pub bookmarks: bool,
}

struct File {
    out: Vec<u8>,
    /// Where each object begins. The first is number 1.
    places: Vec<usize>,
}

impl File {
    /// A number for an object that is written later.
    fn later(&mut self) -> usize {
        self.places.push(0);
        self.places.len()
    }

    fn put(&mut self, number: usize, text: &str) {
        self.places[number - 1] = self.out.len();
        self.out
            .extend(format!("{number} 0 obj\n{text}\nendobj\n").into_bytes());
    }

    fn add(&mut self, text: &str) -> usize {
        let number = self.later();
        self.put(number, text);
        number
    }

    /// Data that is packed already, with what else there is to say of it.
    fn stream(&mut self, about: &str, data: &[u8]) -> usize {
        let number = self.later();
        self.places[number - 1] = self.out.len();
        let head = format!(
            "{number} 0 obj\n<<{about}/Length {}>>\nstream\n",
            data.len()
        );
        self.out.extend(head.into_bytes());
        self.out.extend(data);
        self.out.extend(b"\nendstream\nendobj\n");
        number
    }

    fn packed(&mut self, about: &str, data: &[u8]) -> usize {
        self.stream(&format!("{about}/Filter/FlateDecode"), &zlib(data))
    }
}

/// Text as PDFs have it outside of pages.
fn text(s: &str) -> String {
    let units = s.encode_utf16().map(|u| format!("{u:04X}"));
    format!("<FEFF{}>", units.collect::<String>())
}

/// A number with no more digits than show.
fn short(n: f32) -> String {
    let s = format!("{n:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_owned() }
}

pub fn write(print: &Print, about: &About, decode: Decode) -> Vec<u8> {
    let mut file = File {
        out: b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec(),
        places: Vec::new(),
    };
    let (catalog, tree) = (file.later(), file.later());
    let mut fonts: HashMap<usize, Used> = HashMap::new();
    let mut pictures: Vec<(Rc<Media>, usize)> = Vec::new();
    let mut alphas: BTreeMap<u16, usize> = BTreeMap::new();
    let numbers: Vec<usize> = print.pages.iter().map(|_| file.later()).collect();
    let resources = file.later();
    let find = |name: &str| print.headings.iter().find(|h| h.name == name);
    let goal = |page: usize, y: f32| {
        let up = print.tall - y + 14.;
        format!("[{} 0 R/XYZ 0 {} null]", numbers[page], short(up))
    };

    for (marks, number) in print.pages.iter().zip(&numbers) {
        let mut page = Sheet {
            print,
            out: String::new(),
            fonts: &mut fonts,
            alphas: &mut alphas,
            color: [None; 2],
            alpha: 1.,
        };
        let mut links = Vec::new();
        if let Some(color) = print.background {
            page.fill(color);
            page.say(&format!("0 0 {} {} re f\n", print.wide, print.tall));
        }
        for mark in marks {
            match mark {
                Mark::Text { .. } => page.text(mark),
                Mark::Shape {
                    steps,
                    fill,
                    stroke,
                } => page.shape(steps, *fill, *stroke),
                Mark::Picture(media, area) => {
                    let known = pictures.iter().position(|p| Rc::ptr_eq(&p.0, media));
                    let i = known.or_else(|| {
                        let number = picture(&mut file, media, decode)?;
                        pictures.push((media.clone(), number));
                        Some(pictures.len() - 1)
                    });
                    if let Some(i) = i {
                        page.solid(1.);
                        page.say(&format!(
                            "q {} 0 0 {} {} {} cm /P{i} Do Q\n",
                            short(area.w),
                            short(area.h),
                            short(area.x),
                            short(print.tall - area.y - area.h)
                        ));
                    }
                }
                Mark::Link(area, to) => {
                    let leads = match to.strip_prefix('#') {
                        Some(name) => find(name).map(|h| format!("/Dest{}", goal(h.page, h.y))),
                        None => {
                            let mut url = String::new();
                            crate::html::address(to, &mut url);
                            let url = url.replace("&amp;", "&");
                            let url = url.replace('(', "\\(").replace(')', "\\)");
                            Some(format!("/A<</S/URI/URI({url})>>"))
                        }
                    };
                    let place = format!(
                        "/Rect[{} {} {} {}]",
                        short(area.x),
                        short(print.tall - area.y - area.h),
                        short(area.x + area.w),
                        short(print.tall - area.y)
                    );
                    links.extend(
                        leads.map(|l| {
                            format!("<</Type/Annot/Subtype/Link{place}/Border[0 0 0]{l}>>")
                        }),
                    );
                }
            }
        }
        let out = page.out;
        let content = file.packed("", out.as_bytes());
        let links: Vec<String> = links
            .iter()
            .map(|link| format!("{} 0 R", file.add(link)))
            .collect();
        let links = match links.is_empty() {
            true => String::new(),
            false => format!("/Annots[{}]", links.join(" ")),
        };
        file.put(
            *number,
            &format!(
                "<</Type/Page/Parent {tree} 0 R/MediaBox[0 0 {} {}]/Contents {content} 0 R\
                 /Resources {resources} 0 R{links}>>",
                short(print.wide),
                short(print.tall)
            ),
        );
    }

    let mut list = String::from("<</Font<<");
    let mut all: Vec<_> = fonts.into_iter().collect();
    all.sort_by_key(|f| f.0);
    for (i, used) in all {
        let number = used.write(&mut file, &print.faces[i], i);
        list += &format!("/F{i} {number} 0 R");
    }
    list += ">>/XObject<<";
    for (i, (_, number)) in pictures.iter().enumerate() {
        list += &format!("/P{i} {number} 0 R");
    }
    list += ">>/ExtGState<<";
    for (alpha, i) in &alphas {
        let much = short(*alpha as f32 / 100.);
        list += &format!("/G{i}<</ca {much}/CA {much}>>");
    }
    file.put(resources, &(list + ">>>>"));

    let kids: Vec<String> = numbers.iter().map(|n| format!("{n} 0 R")).collect();
    let count = kids.len();
    let kids = kids.join(" ");
    file.put(tree, &format!("<</Type/Pages/Count {count}/Kids[{kids}]>>"));
    let bookmarks = match about.bookmarks && !print.headings.is_empty() {
        true => {
            let top = outlines(&mut file, &print.headings, &goal);
            format!("/Outlines {top} 0 R/PageMode/UseOutlines")
        }
        false => String::new(),
    };
    file.put(
        catalog,
        &format!(
            "<</Type/Catalog/Pages {tree} 0 R/Lang{}/ViewerPreferences<</DisplayDocTitle \
             true>>{bookmarks}>>",
            text(about.language)
        ),
    );
    let when = crate::convert::when().replace(['-', ':', 'T'], "");
    let info = file.add(&format!(
        "<</Title{}/Author{}/Creator(annie)/Producer(annie)/CreationDate(D:{when})>>",
        text(about.title),
        text(about.author)
    ));

    let start = file.out.len();
    let size = file.places.len() + 1;
    let mut end = format!("xref\n0 {size}\n0000000000 65535 f \n");
    for place in &file.places {
        end += &format!("{place:010} 00000 n \n");
    }
    end += &format!(
        "trailer\n<</Size {size}/Root {catalog} 0 R/Info {info} 0 R>>\nstartxref\n{start}\n%%EOF\n"
    );
    file.out.extend(end.into_bytes());
    file.out
}

/// The headings as a tree, which is what bookmarks are.
fn outlines(file: &mut File, headings: &[Heading], goal: &dyn Fn(usize, f32) -> String) -> usize {
    let top = file.later();
    let numbers: Vec<usize> = headings.iter().map(|_| file.later()).collect();
    let above = |i: usize| {
        (0..i)
            .rev()
            .find(|a| headings[*a].level < headings[i].level)
    };
    let parents: Vec<Option<usize>> = (0..headings.len()).map(above).collect();
    let inside = |parent: Option<usize>| -> Vec<usize> {
        let own = parents.iter().enumerate().filter(|(_, p)| **p == parent);
        own.map(|(i, _)| i).collect()
    };
    let ends = |inside: &[usize]| match (inside.first(), inside.last()) {
        (Some(a), Some(b)) => format!("/First {} 0 R/Last {} 0 R", numbers[*a], numbers[*b]),
        _ => String::new(),
    };
    for (i, heading) in headings.iter().enumerate() {
        let beside = inside(parents[i]);
        let at = beside.iter().position(|b| *b == i).unwrap_or(0);
        let near = |name: &str, at: Option<&usize>| {
            at.map_or(String::new(), |a| format!("/{name} {} 0 R", numbers[*a]))
        };
        let own = inside(Some(i));
        // Closed until it is asked for.
        let count = match own.len() {
            0 => String::new(),
            n => format!("/Count -{n}"),
        };
        let text = format!(
            "<</Title{}/Parent {} 0 R/Dest{}{}{}{}{count}>>",
            text(heading.text.trim()),
            parents[i].map_or(top, |p| numbers[p]),
            goal(heading.page, heading.y),
            near("Prev", at.checked_sub(1).and_then(|a| beside.get(a))),
            near("Next", beside.get(at + 1)),
            ends(&own)
        );
        file.put(numbers[i], &text);
    }
    let first = inside(None);
    let text = format!("<</Type/Outlines{}/Count {}>>", ends(&first), first.len());
    file.put(top, &text);
    top
}

/// A page as it is being written.
struct Sheet<'a> {
    print: &'a Print,
    out: String,
    fonts: &'a mut HashMap<usize, Used>,
    alphas: &'a mut BTreeMap<u16, usize>,
    /// What it fills and draws lines with now.
    color: [Option<[u8; 3]>; 2],
    alpha: f32,
}

impl Sheet<'_> {
    fn say(&mut self, what: &str) {
        self.out += what;
    }

    fn solid(&mut self, alpha: f32) {
        if self.alpha != alpha {
            self.alpha = alpha;
            let count = self.alphas.len();
            let alpha = (alpha * 100.).round() as u16;
            let i = *self.alphas.entry(alpha).or_insert(count);
            self.say(&format!("/G{i} gs\n"));
        }
    }

    fn take(&mut self, color: Hsla, line: bool) {
        self.solid((color.a * 100.).round() / 100.);
        let c = color.to_rgb();
        let parts = [c.r, c.g, c.b].map(|v| (v * 255.).round() as u8);
        if self.color[line as usize] != Some(parts) {
            self.color[line as usize] = Some(parts);
            let [r, g, b] = parts.map(|v| short(v as f32 / 255. + 0.0001));
            self.say(&format!("{r} {g} {b} {}\n", if line { "RG" } else { "rg" }));
        }
    }

    fn fill(&mut self, color: Hsla) {
        self.take(color, false);
    }

    fn shape(&mut self, steps: &[Step], fill: Option<Hsla>, stroke: Option<(Hsla, f32, bool)>) {
        let tall = self.print.tall;
        let mut path = String::new();
        for step in steps {
            let mut put = |spots: &[&crate::diagram::Spot], sign: &str| {
                for spot in spots {
                    path += &format!("{} {} ", short(spot.x), short(tall - spot.y));
                }
                path += sign;
                path += "\n";
            };
            match step {
                Step::Move(a) => put(&[a], "m"),
                Step::Line(a) => put(&[a], "l"),
                Step::Curve(a, b, c) => put(&[a, b, c], "c"),
                Step::Close => put(&[], "h"),
            }
        }
        if let Some(color) = fill {
            self.fill(color);
            self.say(&path);
            self.say("f\n");
        }
        if let Some((color, wide, dashed)) = stroke {
            self.take(color, true);
            let dash = if dashed { "[3.4 2.7] 0 d" } else { "[] 0 d" };
            self.say(&format!("{} w {dash} 1 J 1 j\n{path}S\n", short(wide)));
        }
    }

    fn text(&mut self, mark: &Mark) {
        let Mark::Text {
            face,
            size,
            color,
            x,
            y,
            glyphs,
        } = mark
        else {
            return;
        };
        self.fill(*color);
        let own = &self.print.faces[*face];
        let used = self.fonts.entry(*face).or_insert_with(|| Used::new(own));
        let mut line = String::from("[<");
        let mut at = 0.;
        for (glyph, x, c) in glyphs {
            // What it moves on by itself, against where the next one is to be.
            let off = (at - x) / size * 1000.;
            if off.abs() > 0.4 {
                line += &format!(">{}<", short(off));
                at = *x;
            }
            line += &format!("{:04X}", used.take(*glyph, *c));
            at += used.wide(own, *glyph) / 1000. * size;
        }
        line += ">]TJ";
        let up = self.print.tall - y;
        self.say(&format!(
            "BT /F{face} {} Tf {} {} Td {line} ET\n",
            short(*size),
            short(*x),
            short(up)
        ));
    }
}

/// What is used of a font.
struct Used {
    glyphs: BTreeMap<u16, char>,
    /// The numbers that the glyphs go by, if those are others.
    numbers: Option<Vec<u16>>,
}

impl Used {
    fn new(face: &Face) -> Used {
        Used {
            glyphs: BTreeMap::new(),
            numbers: face.numbers(),
        }
    }

    fn number(&self, glyph: u16) -> u16 {
        let numbers = self.numbers.as_ref();
        numbers
            .and_then(|n| n.get(glyph as usize))
            .copied()
            .unwrap_or(glyph)
    }

    fn take(&mut self, glyph: u16, c: char) -> u16 {
        self.glyphs.entry(glyph).or_insert(c);
        self.number(glyph)
    }

    /// In thousandths of the size, as the file says it.
    fn wide(&self, face: &Face, glyph: u16) -> f32 {
        (face.advance(glyph) * 1000.).round()
    }

    fn write(&self, file: &mut File, face: &Face, i: usize) -> usize {
        let glyphs = self.glyphs.keys().copied().collect();
        let data = face.less(&glyphs, None);
        let (name, inside, kind) = match face.cff {
            true => ("FontFile3", "/Subtype/CIDFontType0C", "CIDFontType0"),
            false => ("FontFile2", "", "CIDFontType2/CIDToGIDMap/Identity"),
        };
        let about = match face.cff {
            true => inside.to_owned(),
            false => format!("/Length1 {}", data.len()),
        };
        let data = file.packed(&about, &data);
        // Six letters before the name say that it isn't all of the font.
        let letters = [i / 676, i / 26, i].map(|n| (b'A' + (n % 26) as u8) as char);
        let family = face.name(6).unwrap_or_else(|| "Font".into());
        let family: String = family
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        let base = format!("ANI{}+{family}", letters.iter().collect::<String>());
        let (up, down) = (short(face.ascent * 1000.), short(face.descent * 1000.));
        let about = file.add(&format!(
            "<</Type/FontDescriptor/FontName/{base}/Flags 4/FontBBox[-500 {down} 2000 {up}]\
             /ItalicAngle 0/Ascent {up}/Descent {down}/CapHeight 700/StemV 80/{name} {data} 0 R>>"
        ));
        let mut widths = String::new();
        let mut map = String::from(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CMapName /annie \
             def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
        );
        let all: Vec<_> = self.glyphs.iter().collect();
        for some in all.chunks(100) {
            map += &format!("{} beginbfchar\n", some.len());
            for (glyph, c) in some {
                let number = self.number(**glyph);
                widths += &format!("{number}[{}]", short(self.wide(face, **glyph)));
                let units = c
                    .encode_utf16(&mut [0; 2])
                    .iter()
                    .map(|u| format!("{u:04X}"))
                    .collect::<String>();
                map += &format!("<{number:04X}> <{units}>\n");
            }
            map += "endbfchar\n";
        }
        map += "endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n";
        let map = file.packed("", map.as_bytes());
        let inner = file.add(&format!(
            "<</Type/Font/Subtype/{kind}/BaseFont/{base}/CIDSystemInfo<</Registry(Adobe)\
             /Ordering(Identity)/Supplement 0>>/FontDescriptor {about} 0 R/DW 1000/W[{widths}]>>"
        ));
        file.add(&format!(
            "<</Type/Font/Subtype/Type0/BaseFont/{base}/Encoding/Identity-H\
             /DescendantFonts[{inner} 0 R]/ToUnicode {map} 0 R>>"
        ))
    }
}

/// A picture's object. Photos stay as they are, and the rest is made of pixels.
fn picture(file: &mut File, media: &Media, decode: Decode) -> Option<usize> {
    let about = |wide: u32, tall: u32, colors: &str| {
        format!(
            "/Type/XObject/Subtype/Image/Width {wide}/Height {tall}/BitsPerComponent 8\
             /ColorSpace/{colors}"
        )
    };
    if let Some(colors) = media.colors.filter(|c| *c != 4) {
        let colors = if colors == 1 {
            "DeviceGray"
        } else {
            "DeviceRGB"
        };
        let about = about(media.wide as u32, media.tall as u32, colors);
        return Some(file.stream(
            &format!("{about}/Interpolate true/Filter/DCTDecode"),
            &media.data,
        ));
    }
    let (wide, tall, pixels) = decode(media)?;
    let (pixels, _) = pixels.as_chunks::<4>();
    // Rows as what differs from the row above, which packs better.
    let rows = |count: usize, part: &dyn Fn(&[u8; 4]) -> [u8; 3]| {
        let row = wide as usize;
        let mut out = Vec::with_capacity(pixels.len() * count + tall as usize);
        for (y, line) in pixels.chunks_exact(row).enumerate() {
            out.push(2);
            for (x, pixel) in line.iter().enumerate() {
                let above = match y {
                    0 => [0; 3],
                    _ => part(&pixels[(y - 1) * row + x]),
                };
                let own = part(pixel);
                out.extend((0..count).map(|i| own[i].wrapping_sub(above[i])));
            }
        }
        out
    };
    let packed = |count: usize| {
        format!("/DecodeParms<</Predictor 12/Colors {count}/Columns {wide}>>/Interpolate true")
    };
    let mask = match pixels.iter().any(|p| p[3] < 255) {
        true => {
            let about = about(wide, tall, "DeviceGray") + &packed(1);
            let mask = file.packed(&about, &rows(1, &|p| [p[3]; 3]));
            format!("/SMask {mask} 0 R")
        }
        false => String::new(),
    };
    let about = about(wide, tall, "DeviceRGB") + &packed(3) + &mask;
    Some(file.packed(&about, &rows(3, &|p| [p[0], p[1], p[2]])))
}
