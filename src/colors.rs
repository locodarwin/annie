//! Colors as they are written in code: `#c4602f`, `rgb(196, 96, 47)`, `hsl(20 60% 48%)`.

use std::ops::Range;

use gpui::{Hsla, Rgba, hsla};

/// The colors in a line of code, in order. `alone` is whether the text is nothing else, as
/// between two ticks, where even `#123` is a color and not the number of an issue.
pub fn within(text: &str, alone: bool) -> Vec<(Range<usize>, Hsla)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find(['#', '(']).map(|i| from + i) {
        let one = match text.as_bytes()[at] {
            b'#' => signs(text, at, alone),
            _ => function(text, at),
        };
        from = one.as_ref().map_or(at + 1, |(range, _)| range.end);
        found.extend(one);
    }
    if alone {
        found.retain(|(range, _)| *range == (0..text.len()));
    }
    found
}

fn signs(text: &str, at: usize, alone: bool) -> Option<(Range<usize>, Hsla)> {
    let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '#' | '&');
    let digits = &text[at + 1..];
    let len = digits.bytes().take_while(u8::is_ascii_hexdigit).count();
    if text[..at].ends_with(word) || digits[len..].starts_with(word) {
        return None;
    }
    let digits = &digits[..len];
    let short = matches!(len, 3 | 4);
    if short && !alone && digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let part = |i: usize| {
        let part = match short {
            true => digits[i..i + 1].repeat(2),
            false => digits[i * 2..i * 2 + 2].to_owned(),
        };
        Some(f32::from(u8::from_str_radix(&part, 16).ok()?) / 255.)
    };
    let a = match len {
        3 | 6 => 1.,
        4 | 8 => part(3)?,
        _ => return None,
    };
    let (r, g, b) = (part(0)?, part(1)?, part(2)?);
    Some((at..at + 1 + len, Rgba { r, g, b, a }.into()))
}

fn function(text: &str, at: usize) -> Option<(Range<usize>, Hsla)> {
    let names = ["rgba", "rgb", "hsla", "hsl"];
    let name = names.iter().find(|name| text[..at].ends_with(**name))?;
    let start = at - name.len();
    if text[..start].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '-')) {
        return None;
    }
    let end = at + text[at..].find(')')?;
    let parts = text[at + 1..end].split([',', ' ', '/']);
    let parts: Vec<&str> = parts.filter(|part| !part.is_empty()).collect();
    let (3 | 4) = parts.len() else { return None };
    // Of a whole that is 1, whatever it is written as a part of.
    let part = |i: usize, of: f32| -> Option<f32> {
        let part = parts[i];
        let value: f32 = match part.strip_suffix('%') {
            Some(percent) => percent.parse::<f32>().ok()? / 100.,
            None => part.trim_end_matches("deg").parse::<f32>().ok()? / of,
        };
        value.is_finite().then_some(value)
    };
    let a = if parts.len() == 4 { part(3, 1.)? } else { 1. };
    let color = match name.starts_with("rgb") {
        true => {
            let (r, g, b) = (part(0, 255.)?, part(1, 255.)?, part(2, 255.)?);
            Rgba { r, g, b, a }.into()
        }
        false => {
            let turn = part(0, 360.)?.rem_euclid(1.);
            hsla(turn, part(1, 100.)?, part(2, 100.)?, a)
        }
    };
    Some((start..end + 1, color))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_and_what_only_looks_like_them() {
        let places = |text: &str, alone| -> Vec<String> {
            let found = within(text, alone).into_iter();
            found.map(|(range, _)| text[range].to_owned()).collect()
        };
        let css = "a { color: #c4602f; background: rgb(1, 2, 3) url(#top) #FFF }";
        assert_eq!(places(css, false), ["#c4602f", "rgb(1, 2, 3)", "#FFF"]);
        assert!(places("fixes #123, #12345, &#123; and x#fff #ffff00z", false).is_empty());
        assert_eq!(places("#123", true), ["#123"]);
        assert!(places("see #c4602f", true).is_empty());
        assert_eq!(places("hsl(20deg 60% 48% / 50%)", true).len(), 1);
        assert!(places("rgb(a, b, c) é(", false).is_empty());
        let red: Rgba = within("#f00", true)[0].1.into();
        assert!(red.r > 0.99 && red.g < 0.01 && red.a > 0.99);
    }
}
