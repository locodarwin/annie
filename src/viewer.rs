//! A picture by itself, as large as it goes.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, Bounds, Context, Corners, EventEmitter, FocusHandle, ImageAssetLoader, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, RenderImage, Resource, ScrollEvent,
    Window, canvas, div, point, prelude::*, px, size, white,
};

use crate::diagram::Drawing;
use crate::lang::say;
use crate::page::diagram;
use crate::spoken::aloud;
use crate::theme::{Theme, ui};

pub struct Closed;

#[derive(Clone)]
pub enum Seen {
    File(PathBuf),
    Diagram(Rc<Drawing>),
}

impl EventEmitter<Closed> for Viewer {}

pub struct Viewer {
    pictures: Vec<(Seen, String)>,
    at: usize,
    /// How large it is, beside what fits in the window.
    zoom: f32,
    /// How far its middle is from the window's.
    moved: Point<Pixels>,
    held: Option<Point<Pixels>>,
    /// Whether it was dragged since the button went down.
    dragged: bool,
    area: Bounds<Pixels>,
    pub focus: FocusHandle,
}

impl Viewer {
    pub fn new(pictures: Vec<(Seen, String)>, at: usize, cx: &mut Context<Self>) -> Self {
        Viewer {
            pictures,
            at,
            zoom: 1.,
            moved: Point::default(),
            held: None,
            dragged: false,
            area: Bounds::default(),
            focus: cx.focus_handle(),
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.pictures.len() as isize;
        self.at = (self.at as isize + by).rem_euclid(count) as usize;
        (self.zoom, self.moved) = (1., Point::default());
        cx.notify();
    }

    /// Makes it larger or smaller, with the point under the pointer staying where it is.
    fn zoom(&mut self, by: f32, around: Point<Pixels>, cx: &mut Context<Self>) {
        let zoom = (self.zoom * by).clamp(1., 24.);
        let from = around - self.area.center();
        let share = zoom / self.zoom;
        self.moved = from - (from - self.moved) * share;
        self.zoom = zoom;
        if zoom == 1. {
            self.moved = Point::default();
        }
        cx.notify();
    }

    fn picture(&self, window: &mut Window, cx: &mut App) -> Option<Result<Arc<RenderImage>, ()>> {
        let Seen::File(path) = &self.pictures[self.at].0 else {
            return None;
        };
        let file = Resource::Path(path.clone().into());
        let picture = window.use_asset::<ImageAssetLoader>(&file, cx)?;
        Some(picture.map_err(|_| ()))
    }

    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let middle = self.area.center();
        match event.keystroke.key.as_str() {
            "escape" | "enter" | "space" | "q" => cx.emit(Closed),
            "left" | "up" | "pageup" => self.step(-1, cx),
            "right" | "down" | "pagedown" => self.step(1, cx),
            "+" | "=" => self.zoom(1.25, middle, cx),
            "-" => self.zoom(0.8, middle, cx),
            "0" => self.zoom(0., middle, cx),
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let picture = self.picture(window, cx);
        // Diagrams are in the theme's colors.
        let back = match self.pictures[self.at].0 {
            Seen::Diagram(_) => cx.global::<Theme>().background,
            Seen::File(_) => gpui::black().opacity(0.93),
        };
        let (path, words) = &self.pictures[self.at];
        let drawing = match path {
            Seen::Diagram(drawing) => Some(drawing.clone()),
            Seen::File(_) => None,
        };
        let theme = cx.global::<Theme>().clone();
        let mut said = match path {
            Seen::File(path) if words.is_empty() => path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            _ => words.clone(),
        };
        match &picture {
            Some(Ok(picture)) => {
                let own = picture.size(0);
                said += &format!("   {} × {}", i32::from(own.width), i32::from(own.height));
            }
            Some(Err(_)) => said += say!(" can't be shown"),
            None => {}
        }
        if self.pictures.len() > 1 {
            said += &say!(
                "   {part} of {all}",
                part = self.at + 1,
                all = self.pictures.len()
            );
        }
        let picture = picture.and_then(Result::ok);
        let (zoom, moved, this) = (self.zoom, self.moved, cx.entity());
        let shown = canvas(
            move |area, _, cx| this.update(cx, |this, _| this.area = area),
            move |area, _, window, cx| {
                if let Some(drawing) = &drawing {
                    let room = area.size.map(f32::from);
                    let (wide, tall) = (drawing.wide, drawing.tall);
                    let fits = ((room.width - 80.) / wide).min((room.height - 80.) / tall);
                    let scale = fits.clamp(0.01, 2.5) * zoom;
                    let at = area.center() + moved - point(px(wide), px(tall)) * (scale / 2.);
                    return diagram::paint(drawing, at, scale, &theme, window, cx);
                }
                let Some(picture) = picture else { return };
                let own = picture.size(0).map(|side| i32::from(side) as f32);
                let room = area.size.map(f32::from);
                let fits = ((room.width - 80.) / own.width).min((room.height - 120.) / own.height);
                // A small one isn't blown up until it is asked for.
                let scale = fits.clamp(0.01, 1.) * zoom;
                let tall = size(px(own.width * scale), px(own.height * scale));
                let at = area.center() + moved - point(tall.width / 2., tall.height / 2.);
                let place = Bounds::new(at, tall);
                let _ = window.paint_image(place, place, Corners::all(px(2.)), picture, 0, false);
            },
        );
        aloud(div().id("viewer"), said.clone())
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .track_focus(&self.focus)
            .bg(back)
            .cursor_pointer()
            .on_key_down(cx.listener(|this, event, _, cx| this.key(event, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, _| {
                    this.held = Some(event.position);
                    this.dragged = false;
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let Some(from) = this.held.filter(|_| event.dragging()) else {
                    return;
                };
                let by = event.position - from;
                if this.dragged || by.magnitude() > 4. {
                    this.dragged = true;
                    this.moved += by;
                    this.held = Some(event.position);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.held.take().is_some() && !this.dragged {
                        cx.emit(Closed);
                    }
                }),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                let delta = f32::from(event.delta.pixel_delta(px(20.)).y);
                this.zoom((delta * 0.006).exp(), event.position, cx);
                cx.stop_propagation();
            }))
            .child(shown.absolute().size_full())
            .child(
                div()
                    .absolute()
                    .bottom(ui(20.))
                    .w_full()
                    .flex()
                    .justify_center()
                    .text_size(ui(12.5))
                    .text_color(white().opacity(0.72))
                    .child(said),
            )
    }
}
