//! Pictures as files: what kind they are, how large, and as PNG where a format wants that.

use crate::flate;

/// A picture's bytes, as they are in its file.
#[derive(Debug, PartialEq)]
pub struct Media {
    pub data: Vec<u8>,
    /// Also how its files end.
    pub kind: &'static str,
    /// In pixels.
    pub wide: f32,
    pub tall: f32,
    /// How many colors it is made of, for a JPEG.
    pub colors: Option<u8>,
}

/// Reads a picture of any kind: its size, and the pixels as red, green, blue and how much
/// there is of each.
pub type Decode<'a> = &'a dyn Fn(&Media) -> Option<(u32, u32, Vec<u8>)>;

impl Media {
    pub fn new(data: Vec<u8>) -> Option<Media> {
        let short =
            |at: usize| Some(u16::from_be_bytes([*data.get(at)?, *data.get(at + 1)?]) as f32);
        let little = |at: usize| Some(u16::from_le_bytes([*data.get(at)?, *data.get(at + 1)?]));
        let mut colors = None;
        let (kind, wide, tall) = if data.starts_with(b"\x89PNG") {
            ("png", short(18)?, short(22)?)
        } else if data.starts_with(b"\xFF\xD8") {
            let mut at = 2;
            loop {
                let mark = *data.get(at + 1)?;
                if *data.get(at)? != 0xFF {
                    return None;
                }
                let frame = matches!(mark, 0xC0..=0xCF) && !matches!(mark, 0xC4 | 0xC8 | 0xCC);
                if frame {
                    colors = Some(*data.get(at + 9)?);
                    break ("jpeg", short(at + 7)?, short(at + 5)?);
                }
                at += match mark {
                    0xFF => 1,
                    0x01 | 0xD0..=0xD8 => 2,
                    _ => 2 + short(at + 2)? as usize,
                };
            }
        } else if data.starts_with(b"GIF8") {
            ("gif", little(6)? as f32, little(8)? as f32)
        } else if data.starts_with(b"BM") {
            let tall = i16::from_le_bytes([*data.get(22)?, *data.get(23)?]);
            ("bmp", little(18)? as f32, (tall as f32).abs())
        } else if data.starts_with(b"RIFF") && data.get(8..12)? == b"WEBP" {
            match data.get(12..16)? {
                b"VP8X" => {
                    let three =
                        |at: usize| Some(little(at)? as f32 + *data.get(at + 2)? as f32 * 65536.);
                    ("webp", three(24)? + 1., three(27)? + 1.)
                }
                b"VP8L" => {
                    let bits = little(21)? as u32 | (little(23)? as u32) << 16;
                    let side = |bits: u32| (bits & 0x3FFF) as f32 + 1.;
                    ("webp", side(bits), side(bits >> 14))
                }
                _ => {
                    let side = |at| Some((little(at)? & 0x3FFF) as f32);
                    ("webp", side(26)?, side(28)?)
                }
            }
        } else {
            let head = String::from_utf8_lossy(&data[..data.len().min(4000)]);
            let tag = crate::markup::Tag::read(&head[head.find("<svg")?..])?;
            let side = |name: &str| {
                let value = tag.get(name)?.trim_end_matches("px").trim();
                value.parse::<f32>().ok().filter(|v| *v > 0.)
            };
            let view = tag.get("viewbox").unwrap_or("");
            let view = view.split([' ', ',']).filter_map(|v| v.parse::<f32>().ok());
            let view: Vec<f32> = view.collect();
            let of = |i: usize| view.get(i).copied().filter(|v| *v > 0.);
            let (wide, tall) = match (side("width"), side("height"), of(2), of(3)) {
                (Some(w), Some(h), _, _) => (w, h),
                (Some(w), None, Some(a), Some(b)) => (w, w * b / a),
                (None, Some(h), Some(a), Some(b)) => (h * a / b, h),
                (_, _, Some(a), Some(b)) => (a, b),
                _ => (300., 150.),
            };
            ("svg", wide, tall)
        };
        let sound = wide >= 1. && tall >= 1.;
        sound.then_some(Media {
            data,
            kind,
            wide,
            tall,
            colors,
        })
    }

    /// One written into an address: `image/png;base64,…`.
    pub fn inline(address: &str) -> Option<Media> {
        let (head, data) = address.split_once(',')?;
        Media::new(match head.ends_with(";base64") {
            true => from_base64(data),
            false => crate::file::from_link(data).into_bytes(),
        })
    }

