//! Pictures and embedded documents under the pointer: their size, and seeing one whole.

use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;

use gpui::{
    App, Bounds, Context, MouseDownEvent, Pixels, Point, ShapedLine, TextAlign, Window, fill,
    point, px, size,
};

use super::{Drag, Editor, Event};
use crate::buffer::{Edit, Selection};
use crate::embed::Found;
use crate::file;
use crate::files::Home;
use crate::html::{address, escape, words};
use crate::lang::say;
use crate::markup::Tag;
use crate::md::{Flow, Refs, Span, inlines};
use crate::page::{Mode, Shown};
use crate::text::{Look, shape};
use crate::theme::{self, Theme};

/// How near to the corner the pointer has it.
const NEAR: Pixels = px(11.);

/// What shows at the corner of a picture.
pub(super) struct Handle {
    corner: Point<Pixels>,
    /// The width, while it is dragged.
    width: Option<ShapedLine>,
}

impl Handle {
    pub fn paint(&self, window: &mut Window, cx: &mut App) {
        let theme = cx.global::<Theme>();
        let (accent, back) = (theme.accent, theme.background);
        let dot = |wide: Pixels| {
            let at = self.corner - point(wide / 2., wide / 2.);
            Bounds::new(at, size(wide, wide))
        };
        window.paint_quad(fill(dot(px(15.)), back).corner_radii(px(7.5)));
        window.paint_quad(fill(dot(px(11.)), accent).corner_radii(px(5.5)));
        let Some(width) = &self.width else { return };
        let at = self.corner - point(width.width + px(24.), px(36.));
        let area = Bounds::new(at, size(width.width + px(16.), px(24.)));
        window.paint_quad(fill(area, gpui::black().opacity(0.7)).corner_radii(px(5.)));
        let at = at + point(px(8.), px(0.));
        let _ = width.paint(at, px(24.), TextAlign::Left, None, window, cx);
    }
}

/// The source of a picture that is this wide.
fn sized(source: &str, width: u32, refs: &Refs) -> Option<String> {
    if let Some(inside) = source.strip_prefix("![[") {
        let inside = inside.strip_suffix("]]")?;
        let inside = match inside.rsplit_once('|') {
            Some((rest, old)) if old.trim().parse::<f32>().is_ok() => rest,
            _ => inside,
        };
        return Some(format!("![[{inside}|{width}]]"));
    }
    let mut out = String::from("<img");
    let mut put = |name: &str, value: &dyn Fn(&mut String)| {
        out.push_str(&format!(" {name}=\""));
        value(&mut out);
        out.push('"');
    };
    let wide = |out: &mut String| out.push_str(&width.to_string());
    if source.starts_with('<') {
        let tag = Tag::read(source)?;
        let mut done = false;
        for (name, value) in &tag.attributes {
            match name.as_str() {
                "width" => {
                    done = true;
                    put(name, &wide);
                }
                // It goes with the width.
                "height" => {}
                _ => put(name, &|out| escape(value, out)),
            }
        }
        if !done {
            put("width", &wide);
        }
        return Some(out + if tag.alone { " />" } else { ">" });
    }
    let flow = Flow::cell(source, 0..source.len());
    let nodes = inlines(&flow, refs);
    let [node] = &nodes[..] else { return None };
    let Span::Image(target) = &node.span else {
        return None;
    };
    let mut alt = String::new();
    words(source, &node.children, &mut alt);
    if let Some((rest, old)) = alt.rsplit_once('|')
        && old.trim().parse::<f32>().is_ok()
    {
        alt = rest.to_owned();
    }
    put("src", &|out| address(&target.url, out));
    put("alt", &|out| escape(&alt, out));
    if let Some(title) = &target.title {
        put("title", &|out| escape(title, out));
    }
    put("width", &wide);
    Some(out + ">")
}

impl Editor {
    /// The picture at a place in the window: its item's start, itself, and where it is.
    fn picture_at(&self, at: Point<Pixels>) -> Option<(usize, Shown, Bounds<Pixels>)> {
        if !self.bounds.contains(&at) {
            return None;
        }
        let grown = |area: Bounds<Pixels>| area.dilate(NEAR / 2.);
        let (index, laid, inside) = self.under(at)?;
        let shown = laid
            .pictures
            .iter()
            .find(|p| grown(p.area).contains(&inside))?;
        let mut area = shown.area;
        area.origin += at - inside;
        Some((self.items[index].src.start, shown.clone(), area))
    }

