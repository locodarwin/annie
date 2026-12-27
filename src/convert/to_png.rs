//! A document as one tall picture, with the pixels of a sharp screen.

use std::fmt::Write;

use super::media::{base64, png};
use super::to_html::{css, path};
use super::{Decode, Media};
use crate::pdf::{Mark, Print};

/// How much larger than on paper it is, before every measure becomes two pixels.
const SCALE: f32 = 1.5;
/// More pixels than this from top to bottom, and few programs show it.
const TALLEST: f32 = 32_000.;
/// It is painted a part at a time, so that a long one doesn't take much memory.
const PART: usize = 1000;

/// Where a mark begins and ends, from top to bottom.
fn reach(mark: &Mark) -> (f32, f32) {
    match mark {
        Mark::Text { size, y, .. } => (y - size * 1.3, y + size * 0.5),
        Mark::Shape { steps, stroke, .. } => {
            let more = stroke.map_or(0., |s| s.1);
            let spots = steps.iter().flat_map(crate::diagram::Step::spots);
            let ends = spots.fold((f32::MAX, f32::MIN), |(a, b), s| (a.min(s.y), b.max(s.y)));
            (ends.0 - more, ends.1 + more)
        }
        Mark::Picture(_, area) => (area.y, area.y + area.h),
        Mark::Link(..) => (f32::MAX, f32::MIN),
    }
}

pub fn write(print: &Print, margin: f32, decode: Decode) -> Result<Vec<u8>, String> {
    let marks: Vec<(&Mark, (f32, f32))> = print
        .pages
        .iter()
        .flatten()
        .map(|m| (m, reach(m)))
        .collect();
    let end = marks.iter().fold(margin, |end, (_, r)| end.max(r.1)) + margin;
    let scale = SCALE.min(TALLEST / 2. / end);
    if scale < SCALE / 2. {
        return Err("The document is too long for one picture. Select a part of it first.".into());
    }
    let (wide, tall) = (
        (print.wide * scale).ceil() as usize,
        (end * scale).ceil() as usize,
    );
    let mut pixels = Vec::with_capacity(wide * tall * 12);
    let mut size = (0, 0);
    for top in (0..tall).step_by(PART) {
        let part = PART.min(tall - top);
        let (from, to) = (top as f32 / scale, (top + part) as f32 / scale);
        let within = marks.iter().filter(|(_, r)| r.0 < to && r.1 > from);
        let picture = svg(
            print,
            within.map(|(m, _)| *m),
            (wide, part),
            top,
            scale,
            decode,
        );
        let painted = Media::new(picture.into_bytes()).and_then(|m| decode(&m));
        let (w, h, part) = painted.ok_or("The picture can't be painted")?;
        size = (w, size.1 + h);
        // Nothing shows through it.
        pixels.extend(
            part.as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2]]),
        );
    }
    Ok(png(size.0, size.1, &pixels))
}

fn svg<'a>(
    print: &Print,
    marks: impl Iterator<Item = &'a Mark>,
    (wide, tall): (usize, usize),
    top: usize,
    scale: f32,
    decode: Decode,
) -> String {
    let up = -(top as f32);
    let ground = print.background.unwrap_or(gpui::white());
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{wide}\" height=\"{tall}\" \
         viewBox=\"0 0 {wide} {tall}\"><rect width=\"{wide}\" height=\"{tall}\" fill=\"{}\"/>\n",
        css(ground.opacity(1.))
    );
    let ink = |what: &str, color: gpui::Hsla| {
        let bare = css(gpui::Hsla { a: 1., ..color });
        format!(" {what}=\"{bare}\" {what}-opacity=\"{:.3}\"", color.a)
    };
    for mark in marks {
        match mark {
            Mark::Text {
                face,
                size,
                color,
                x,
                y,
                glyphs,
            } => {
                out += "<path d=\"";
                for (glyph, along, _) in glyphs {
                    let x = (x + along) * scale;
                    let steps = print.faces[*face].drawn(*glyph);
                    path(&steps, x, y * scale + up, size * scale, &mut out);
                }
                out += &format!("\"{}/>\n", ink("fill", *color));
            }
            Mark::Shape {
                steps,
                fill,
                stroke,
            } => {
                out += "<path d=\"";
                path(steps, 0., up, scale, &mut out);
                out.push('"');
                out += &fill.map_or(" fill=\"none\"".into(), |f| ink("fill", f));
                if let Some((color, width, dashed)) = stroke {
                    out += &ink("stroke", *color);
                    let _ = write!(out, " stroke-width=\"{:.2}\"", width * scale);
                    if *dashed {
                        out += " stroke-dasharray=\"4.5 3.6\"";
                    }
                }
                out += "/>\n";
            }
            Mark::Picture(media, area) => {
                let Some(media) = media.common(decode) else {
                    continue;
                };
                let _ = writeln!(
                    out,
                    "<image x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" \
                     preserveAspectRatio=\"none\" href=\"data:{};base64,{}\"/>",
                    area.x * scale,
                    area.y * scale + up,
                    area.w * scale,
                    area.h * scale,
                    media.mime(),
                    base64(&media.data)
                );
            }
            Mark::Link(..) => {}
        }
    }
    out + "</svg>\n"
}
