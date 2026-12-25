//! What slides need of the view they are shown from.

use std::ops::Range;

use gpui::{App, Bounds, Context, Pixels, Window};

use super::Editor;
use crate::page::{self, Setting, Slide};
use crate::theme::Theme;

impl Editor {
    pub fn slides(&self, cx: &App) -> Vec<Range<usize>> {
        let document = self.document.read(cx);
        page::slides(document.buffer.text(), &document.markdown)
    }

    /// The words of a slide.
    pub fn slide_said(&self, slide: Range<usize>, cx: &App) -> String {
        let document = self.document.read(cx);
        let all = document.markdown.spoken(document.buffer.text());
        let its = all.into_iter().filter(|(at, ..)| slide.contains(at));
        its.map(|(.., words)| words).collect::<Vec<_>>().join("\n")
    }

    /// Lays out one slide in an area.
    pub fn slide(
        &mut self,
        slide: Range<usize>,
        area: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Slide {
        let lay = |this: &Self, window: &Window, cx: &App| {
            let document = this.document.read(cx);
            let set = Setting {
                text: document.buffer.text(),
                markdown: &document.markdown,
                theme: cx.global::<Theme>(),
                column: area.size.width,
                wrap: true,
                open: None,
                notes: &this.notes,
                copied: None,
                pictures: &this.pictures,
                reading: true,
                embeds: &this.pictures.embeds,
                folder: None,
                dragged: None,
                tones: None,
                window,
            };
            page::lay_slide(&set, slide.clone(), area)
        };
        let laid = lay(self, window, cx);
        let more = self.pictures.read(window, cx);
        self.read_embeds(cx);
        match more {
            true => lay(self, window, cx),
            false => laid,
        }
    }
}
