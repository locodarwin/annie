//! What a link leads to, shown beside it while the pointer rests on it.

use std::path::PathBuf;

use gpui::{
    App, Bounds, Context, Entity, Pixels, SharedString, Window, anchored, deferred, div, point,
    prelude::*, px,
};

use crate::buffer::Selection;
use crate::commands::Command;
use crate::document::Document;
use crate::editor::Editor;
use crate::theme::{Theme, ui};

const WIDE: Pixels = px(470.);
const TALL: Pixels = px(230.);

pub struct Peek {
    /// The link, in the window.
    at: Bounds<Pixels>,
    /// The page it leads to, or only what there is to say of it.
    page: Option<Entity<Editor>>,
    tall: Pixels,
    said: SharedString,
}

/// What a link means, where the workspace could tell.
pub enum Target {
    Web(String),
    File(PathBuf, String),
    /// A heading of the same document.
    Here(Entity<Document>, usize),
    Text(String),
    Missing(String),
}

impl Peek {
    pub fn new(
        at: Bounds<Pixels>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut said = String::new();
        let mut tall = TALL;
        let mut show = |document: Entity<Document>, to: usize| {
            let page = cx.new(|cx| Editor::new(document, cx));
            page.update(cx, |page, cx| {
                page.run(Command::Reading, window, cx);
                page.start_at(Selection::at(0), to as f32, cx);
            });
            page
        };
        let page = match target {
            Target::Web(url) => {
                said = url;
                None
            }
            Target::Missing(what) => {
                said = what;
                None
            }
            Target::Here(document, at) => Some(show(document, at)),
            Target::Text(text) => {
                let document = cx.new(|cx| Document::told("", text, cx));
                let page = cx.new(|cx| Editor::new(document, cx));
                tall = page.update(cx, |page, cx| {
                    page.run(Command::Reading, window, cx);
                    page.tall(WIDE, TALL, window, cx)
                });
                Some(page)
            }
            Target::File(path, heading) => match Document::open(path.clone(), cx) {
                Ok(document) => {
                    let read = document.read(cx);
                    let to = read.markdown.heading(read.buffer.text(), &heading);
                    let to = to.filter(|_| !heading.is_empty());
                    let page = cx.new(|cx| Editor::new(document.clone(), cx));
                    tall = page.update(cx, |page, cx| {
                        page.run(Command::Reading, window, cx);
                        if let Some(to) = to {
                            page.start_at(Selection::at(0), to as f32, cx);
                            return TALL;
                        }
                        page.tall(WIDE, TALL, window, cx)
                    });
                    said = path.display().to_string();
                    Some(page)
                }
                Err(error) => {
                    said = error;
                    None
                }
            },
        };
        Peek {
            at,
            page,
            tall,
            said: said.into(),
        }
    }
}

impl Render for Peek {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let below = point(self.at.left(), self.at.bottom() + px(6.));
        let small = self.page.is_none();
        let card = div()
            .when(!small, |d| d.w(WIDE))
            .max_w(WIDE)
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(ui(10.))
            .bg(if small { theme.panel } else { theme.background })
            .border_1()
            .border_color(theme.line)
            .shadow_lg()
            .when(!self.said.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .px(ui(12.))
                        .py(ui(7.))
                        .truncate()
                        .text_size(ui(12.))
                        .text_color(theme.muted)
                        .child(self.said.clone()),
                )
            })
            .children(
                self.page
                    .clone()
                    .map(|page| div().flex_none().h(self.tall).child(page)),
            );
        deferred(
            anchored()
                .position(below)
                .snap_to_window_with_margin(px(14.))
                .child(card),
        )
        .with_priority(1)
    }
}

/// The text of a footnote, without its marks.
pub fn note(document: &Entity<Document>, label: &str, cx: &App) -> Option<String> {
    let document = document.read(cx);
    let text = document.buffer.text();
    let (base, note) = document.markdown.note(text, label)?;
    let all = &text[base + note.src.start..base + note.src.end];
    let body = &all[all.find("]:")? + 2..];
    let lines = body
        .lines()
        .map(|line| line.strip_prefix("    ").unwrap_or(line));
    Some(lines.collect::<Vec<_>>().join("\n").trim().to_owned())
}
