//! A document as slides, one after the other over the whole window.

use std::ops::Range;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, Bounds, ContentMask, Context, Entity, EventEmitter, FocusHandle,
    KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Point, ScrollEvent, Window, canvas, div,
    fill, point, prelude::*, px, size,
};

use crate::editor::Editor;
use crate::lang::say;
use crate::page::Slide;
use crate::spoken::{self, aloud};
use crate::theme::{self, Theme, ui};

/// They are over; the slide that was shown is here in the document.
pub struct Ended(pub usize);

impl EventEmitter<Ended> for Slides {}

pub struct Slides {
    editor: Entity<Editor>,
    all: Vec<Range<usize>>,
    at: usize,
    /// The one that shows, and the area it was laid out in.
    shown: Option<(Bounds<Pixels>, Slide)>,
    /// How far it was scrolled since the last one.
    scrolled: Pixels,
    /// Nothing shows for now.
    dark: bool,
    pub focus: FocusHandle,
}

impl Slides {
    /// Starts at the slide with this place in it.
    pub fn new(editor: Entity<Editor>, from: usize, cx: &mut Context<Self>) -> Self {
        let all = editor.read(cx).slides(cx);
        let at = all.iter().rposition(|s| s.start <= from).unwrap_or(0);
        // Pictures came in, or the file is another now.
        cx.observe(&editor, |this, editor, cx| {
            this.all = editor.read(cx).slides(cx);
            this.at = this.at.min(this.all.len().saturating_sub(1));
            this.shown = None;
            cx.notify();
        })
        .detach();
        Slides {
            editor,
            all,
            at,
            shown: None,
            scrolled: px(0.),
            dark: false,
            focus: cx.focus_handle(),
        }
    }

    fn go(&mut self, to: usize, cx: &mut Context<Self>) {
        let to = to.min(self.all.len().saturating_sub(1));
        self.dark = false;
        if to != self.at {
            self.at = to;
            self.shown = None;
        }
        cx.notify();
    }

    fn end(&self, cx: &mut Context<Self>) {
        let at = self.all.get(self.at).map_or(0, |s| s.start);
        cx.emit(Ended(at));
    }

    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let back = event.keystroke.modifiers.shift;
        match event.keystroke.key.as_str() {
            "escape" | "q" | "f5" => self.end(cx),
            "space" | "enter" if back => self.go(self.at.saturating_sub(1), cx),
            "right" | "down" | "pagedown" | "space" | "enter" | "n" => self.go(self.at + 1, cx),
            "left" | "up" | "pageup" | "backspace" | "p" => self.go(self.at.saturating_sub(1), cx),
            "home" => self.go(0, cx),
            "end" => self.go(usize::MAX, cx),
            "b" | "." => {
                self.dark = !self.dark;
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn press(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let link = self.shown.as_ref().and_then(|(_, slide)| {
            let mut items = slide.items.iter();
            items.find_map(|(laid, from)| laid.link_at(at - *from))
        });
        match link.filter(|l| l.starts_with("http")) {
            Some(link) => cx.open_url(link),
            None => self.go(self.at + 1, cx),
        }
    }
}

impl Render for Slides {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let (back, muted, accent) = (theme.background, theme.muted, theme.accent);
        let (this, painted) = (cx.entity(), cx.entity());
        let page = canvas(
            move |area, window, cx| {
                this.update(cx, |this, cx| {
                    let side = area.size.width * 0.09;
                    let over = area.size.height * 0.08;
                    let room = size(area.size.width - side * 2., area.size.height - over * 2.);
                    let room = Bounds::new(area.origin + point(side, over), room);
                    if this.shown.as_ref().is_some_and(|(a, _)| *a == room) {
                        return;
                    }
                    let Some(slide) = this.all.get(this.at).cloned() else {
                        return;
                    };
                    let editor = this.editor.clone();
                    let slide = editor.update(cx, |e, cx| e.slide(slide, room, window, cx));
                    this.shown = Some((room, slide));
                });
            },
            move |area, _, window, cx| {
                let Some((room, slide)) = painted.update(cx, |this, _| this.shown.take()) else {
                    return;
                };
                window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                    theme::scaled(slide.scale, || {
                        for (laid, at) in &slide.items {
                            laid.paint_under(*at, window, cx);
                            laid.paint(*at, px(0.), area, window, cx);
                        }
                    });
                });
                painted.update(cx, |this, _| this.shown = Some((room, slide)));
            },
        );
        let count = self.all.len();
        let share = (self.at + 1) as f32 / count.max(1) as f32;
        let bar = canvas(
            |_, _, _| (),
            move |area, _, window, _| {
                let done = size(area.size.width * share, area.size.height);
                window.paint_quad(fill(Bounds::new(area.origin, done), accent.opacity(0.7)));
            },
        );
        let heard = spoken::is_heard(window);
        let said = self.all.get(self.at).filter(|_| heard).map(|slide| {
            let editor = self.editor.read(cx);
            editor.slide_said(slide.clone(), cx)
        });
        let said = said.unwrap_or_default();
        aloud(
            div().id("slides"),
            say!(
                "Slide {at} of {count}. {said}",
                at = self.at + 1,
                count,
                said
            ),
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .track_focus(&self.focus)
        .bg(if self.dark { gpui::black() } else { back })
        .on_key_down(cx.listener(|this, event, _, cx| this.key(event, cx)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _, cx| this.press(event.position, cx)),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, _, _, cx| this.go(this.at.saturating_sub(1), cx)),
        )
        .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
            this.scrolled += event.delta.pixel_delta(px(40.)).y;
            if this.scrolled.abs() >= px(40.) {
                let back = this.scrolled > px(0.);
                this.scrolled = px(0.);
                let to = if back {
                    this.at.saturating_sub(1)
                } else {
                    this.at + 1
                };
                this.go(to, cx);
            }
            cx.stop_propagation();
        }))
        .when(!self.dark, |d| {
            d.child(
                div()
                    .absolute()
                    .size_full()
                    .child(page.size_full())
                    .with_animation(
                        ("slide", self.at),
                        Animation::new(Duration::from_millis(170)),
                        |d, t| d.opacity(t),
                    ),
            )
            .child(bar.absolute().bottom_0().left_0().w_full().h(ui(3.)))
            .child(
                div()
                    .absolute()
                    .bottom(ui(14.))
                    .right(ui(20.))
                    .text_size(ui(12.5))
                    .text_color(muted)
                    .child(format!("{} / {count}", self.at + 1)),
            )
        })
    }
}
