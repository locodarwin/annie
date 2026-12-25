//! Diagrams on the page.

use gpui::{PathBuilder, TextAlign};

use super::*;
use crate::diagram::{self, Drawing, Hue, Ink, Shape, Spot, Step};

/// A diagram as large as it is shown.
pub struct Drawn {
    pub area: Bounds<Pixels>,
    pub drawing: Rc<Drawing>,
    /// Where it is in the source, from the item's start.
    pub src: Option<usize>,
    scale: f32,
}

pub fn color(theme: &Theme, Ink(hue, much): Ink) -> Hsla {
    let color = match hue {
        Hue::Text => theme.text,
        Hue::Muted => theme.muted,
        Hue::Back => theme.background,
        Hue::Accent => theme.accent,
        Hue::Rgb(rgb) => gpui::rgb(rgb).into(),
        Hue::Series(i) => {
            let all = [
                theme.blue,
                theme.orange,
                theme.green,
                theme.magenta,
                theme.cyan,
                theme.red,
                theme.yellow,
            ];
            all[i % all.len()]
        }
    };
    color.opacity(much)
}

fn look(theme: &Theme, size: f32, bold: bool, ink: Ink) -> Look {
    let mut font = theme::prose();
    if bold {
        font.weight = FontWeight::SEMIBOLD;
    }
    Look {
        font,
        size: gpui::px(size),
        color: color(theme, ink),
        back: None,
        underline: None,
        strike: false,
        raise: gpui::px(0.),
    }
}

/// Draws the diagram that a source describes.
pub fn draw(source: &str, theme: &Theme, window: &Window) -> Result<Drawing, String> {
    let known: RefCell<HashMap<(String, u32, bool), f32>> = RefCell::default();
    let measure = |text: &str, size: f32, bold: bool| {
        let key = (text.to_owned(), size.to_bits(), bold);
        if let Some(wide) = known.borrow().get(&key) {
            return *wide;
        }
        let look = look(theme, size, bold, diagram::TEXT);
        let wide = f32::from(shape(text.to_owned().into(), &look, window).width);
        known.borrow_mut().insert(key, wide);
        wide
    };
    diagram::draw(source, &measure)
}

/// Paints a diagram with its top left at a place.
pub fn paint(
    drawing: &Drawing,
    origin: Point<Pixels>,
    scale: f32,
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
) {
    let spot = |s: &Spot| origin + point(gpui::px(s.x * scale), gpui::px(s.y * scale));
    let far = |by: f32| gpui::px(by * scale);
    let see = window.content_mask().bounds;
    for shape in &drawing.shapes {
        match shape {
            Shape::Rect {
                area,
                round,
                fill: inside,
                stroke,
            } if !stroke.is_some_and(|s| s.dashed) => {
                let at = spot(&diagram::at(area.x, area.y));
                let place = Bounds::new(at, size(far(area.w), far(area.h)));
                if !place.intersects(&see) {
                    continue;
                }
                let inside = inside.map_or(gpui::transparent_black(), |ink| color(theme, ink));
                let round = far(round.min(area.w / 2.).min(area.h / 2.));
                let mut quad = fill(place, inside).corner_radii(round);
                if let Some(stroke) = stroke {
                    let wide = far(stroke.width).max(gpui::px(1.));
                    quad = quad
                        .border_widths(wide)
                        .border_color(color(theme, stroke.ink));
                }
                window.paint_quad(quad);
            }
            Shape::Rect {
                area,
                round,
                fill,
                stroke,
            } => {
                let steps = diagram::rounded(area, *round);
                path(&steps, *fill, *stroke, &spot, scale, theme, window);
            }
            Shape::Path {
                steps,
                fill,
                stroke,
            } => path(steps, *fill, *stroke, &spot, scale, theme, window),
            Shape::Text {
                at,
                text,
                size,
                bold,
                ink,
                align,
            } => {
                let tall = far(size * 1.4);
                let mut at = spot(at) - point(far(0.), tall / 2.);
                if at.y > see.bottom() || at.y + tall < see.top() {
                    continue;
                }
                let look = look(theme, size * scale, *bold, *ink);
                let line = shape_line(text, &look, window);
                at.x -= line.width * *align;
                let _ = line.paint(at, tall, TextAlign::Left, None, window, cx);
            }
        }
    }
}

