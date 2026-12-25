//! From EPUB books: every chapter, one after the other.

use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use super::{Around, Block, Doc, KEPT, Media, What, every, from_html};
use crate::file::from_link;
use crate::files::flat;
use crate::flate::Unzip;
use crate::markup::{self, Element, Node};
use crate::md::entities;

pub fn read(data: &[u8]) -> Option<Doc> {
    let zip = Unzip::new(data)?;
    let about = zip.text("META-INF/container.xml")?;
    let nodes = markup::xml(&about);
    let main = from_html::find(&nodes, "rootfile")?
        .get("full-path")?
        .to_owned();
    let folder = Path::new(&main).parent().unwrap_or(Path::new(""));
    let named = |path: &Path| flat(path).to_string_lossy().replace('\\', "/");
    let text = zip.text(&main)?;
    let nodes = markup::xml(&text);
    let said = |name: &str| {
        let element = from_html::find(&nodes, name)?;
        let words = element.children.iter().filter_map(|n| match n {
            Node::Text(range) => Some(entities(&text[range.clone()])),
            Node::Element(_) => None,
        });
        let words = words.collect::<String>().trim().to_owned();
        (!words.is_empty()).then_some(words)
    };
    let mut doc = Doc {
        title: said("dc:title").unwrap_or_default(),
        ..Doc::default()
    };
    for (field, name) in [
        ("title", "dc:title"),
        ("author", "dc:creator"),
        ("lang", "dc:language"),
    ] {
        doc.fields
            .extend(said(name).map(|words| (field.to_owned(), words)));
    }
    let items = from_html::find(&nodes, "manifest")?;
    let items: HashMap<&str, &Element> = items
        .elements()
        .filter_map(|i| Some((i.get("id")?, i)))
        .collect();
    // The first heading of each chapter, for the links to it.
    let mut heads: HashMap<String, String> = HashMap::new();
    let mut names: HashMap<String, String> = HashMap::new();
    // The footnotes by their names, which can be in a chapter of their own.
    let mut marks: HashMap<String, usize> = HashMap::new();
    let mut chapters = Vec::new();
    for item in from_html::find(&nodes, "spine")?.elements() {
        let Some(item) = item.get("idref").and_then(|id| items.get(id)) else {
            continue;
        };
        let contents = item
            .get("properties")
            .is_some_and(|p| p.split(' ').any(|p| p == "nav"));
        let Some(href) = item.get("href").filter(|_| !contents) else {
            continue;
        };
        let path = folder.join(from_link(href));
        let file = named(&path);
        let Some(html) = zip.text(&file) else {
            continue;
        };
        let measure = |_: &str, _: f32, _: bool| 0.;
        let around = Around::new(None, Path::new(""), &measure);
        let mut page = from_html::page(&html, &around, Path::new(""), false);
        if let Some((_, words)) = super::headings(&page.blocks).into_iter().next() {
            heads.insert(file.clone(), words);
        }
        names.extend(
            page.names
                .into_iter()
                .map(|(name, words)| (format!("{file}#{name}"), words)),
        );
        let before = doc.notes.len();
        for (i, all) in page.marks.iter().enumerate() {
            let number = before + i + 1;
            marks.extend(all.iter().map(|name| (format!("{file}#{name}"), number)));
        }
        doc.notes.append(&mut page.notes);
        let place = path.parent().unwrap_or(Path::new("")).to_owned();
        chapters.push((file, place, before, doc.notes.len(), page.blocks));
    }
    let mut pictures: HashMap<String, Option<Rc<Media>>> = HashMap::new();
    for (file, place, before, after, mut blocks) in chapters {
        let mut mend = |run: &mut super::Run| {
            match &mut run.what {
                What::Note(n) => *n += before,
                What::Picture(picture) if !picture.url.contains(':') => {
                    let name = named(&place.join(from_link(&picture.url)));
                    let read = || Media::new(zip.read(&name)?).map(Rc::new);
                    picture.media = pictures.entry(name.clone()).or_insert_with(read).clone();
                    picture.url = format!("{KEPT}{name}");
                }
                _ => {}
            }
            let Some(link) = run.link.as_deref().filter(|l| !l.contains(':')) else {
                return;
            };
            let (to, name) = link.split_once('#').unwrap_or((link, ""));
            let to = match to {
                "" => file.clone(),
                to => named(&place.join(from_link(to))),
            };
            if let Some(number) = marks.get(&format!("{to}#{name}")) {
                run.what = What::Note(*number);
                (run.style, run.link) = (super::Style::default(), None);
                return;
            }
            let words = names
                .get(&format!("{to}#{name}"))
                .or_else(|| heads.get(&to));
            run.link = words.map(|w| Rc::from(format!("#{}", crate::md::anchor(w))));
        };
        every(&mut blocks, &mut mend);
        for note in &mut doc.notes[before..after] {
            every(note, &mut |run| {
                if !matches!(run.what, What::Note(_)) {
                    mend(run);
                }
            });
        }
        doc.blocks.extend(blocks);
    }
    // Its name is over the first chapter, unless the book has it there itself.
    let first = super::headings(&doc.blocks).into_iter().next();
    let named = |h: (u8, String)| h.1.trim().eq_ignore_ascii_case(doc.title.trim());
    if !doc.title.is_empty() && !first.is_some_and(named) {
        let title = vec![super::Run::text(doc.title.clone())];
        doc.blocks.insert(0, Block::Heading(1, title));
    }
    Some(doc)
}
