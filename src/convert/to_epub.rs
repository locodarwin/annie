//! To a book for reading devices, with a part for every large heading.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::to_html::{Page, Wish, sheet};
use super::{Anchors, Block, Decode, Doc, Media, escaped, headings, words};
use crate::flate::{Zip, crc32};
use crate::theme::Theme;

const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";

pub fn write(doc: &Doc, theme: &Theme, decode: Decode, link: &dyn Fn(&str) -> String) -> Vec<u8> {
    // The largest heading that there is more than one of begins a part.
    let levels: Vec<u8> = doc
        .blocks
        .iter()
        .filter_map(|b| match b {
            Block::Heading(level, _) => Some(*level),
            _ => None,
        })
        .collect();
    let splits = (1..=6).find(|l| levels.iter().filter(|n| *n == l).count() > 1);
    let splits = splits.unwrap_or(1).min(2);
    let mut parts: Vec<&[Block]> = Vec::new();
    let mut from = 0;
    for (i, block) in doc.blocks.iter().enumerate() {
        let starts = matches!(block, Block::Heading(level, _) if *level <= splits);
        // A title right before the first part belongs to it.
        let alone = doc.blocks[from..i]
            .iter()
            .all(|b| matches!(b, Block::Heading(..)));
        if starts && i > from && !alone {
            parts.push(&doc.blocks[from..i]);
            from = i;
        }
    }
    parts.push(&doc.blocks[from..]);

    // Which part each heading is in.
    let mut anchors = Anchors::default();
    let mut places = HashMap::new();
    let mut contents = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        for (level, text) in headings(part) {
            let name = anchors.next(&text);
            contents.push((level, text, format!("part{i}.xhtml#{name}")));
            places.insert(name, i);
        }
    }
    let media: RefCell<Vec<Rc<Media>>> = RefCell::default();
    let place = |picture: &Rc<Media>| {
        let mut all = media.borrow_mut();
        let known = all.iter().position(|m| Rc::ptr_eq(m, picture));
        let i = known.unwrap_or_else(|| {
            all.push(picture.clone());
            all.len() - 1
        });
        format!(
            "picture{i}.{}",
            if picture.kind == "bmp" {
                "png"
            } else {
                picture.kind
            }
        )
    };
    let to = |url: &str| match url.strip_prefix('#') {
        Some(name) => {
            let name = crate::md::anchor(&crate::file::from_link(name));
            match places.get(&name) {
                Some(i) => format!("part{i}.xhtml#{name}"),
                None => "nav.xhtml".into(),
            }
        }
        None if url.contains(':') => link(url),
        // What isn't in the book can't be linked to from it.
        None => "nav.xhtml".into(),
    };
    let wish = Wish {
        theme,
        whole: false,
        place: &place,
        link: &to,
        book: true,
    };
    let language = doc
        .fields
        .iter()
        .find(|f| f.0 == "lang" || f.0 == "language");
    let language = escaped(language.map_or("en", |(_, l)| l.as_str()));
    let framed = |title: &str, body: &str| {
        format!(
            "{HEAD}<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" \
             xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{language}\" \
             xml:lang=\"{language}\">\n<head>\n<title>{}</title>\n<link rel=\"stylesheet\" \
             type=\"text/css\" href=\"style.css\"/>\n</head>\n<body>\n{body}</body>\n</html>\n",
            escaped(title)
        )
    };
    let mut files: Vec<(String, String, bool)> = Vec::new();
    let mut page = Page::new(&wish);
    let mut mentioned: HashMap<usize, usize> = HashMap::new();
    for (i, part) in parts.iter().enumerate() {
        page.blocks(part);
        let body = std::mem::take(&mut page.out);
        page.uses.keys().for_each(|n| {
            mentioned.entry(*n).or_insert(i);
        });
        let title = headings(part).into_iter().next().map(|h| h.1);
        let title = title.filter(|t| !t.is_empty()).unwrap_or(doc.title.clone());
        let title = if title.is_empty() {
            format!("Part {}", i + 1)
        } else {
            title
        };
        let svg = body.contains("<svg");
        files.push((format!("part{i}"), framed(&title, &body), svg));
    }
    if !doc.notes.is_empty() {
        page.notes(&doc.notes, &|n| {
            format!("part{}.xhtml", mentioned.get(&n).unwrap_or(&0))
        });
        let body = std::mem::take(&mut page.out);
        files.push((
            "notes".into(),
            framed(
                "Notes",
                &format!("<section epub:type=\"endnotes\">\n<h2>Notes</h2>\n{body}</section>\n"),
            ),
            false,
        ));
    }

    let title = if doc.title.is_empty() {
        "Untitled"
    } else {
        &doc.title
    };
    let title = escaped(title);
    if contents.is_empty() {
        contents.push((1, words(&[super::Run::text(&*title)]), "part0.xhtml".into()));
    }
    // Lists in lists, however the levels jump.
    let mut nav = String::from("<nav epub:type=\"toc\" id=\"toc\">\n<h1>Contents</h1>\n<ol>\n");
    let mut open: Vec<u8> = Vec::new();
    for (level, text, to) in contents.iter().filter(|c| c.0 <= 3) {
        let mut beside = false;
        while open.last().is_some_and(|l| l >= level) {
            open.pop();
            nav += if beside { "</ol>\n</li>\n" } else { "</li>\n" };
            beside = true;
        }
        nav += if open.is_empty() || beside {
            ""
        } else {
            "\n<ol>\n"
        };
        open.push(*level);
        let mut address = String::new();
        crate::html::address(to, &mut address);
        let text = if text.trim().is_empty() {
            "—".into()
        } else {
            escaped(text)
        };
        nav += &format!("<li><a href=\"{address}\">{text}</a>");
    }
    for (i, _) in open.iter().enumerate() {
        nav += if i > 0 { "</ol>\n</li>\n" } else { "</li>\n" };
    }
    nav += "</ol>\n</nav>\n";
    let nav = framed(crate::lang::say!("Contents"), &nav);

    let when = super::when();
    let (one, two) = (crc32(title.as_bytes()), crc32(when.as_bytes()));
    let id = format!(
        "urn:uuid:{one:08x}-{:04x}-4{:03x}-8{:03x}-{two:08x}{:04x}",
        two >> 16,
        two & 0xFFF,
        one & 0xFFF,
        one >> 16
    );
    let mut list = String::new();
    let mut order = String::new();
    for (name, _, svg) in &files {
        let what = if *svg { " properties=\"svg\"" } else { "" };
        list += &format!(
            "<item id=\"{name}\" href=\"{name}.xhtml\" media-type=\"application/xhtml+xml\"{what}/>\n"
        );
        order += &format!("<itemref idref=\"{name}\"/>\n");
    }
    let all: Vec<Rc<Media>> = media.borrow().iter().cloned().collect();
    let mut pictures = Vec::new();
    for media in all {
        let name = place(&media);
        let media = match media.kind {
            "bmp" => media.common(decode).unwrap_or(media),
            _ => media,
        };
        let id = name.split('.').next().unwrap_or("");
        list += &format!(
            "<item id=\"{id}\" href=\"{name}\" media-type=\"{}\"/>\n",
            media.mime()
        );
        pictures.push((name, media));
    }
    let author = doc
        .fields
        .iter()
        .find(|f| f.0 == "author" && !f.1.is_empty());
    let author = author.map_or(String::new(), |(_, a)| {
        format!("<dc:creator>{}</dc:creator>\n", escaped(a))
    });
    let package = format!(
        "{HEAD}<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" \
         unique-identifier=\"id\" xml:lang=\"{language}\">\n<metadata \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n<dc:identifier \
         id=\"id\">{id}</dc:identifier>\n<dc:title>{title}</dc:title>\n\
         <dc:language>{language}</dc:language>\n{author}<meta \
         property=\"dcterms:modified\">{when}</meta>\n</metadata>\n<manifest>\n<item id=\"nav\" \
         href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n<item \
         id=\"style\" href=\"style.css\" media-type=\"text/css\"/>\n{list}</manifest>\n<spine>\n\
         {order}</spine>\n</package>\n"
    );
    let mut zip = Zip::default();
    zip.store("mimetype", b"application/epub+zip");
    let container = format!(
        "{HEAD}<container version=\"1.0\" \
         xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\n<rootfiles>\n<rootfile \
         full-path=\"book/package.opf\" media-type=\"application/oebps-package+xml\"/>\n\
         </rootfiles>\n</container>\n"
    );
    zip.add("META-INF/container.xml", container.as_bytes());
    zip.add("book/package.opf", package.as_bytes());
    zip.add("book/nav.xhtml", nav.as_bytes());
    zip.add("book/style.css", sheet(theme, true).as_bytes());
    for (name, text, _) in &files {
        zip.add(&format!("book/{name}.xhtml"), text.as_bytes());
    }
    for (name, media) in pictures {
        zip.store(&format!("book/{name}"), &media.data);
    }
    zip.finish()
}