    fn at_corner(&self, at: Point<Pixels>, shown: &Shown, area: Bounds<Pixels>) -> bool {
        let far = at - area.bottom_right();
        let near = far.x.abs().max(far.y.abs()) <= NEAR;
        near && self.mode == Mode::Live && shown.src.is_some()
    }

    /// Whether the pointer is over a picture, and if so, whether it is at the corner.
    pub(super) fn over_picture(&self, at: Point<Pixels>) -> Option<bool> {
        if let Some(drag) = &self.drag {
            return matches!(drag, Drag::Picture { .. }).then_some(true);
        }
        let (_, shown, area) = self.picture_at(at)?;
        let corner = self.at_corner(at, &shown, area);
        (corner || area.contains(&at)).then_some(corner)
    }

    pub(super) fn handle(&self, window: &Window, cx: &App) -> Option<Handle> {
        if self.mode != Mode::Live {
            return None;
        }
        let Some(Drag::Picture { src, width, .. }) = &self.drag else {
            if self.drag.is_some() {
                return None;
            }
            let (_, shown, area) = self.picture_at(window.mouse_position())?;
            shown.src?;
            return Some(Handle {
                corner: area.bottom_right(),
                width: None,
            });
        };
        let mut y = self.bounds.top() - self.into;
        for item in &self.items[self.top..] {
            if (item.src.start..=item.src.end).contains(&src.start) {
                let laid = item.laid.as_ref()?;
                let own = |s: &&Shown| {
                    let from = s.src.as_ref().map(|s| s.start + item.src.start);
                    from == Some(src.start)
                };
                let shown = laid.pictures.iter().find(own)?;
                let look = Look {
                    font: theme::prose(),
                    size: px(12.5),
                    color: gpui::white(),
                    back: None,
                    underline: None,
                    strike: false,
                    raise: px(0.),
                };
                let said = say!("{wide} px", wide = (*width / theme::px(1.)).round());
                let corner = shown.area.bottom_right();
                return Some(Handle {
                    corner: corner + point(self.left(), y),
                    width: Some(shape(said.into(), &look, window)),
                });
            }
            y += item.height;
        }
        let _ = cx;
        None
    }

    /// Takes hold of the corner of a picture, or shows it by itself.
    pub(super) fn press_picture(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) -> bool {
        let Some((start, shown, area)) = self.picture_at(event.position) else {
            return self.press_diagram(event, cx);
        };
        let own = shown.src.clone().map(|s| start + s.start..start + s.end);
        if let Some(src) = own
            .clone()
            .filter(|_| self.at_corner(event.position, &shown, area))
        {
            let both = shown.share == 0.5;
            self.drag = Some(Drag::Picture {
                src,
                both,
                from: if both { area.center().x } else { area.left() },
                width: area.size.width,
            });
            cx.notify();
            return true;
        }
        if !area.contains(&event.position) || event.modifiers.shift {
            return false;
        }
        // Its source shows once it is closed again.
        if let Some(src) = own.filter(|_| self.mode == Mode::Live) {
            self.selection = Selection::at(src.start);
            self.touched = true;
        }
        let path = self.pictures.path(&shown.url);
        let path = std::path::absolute(&path).unwrap_or(path);
        cx.emit(Event::Picture(path));
        cx.notify();
        true
    }

    /// Shows a diagram by itself. While it is edited, the first click on it goes to its
    /// source, and the next one does this.
    fn press_diagram(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) -> bool {
        let Some((index, laid, at)) = self.under(event.position) else {
            return false;
        };
        let Some(drawn) = laid.drawings.iter().find(|d| d.area.contains(&at)) else {
            return false;
        };
        let src = &self.items[index].src;
        let open = self
            .open
            .is_some_and(|at| (src.start..=src.end).contains(&at));
        let shows = self.mode == Mode::Reading || drawn.src.is_none() || open;
        if shows && !event.modifiers.shift {
            cx.emit(Event::Diagram(drawn.drawing.clone()));
        }
        shows
    }