fn shape_line(text: &str, look: &Look, window: &Window) -> gpui::ShapedLine {
    shape(text.to_owned().into(), look, window)
}

fn path(
    steps: &[Step],
    fill: Option<Ink>,
    stroke: Option<diagram::Stroke>,
    spot: &dyn Fn(&Spot) -> Point<Pixels>,
    scale: f32,
    theme: &Theme,
    window: &mut Window,
) {
    let mut put = |mut path: PathBuilder, ink: Ink| {
        for step in steps {
            match step {
                Step::Move(to) => path.move_to(spot(to)),
                Step::Line(to) => path.line_to(spot(to)),
                Step::Curve(a, b, to) => path.cubic_bezier_to(spot(to), spot(a), spot(b)),
                Step::Close => path.close(),
            }
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, color(theme, ink));
        }
    };
    if let Some(ink) = fill {
        put(PathBuilder::fill(), ink);
    }
    if let Some(stroke) = stroke {
        let wide = (stroke.width * scale).max(0.8);
        let mut line = PathBuilder::stroke(gpui::px(wide));
        if stroke.dashed {
            let dash = gpui::px(4.5 * scale);
            line = line.dash_array(&[dash, dash * 0.8]);
        }
        put(line, stroke.ink);
    }
}

impl Layout<'_> {
    /// A diagram, with its source above it when the cursor is in it.
    pub(super) fn diagram(&mut self, leaf: &Leaf, base: usize, src: Range<usize>) -> Pixels {
        let set = self.set;
        let block = leaf.block.as_ref().expect("a diagram has a block");
        let (x, y) = (px(leaf.indent), px(leaf.above));
        let line = |l: &Line| " ".repeat(l.pad) + &set.text[base + l.src.start..base + l.src.end];
        let source = block.code().iter().map(line).collect::<Vec<_>>().join("\n");
        let drawn = draw(&source, set.theme, set.window);
        let mut under = y;
        if self.open.is_some() || drawn.is_err() {
            let look = set.look(theme::mono(), px(CODE), set.theme.text);
            let mut spans = Vec::new();
            self.lines(src.clone(), &look, &mut spans);
            let at = point(x + px(16.), y + px(10.));
            let width = Some(set.column - at.x - px(16.));
            let tall = theme::line(CODE_LINE);
            let height = self.part(&spans, src.clone(), &look, tall, width, at) + px(20.);
            let area = Bounds::new(point(x, y), size(set.column - x, height));
            let quad = Quad {
                area,
                color: set.theme.text.opacity(0.045),
                corners: Corners::all(px(8.)),
                border: None,
            };
            self.laid.quads.push(quad);
            under += height + px(10.);
        }
        let drawing = match drawn {
            Ok(drawing) => drawing,
            Err(why) => {
                let look = set.look(theme::prose(), px(12.5), set.theme.muted);
                self.label(&why, &look, px(20.), x + px(2.), false, under - px(4.));
                return under + px(18.) - y;
            }
        };
        let room = set.column - x;
        let scale = theme::px(1.) / gpui::px(1.);
        let scale = scale.min(f32::from(room) / drawing.wide);
        let whole = size(
            gpui::px(drawing.wide * scale),
            gpui::px(drawing.tall * scale),
        );
        let at = point(x + (room - whole.width) / 2., under + px(6.));
        if self.open.is_none() {
            self.stand_in(src.clone(), x, y, whole.height + px(12.));
        }
        self.laid.drawings.push(Drawn {
            area: Bounds::new(at, whole),
            drawing: Rc::new(drawing),
            src: Some(0),
            scale,
        });
        under + whole.height + px(12.) - y
    }
}

impl Drawn {
    pub(super) fn paint(&self, origin: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let theme = cx.global::<Theme>().clone();
        let at = origin + self.area.origin;
        paint(&self.drawing, at, self.scale, &theme, window, cx);
    }

    pub(super) fn moved(mut self, by: Point<Pixels>) -> Self {
        self.area.origin += by;
        self.src = None;
        self
    }
}
