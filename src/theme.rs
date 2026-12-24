//! What everything is painted with. A theme is a small palette, in the format Omarchy's
//! themes use: one `name = "#rrggbb"` a line. Everything drawn takes its color from here.

use crate::code::Tone;
use gpui::{Font, FontFeatures, Global, Hsla, SharedString, WindowAppearance, rgb};

pub struct Theme {
    /// The page, and the title bar over it.
    pub background: Hsla,
    /// Lines between parts of the window.
    pub line: Hsla,
    /// Under the pointer.
    pub hover: Hsla,
    pub text: Hsla,
    /// Text that stands back, such as the title.
    pub muted: Hsla,
    pub accent: Hsla,
    /// Behind selected text.
    pub selection: Hsla,
    /// A little apart from the page: menus, dialogs, code.
    pub panel: Hsla,
    pub red: Hsla,
    pub orange: Hsla,
    pub yellow: Hsla,
    pub green: Hsla,
    pub cyan: Hsla,
    pub blue: Hsla,
    pub magenta: Hsla,
    pub name: SharedString,
}

impl Global for Theme {}

/// The type for source and code: every letter as it is, none of them joined into one.
pub fn mono() -> Font {
    let mut font = gpui::font("JetBrains Mono");
    font.features = FontFeatures::disable_ligatures();
    font
}

impl Theme {
    /// The color of a part of some code.
    pub fn tone(&self, tone: Tone) -> Hsla {
        match tone {
            Tone::Comment => self.muted,
            Tone::Quoted | Tone::Added => self.green,
            Tone::Number => self.orange,
            Tone::Word => self.magenta,
            Tone::Type => self.yellow,
            Tone::Name | Tone::Key => self.blue,
            Tone::Meta => self.cyan,
            Tone::Removed => self.red,
        }
    }
}

/// The type for the page.
pub fn prose() -> Font {
    gpui::font("Inter")
}

macro_rules! omarchy {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_str!(concat!("../themes/omarchy/", $name, ".toml")))),*]
    };
}

/// The themes in the program: annie's own two, then Omarchy's.
const OWN: &[(&str, &str)] = &[
    ("annie-light", include_str!("../themes/annie-light.toml")),
    ("annie-dark", include_str!("../themes/annie-dark.toml")),
];
const OMARCHY: &[(&str, &str)] = omarchy![
    "afterglow",
    "anduril-bluechip",
    "catppuccin",
    "catppuccin-latte",
    "ethereal",
    "everforest",
    "flexoki-light",
    "gruvbox",
    "hackerman",
    "jade-horse",
    "kanagawa",
    "last-horizon",
    "lumon",
    "lupine",
    "matte-black",
    "miasma",
    "nord",
    "ristretto",
    "rose-pine",
    "solitude",
    "starship",
    "tokyo-night",
    "vantablack",
    "white",
];

pub fn names() -> impl Iterator<Item = &'static str> {
    OWN.iter().chain(OMARCHY).map(|(name, _)| *name)
}

impl Theme {
    pub fn named(name: &str) -> Option<Theme> {
        let (name, text) = OWN.iter().chain(OMARCHY).find(|(n, _)| *n == name)?;
        Some(Theme {
            name: (*name).into(),
            ..Theme::parse(text)?
        })
    }

    /// The desktop's own theme on Omarchy, and elsewhere annie's light or dark one, as
    /// the system is set.
    pub fn for_system(appearance: WindowAppearance) -> Theme {
        if let Some(theme) = omarchy_current() {
            return theme;
        }
        let name = match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => "annie-dark",
            WindowAppearance::Light | WindowAppearance::VibrantLight => "annie-light",
        };
        Theme::named(name).expect("annie's own themes are whole")
    }

    /// None if a color everything needs is missing or isn't one.
    pub fn parse(text: &str) -> Option<Theme> {
        let value = |key: &str| {
            text.lines().find_map(|line| {
                let (k, v) = line.split_once('=')?;
                (k.trim() == key).then(|| v.trim().trim_matches('"'))
            })
        };
        let color = |key: &str| hex(value(key)?);
        let background = color("background")?;
        let text_color = color("foreground")?;
        Some(Theme {
            background,
            line: text_color.opacity(0.1),
            hover: text_color.opacity(0.08),
            text: text_color,
            // Mixed here, not taken from the palette: some of Omarchy's muted colors
            // are for borders, and too faint to read.
            muted: text_color.opacity(0.62),
            accent: color("accent").unwrap_or(text_color),
            // Seen on every page, and never so strong that the text on it is lost.
            selection: match color("selection") {
                Some(color) if (color.l - background.l).abs() > 0.06 => color,
                _ => text_color.opacity(0.16),
            },
            panel: background.blend(text_color.opacity(0.04)),
            red: color("red").unwrap_or(text_color),
            orange: color("orange").unwrap_or(text_color),
            yellow: color("yellow").unwrap_or(text_color),
            green: color("green").unwrap_or(text_color),
            cyan: color("cyan").unwrap_or(text_color),
            blue: color("blue").unwrap_or(text_color),
            magenta: color("magenta").unwrap_or(text_color),
            name: "desktop".into(),
        })
    }
}

/// The theme the Omarchy desktop has on now, if this is one.
fn omarchy_current() -> Option<Theme> {
    let state = match std::env::var_os("XDG_STATE_HOME") {
        Some(dir) if !dir.is_empty() => dir.into(),
        _ => std::env::home_dir()?.join(".local/state"),
    };
    let text = std::fs::read_to_string(state.join("omarchy/current/theme/colors.toml")).ok()?;
    Theme::parse(&text)
}

fn hex(value: &str) -> Option<Hsla> {
    let digits = value.strip_prefix('#')?;
    if digits.len() != 6 {
        return None;
    }
    Some(rgb(u32::from_str_radix(digits, 16).ok()?).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_theme_in_the_program_is_whole() {
        for name in names() {
            assert!(Theme::named(name).is_some(), "{name}");
        }
    }
}