    pub(super) fn size_picture(
        &mut self,
        src: Range<usize>,
        (from, both): (Pixels, bool),
        to: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let width = (to - from) * if both { 2. } else { 1. };
        let width = width.clamp(theme::px(24.), self.column);
        // Whole pixels, as the source has them.
        let width = theme::px((width / theme::px(1.)).round());
        let index = self.item_of(src.start);
        self.drag = Some(Drag::Picture {
            src,
            from,
            both,
            width,
        });
        self.items[index].laid = None;
        self.lay(index, window, cx);
        cx.notify();
    }

    /// Writes the width that a picture was dragged to into the source.
    pub(super) fn keep_width(
        &mut self,
        src: Range<usize>,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync(cx);
        let index = self.item_of(src.start);
        self.items[index].laid = None;
        cx.notify();
        let document = self.document.read(cx);
        let Some(source) = document.buffer.text().get(src.clone()) else {
            return;
        };
        let width = (width / theme::px(1.)).round() as u32;
        let new = sized(source, width, &document.markdown.refs);
        if let Some(new) = new.filter(|new| new != source) {
            // The cursor stays where it was, so that the picture still shows.
            let edit = Edit {
                at: src.start,
                old: src.len(),
                new: new.len(),
            };
            let after = self.selection.after(edit);
            self.edit(vec![(src, new)], after, false, window, cx);
        }
    }

    /// The pictures in the document, with their words, to look at one after the other.
    pub fn all_pictures(&self, cx: &App) -> Vec<(PathBuf, String)> {
        let document = self.document.read(cx);
        let links = document.markdown.links(document.buffer.text()).into_iter();
        let mut all: Vec<(PathBuf, String)> = Vec::new();
        for link in links.filter(|l| l.picture && !l.url.contains("://")) {
            let path = self.pictures.path(&link.url);
            let path = std::path::absolute(&path).unwrap_or(path);
            if crate::files::is_picture(&path) && !all.iter().any(|(p, _)| *p == path) {
                all.push((path, link.text));
            }
        }
        all
    }

    /// Reads the documents to show in place that came up, away from the window's thread.
    pub(super) fn read_embeds(&mut self, cx: &mut Context<Self>) {
        let wanted = self.pictures.wanted();
        if wanted.is_empty() {
            return;
        }
        self.read_these(wanted, cx);
        if self.watch.is_none() {
            self.watch = Some(cx.spawn(async move |this, cx| {
                loop {
                    let pause = Duration::from_millis(1200);
                    cx.background_executor().timer(pause).await;
                    let Ok(stamps) = this.read_with(cx, |this, _| this.pictures.stamps()) else {
                        return;
                    };
                    let look = cx.background_executor().spawn(async move {
                        let mut stamps = stamps.iter();
                        stamps.any(|(path, stamp)| file::stamp(path) != *stamp)
                    });
                    if look.await {
                        let _ = this.update(cx, |this, cx| {
                            let all = this.pictures.renew();
                            this.read_these(all, cx);
                        });
                    }
                }
            }));
        }
    }

    fn read_these(&self, wanted: Vec<String>, cx: &mut Context<Self>) {
        let Some(from) = self.document.read(cx).path.clone() else {
            return;
        };
        let home = cx.try_global::<Home>().map(|h| h.0.clone());
        let home = home.or(from.parent().map(Into::into)).unwrap_or_default();
        let folder = self.pictures.folder.clone();
        let read = cx.background_executor().spawn(async move {
            let above = [(from.clone(), String::new())];
            let read = wanted.into_iter().map(|target| {
                let found = Found::read(&target, &from, &home, &above);
                (target, found)
            });
            read.collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.pictures.folder != folder {
                    return;
                }
                for (target, found) in read {
                    this.pictures.take_in(target, found);
                }
                this.forget_layout();
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::md::Markdown;

    #[test]
    fn a_width_goes_into_the_source() {
        let markdown = Markdown::new("");
        let sized = |source: &str| sized(source, 300, &markdown.refs).unwrap();
        assert_eq!(
            sized("![A \"b\"|20](a%20b.png 'T')"),
            "<img src=\"a%20b.png\" alt=\"A &quot;b&quot;\" title=\"T\" width=\"300\">"
        );
        assert_eq!(sized("![[a.png|x|20]]"), "![[a.png|x|300]]");
        assert_eq!(sized("![[a.png]]"), "![[a.png|300]]");
        assert_eq!(
            sized("<img width=20 height=\"5\" src='a.png'/>"),
            "<img width=\"300\" src=\"a.png\" />"
        );
    }
}