    pub fn mime(&self) -> &'static str {
        match self.kind {
            "png" => "image/png",
            "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            "webp" => "image/webp",
            _ => "image/svg+xml",
        }
    }

    /// As the window takes it.
    pub fn image(&self) -> Option<gpui::Image> {
        let format = gpui::ImageFormat::from_mime_type(self.mime())?;
        Some(gpui::Image::from_bytes(format, self.data.clone()))
    }

    /// The same one in a kind that every program knows.
    pub fn common(self: &std::rc::Rc<Self>, decode: Decode) -> Option<std::rc::Rc<Media>> {
        if matches!(self.kind, "png" | "jpeg" | "gif") {
            return Some(self.clone());
        }
        let (wide, tall, pixels) = decode(self)?;
        Some(std::rc::Rc::new(Media {
            data: png(wide, tall, &pixels),
            kind: "png",
            wide: self.wide,
            tall: self.tall,
            colors: None,
        }))
    }
}

/// The pixels of a picture as the window has it, red first.
pub fn pixels(image: &gpui::RenderImage) -> Option<(u32, u32, Vec<u8>)> {
    let size = image.size(0);
    let mut pixels = image.as_bytes(0)?.to_vec();
    pixels
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .for_each(|p| p.swap(0, 2));
    Some((size.width.0 as u32, size.height.0 as u32, pixels))
}

/// Pixels as a PNG file, of four bytes each, or of three if nothing shows through.
pub fn png(wide: u32, tall: u32, pixels: &[u8]) -> Vec<u8> {
    let row = pixels.len() / tall.max(1) as usize;
    let kind = if row == wide as usize * 3 { 2 } else { 6 };
    let mut rows = Vec::with_capacity(pixels.len() + tall as usize);
    let mut above = vec![0; row];
    for line in pixels.chunks_exact(row) {
        // What differs from the row above is most often little.
        rows.push(2);
        rows.extend(line.iter().zip(&above).map(|(a, b)| a.wrapping_sub(*b)));
        above.copy_from_slice(line);
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut part = |name: &[u8], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let whole = [name, data].concat();
        out.extend(&whole);
        out.extend(flate::crc32(&whole).to_be_bytes());
    };
    let head = [
        &wide.to_be_bytes()[..],
        &tall.to_be_bytes(),
        &[8, kind, 0, 0, 0],
    ]
    .concat();
    part(b"IHDR", &head);
    part(b"IDAT", &flate::zlib(&rows));
    part(b"IEND", &[]);
    out
}

pub fn base64(data: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len() / 3 * 4 + 4);
    for three in data.chunks(3) {
        let at = |i: usize| *three.get(i).unwrap_or(&0) as u32;
        let bits = at(0) << 16 | at(1) << 8 | at(2);
        for i in 0..4 {
            out.push(match i <= three.len() {
                true => LETTERS[(bits >> (18 - i * 6) & 63) as usize] as char,
                false => '=',
            });
        }
    }
    out
}

pub fn from_base64(text: &str) -> Vec<u8> {
    let (mut held, mut count) = (0u32, 0);
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    for b in text.bytes() {
        let six = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        held = held << 6 | six as u32;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((held >> count) as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_known() {
        let data = png(2, 1, &[255, 0, 0, 255, 0, 0, 255, 128]);
        let media = Media::new(data.clone()).unwrap();
        assert_eq!((media.kind, media.wide, media.tall), ("png", 2., 1.));
        let there = format!("image/png;base64,{}", base64(&data));
        assert_eq!(Media::inline(&there), Some(media));
        for len in 0..5 {
            let data: Vec<u8> = (0..len).map(|i| i * 77).collect();
            assert_eq!(from_base64(&base64(&data)), data);
        }
        let svg = b"<?xml version='1.0'?><svg viewBox=\"0 0 40 20\" width='80'></svg>";
        let svg = Media::new(svg.to_vec()).unwrap();
        assert_eq!((svg.kind, svg.wide, svg.tall), ("svg", 80., 40.));
        assert!(Media::new(b"nothing".to_vec()).is_none());
        assert!(Media::new(b"\xFF\xD8\xFF".to_vec()).is_none());
    }
}
