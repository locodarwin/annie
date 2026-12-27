//! What everything is painted with. A theme is a small file in the format Omarchy's themes
//! use, one `name = "value"` a line, which can also say how the page's type is set and how
//! code looks. Everything drawn takes its colors from here.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use gpui::{Font, FontFeatures, FontStyle, FontWeight, Global, Hsla, Pixels, SharedString, rgb};

use crate::code::Tone;
use crate::lang::say;
use crate::settings::{self, Mistake};
use crate::text::Look;

pub mod editor;

#[derive(Clone, PartialEq)]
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
    tints: [Tint; TINTS.len()],
    pub kind: Type,
}

impl Global for Theme {}

/// How a part of some code looks.
#[derive(Clone, Copy, PartialEq)]
struct Tint {
    color: Hsla,
    bold: bool,
    italic: bool,
}

const TINTS: &[(&str, Tone)] = &[
    ("code-comment", Tone::Comment),
    ("code-string", Tone::Quoted),
    ("code-number", Tone::Number),
    ("code-keyword", Tone::Word),
    ("code-type", Tone::Type),
    ("code-function", Tone::Name),
    ("code-key", Tone::Key),
    ("code-meta", Tone::Meta),
    ("code-added", Tone::Added),
    ("code-removed", Tone::Removed),
];

/// How the page is set. What a theme leaves out is as annie has it, and what the settings
/// say comes before both.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Type {
    pub font: Option<SharedString>,
    pub heading_font: Option<SharedString>,
    pub code_font: Option<SharedString>,
    pub heading_weight: Option<FontWeight>,
    pub text_size: Option<f32>,
    pub line_spacing: Option<f32>,
    /// In letters.
    pub line_length: Option<f32>,
    /// In spaces.
    pub tab_width: Option<f32>,
}

impl Type {
    pub fn over(&self, under: &Type) -> Type {
        let font = |a: &Option<SharedString>, b: &Option<SharedString>| a.clone().or(b.clone());
        Type {
            font: font(&self.font, &under.font),
            heading_font: font(&self.heading_font, &under.heading_font),
            code_font: font(&self.code_font, &under.code_font),
            heading_weight: self.heading_weight.or(under.heading_weight),
            text_size: self.text_size.or(under.text_size),
            line_spacing: self.line_spacing.or(under.line_spacing),
            line_length: self.line_length.or(under.line_length),
            tab_width: self.tab_width.or(under.tab_width),
        }
    }

    /// Reads one line of a theme or of the settings. None if it is about something else.
    pub fn read(&mut self, key: &str, value: &str) -> Option<Result<(), String>> {
        let number = |from: f32, to: f32| {
            let number = value.parse().ok().filter(|n| (from..=to).contains(n));
            number.ok_or(say!("{key} is a number from {from} to {to}", key, from, to))
        };
        let font = Some(SharedString::from(value.to_owned())).filter(|f| !f.is_empty());
        let mut keep = |to: fn(&mut Type) -> &mut Option<f32>, from, most| {
            number(from, most).map(|n| *to(self) = Some(n))
        };
        Some(match key {
            "text-size" => keep(|t| &mut t.text_size, 8., 48.),
            "line-spacing" => keep(|t| &mut t.line_spacing, 1., 3.),
            "line-length" => keep(|t| &mut t.line_length, 30., 400.),
            "tab-width" => keep(|t| &mut t.tab_width, 1., 16.),
            "font" => {
                self.font = font;
                Ok(())
            }
            "heading-font" => {
                self.heading_font = font;
                Ok(())
            }
            "code-font" => {
                self.code_font = font;
                Ok(())
            }
            "heading-weight" => match value {
                "normal" => Ok(FontWeight::NORMAL),
                "medium" => Ok(FontWeight::MEDIUM),
                "semibold" => Ok(FontWeight::SEMIBOLD),
                "bold" => Ok(FontWeight::BOLD),
                _ => Err(say!("{key} is normal, medium, semibold or bold", key)),
            }
            .map(|weight| self.heading_weight = Some(weight)),
            _ => return None,
        })
    }
}

/// The type as it is in use: fonts, and what every measure on the page is multiplied by.
#[derive(Clone, PartialEq)]
struct InUse {
    font: SharedString,
    heading: SharedString,
    code: SharedString,
    weight: FontWeight,
    scale: f32,
    spacing: f32,
    letters: f32,
    tab: usize,
}

thread_local! {
    // The page asks for it at every measure, and only on the window's thread.
    static TYPE: RefCell<InUse> = RefCell::new(InUse::of(&Type::default(), 1.));
    // What everything around the page is multiplied by.
    static UI: Cell<f32> = const { Cell::new(1.) };
}

const TEXT_SIZE: f32 = 16.5;
const LINE_SPACING: f32 = 27. / TEXT_SIZE;
const LINE_LENGTH: f32 = 88.;

impl InUse {
    fn of(kind: &Type, zoom: f32) -> InUse {
        let font = kind.font.clone().unwrap_or("Inter".into());
        InUse {
            heading: kind.heading_font.clone().unwrap_or(font.clone()),
            font,
            code: kind.code_font.clone().unwrap_or("JetBrains Mono".into()),
            weight: kind.heading_weight.unwrap_or(FontWeight::SEMIBOLD),
            scale: kind.text_size.unwrap_or(TEXT_SIZE) / TEXT_SIZE * zoom,
            spacing: kind.line_spacing.unwrap_or(LINE_SPACING) / LINE_SPACING,
            letters: kind.line_length.unwrap_or(LINE_LENGTH),
            tab: kind.tab_width.unwrap_or(4.) as usize,
        }
    }
}

/// Sets the page in this type from now on. True if that changes anything.
pub fn set_type(kind: &Type, zoom: f32) -> bool {
    let new = InUse::of(kind, zoom);
    TYPE.with_borrow_mut(|now| std::mem::replace(now, new.clone()) != new)
}

/// Does something with everything on the page at another size.
pub fn scaled<T>(scale: f32, what: impl FnOnce() -> T) -> T {
    let before = TYPE.with_borrow_mut(|t| std::mem::replace(&mut t.scale, scale));
    let done = what();
    TYPE.with_borrow_mut(|t| t.scale = before);
    done
}

/// The type for source and code: every letter as it is, none of them joined into one.
pub fn mono() -> Font {
    let mut font = TYPE.with_borrow(|t| gpui::font(t.code.clone()));
    font.features = FontFeatures::disable_ligatures();
    font
}

/// The type for the page.
pub fn prose() -> Font {
    TYPE.with_borrow(|t| gpui::font(t.font.clone()))
}

pub fn heading() -> Font {
    TYPE.with_borrow(|t| {
        let mut font = gpui::font(t.heading.clone());
        font.weight = t.weight;
        font
    })
}

/// A measure on the page, at the size the text has.
pub fn px(measure: f32) -> Pixels {
    gpui::px(measure * TYPE.with_borrow(|t| t.scale))
}

/// A measure of what is around the page: menus, panels, tabs, the toolbar and windows that
/// ask. It has a size of its own.
pub fn ui(measure: f32) -> Pixels {
    gpui::px(measure * ui_scale())
}

pub fn ui_scale() -> f32 {
    UI.get()
}

pub fn set_ui_scale(scale: f32) {
    UI.set(scale);
}

/// The height of a line of text.
pub fn line(measure: f32) -> Pixels {
    px(measure * TYPE.with_borrow(|t| t.spacing))
}

/// How many spaces a tab is as wide as, and the Tab key puts in.
pub fn tab() -> usize {
    TYPE.with_borrow(|t| t.tab)
}

/// How wide the page gets, and the source.
pub fn column(source: bool) -> Pixels {
    let letter = if source { 10. } else { 700. / LINE_LENGTH };
    px(TYPE.with_borrow(|t| t.letters) * letter)
}

impl Theme {
    fn tint(&self, tone: Tone) -> Tint {
        let at = TINTS.iter().position(|(_, t)| *t == tone);
        self.tints[at.expect("every tone has a tint")]
    }

    /// The color of a part of some code, and whether it is bold and leans.
    pub fn look_of(&self, tone: Tone) -> (Hsla, bool, bool) {
        let tint = self.tint(tone);
        (tint.color, tint.bold, tint.italic)
    }

    /// Makes text look as a part of some code does.
    pub fn tone(&self, tone: Tone) -> impl Fn(&mut Look) + 'static {
        let tint = self.tint(tone);
        move |look| {
            look.color = tint.color;
            if tint.bold {
                look.font.weight = FontWeight::BOLD;
            }
            if tint.italic {
                look.font.style = FontStyle::Italic;
            }
        }
    }
}

macro_rules! omarchy {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_str!(concat!("../themes/omarchy/", $name, ".toml")))),*]
    };
}

/// The themes in the program: annie's own, then Omarchy's.
const OWN: &[(&str, &str)] = &[
    ("annie-light", include_str!("../themes/annie-light.toml")),
    ("annie-dark", include_str!("../themes/annie-dark.toml")),
    (
        "minimal-light",
        include_str!("../themes/minimal-light.toml"),
    ),
    ("minimal-dark", include_str!("../themes/minimal-dark.toml")),
    ("paper", include_str!("../themes/paper.toml")),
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

/// The folder of the user's own themes.
pub fn folder() -> Option<PathBuf> {
    Some(settings::folder()?.join("themes"))
}

/// Every theme there is, the user's own first.
pub fn names() -> Vec<String> {
    let files = folder().and_then(|f| std::fs::read_dir(f).ok());
    let mut names: Vec<String> = files
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| {
            f.file_name()
                .to_str()?
                .strip_suffix(".toml")
                .map(str::to_owned)
        })
        .collect();
    names.sort();
    for (name, _) in OWN.iter().chain(OMARCHY) {
        if !names.iter().any(|n| n == name) {
            names.push((*name).to_owned());
        }
    }
    names
}

/// A theme's text: the user's own of that name, or the one in the program.
pub fn source(name: &str) -> Option<String> {
    let own = folder().map(|f| f.join(format!("{name}.toml")));
    let own = own.filter(|_| !name.contains(['/', '\\']));
    if let Some(text) = own.and_then(|path| std::fs::read_to_string(path).ok()) {
        return Some(text);
    }
    let (_, text) = OWN.iter().chain(OMARCHY).find(|(n, _)| *n == name)?;
    Some((*text).to_owned())
}

impl Theme {
    pub fn named(name: &str) -> Option<(Theme, Vec<Mistake>)> {
        Some(Theme::read(name, &source(name)?, 0))
    }

    /// The theme a text makes, and what is wrong with it. What it leaves out is as in the
    /// theme it is based on, or made from its other colors.
    pub fn read(name: &str, text: &str, depth: usize) -> (Theme, Vec<Mistake>) {
        let mut mistakes = Vec::new();
        let (mut colors, mut tints) = (Vec::new(), Vec::new());
        let (mut kind, mut base) = (Type::default(), None);
        for (line, entry) in settings::entries(text) {
            let mut wrong = |what: String| mistakes.push(Mistake { line, what });
            let (key, value) = match entry {
                Ok(entry) => entry,
                Err(what) => {
                    wrong(what);
                    continue;
                }
            };
            if let Some(read) = kind.read(key, &value) {
                read.unwrap_or_else(wrong);
            } else if key == "based-on" {
                base = source(&value)
                    .filter(|_| depth < 8)
                    .map(|t| (value.clone(), t));
                if base.is_none() {
                    wrong(say!("there is no theme {value} to be based on", value));
                }
            } else if let Some((_, tone)) = TINTS.iter().find(|(k, _)| *k == key) {
                let (mut color, mut bold, mut italic) = (None, false, false);
                for word in value.split_whitespace() {
                    match word {
                        "bold" => bold = true,
                        "italic" => italic = true,
                        word => match hex(word) {
                            Some(hex) => color = Some(hex),
                            None => wrong(say!(
                                "{word} is no color: a color looks like #b4552d, and bold and italic can follow it",
                                word
                            )),
                        },
                    }
                }
                tints.push((*tone, color, bold, italic));
            } else if key.contains('_') || IGNORED.contains(&key) {
                // Omarchy has a use for them.
            } else if COLORS.contains(&key) {
                match hex(&value) {
                    Some(color) => colors.push((key.to_owned(), color)),
                    None => wrong(say!(
                        "{value} is no color: a color looks like #b4552d",
                        value
                    )),
                }
            } else {
                wrong(say!("a theme has no {key}", key));
            }
        }
        let base = base.map(|(name, text)| Theme::read(&name, &text, depth + 1).0);
        let color = |key: &str| colors.iter().rev().find(|(k, _)| k == key).map(|(_, c)| *c);
        // A color named here, or the base's, or one that follows from the others.
        let pick = |key: &str, of: fn(&Theme) -> Hsla, or: Hsla| {
            color(key).or(base.as_ref().map(of)).unwrap_or(or)
        };
        let background = pick("background", |t| t.background, gpui::white());
        let text = pick("foreground", |t| t.text, gpui::black());
        // These follow this theme's own text and page, unless those are the base's too.
        let own = color("background").is_some() || color("foreground").is_some();
        let mix = |key: &str, of: fn(&Theme) -> Hsla, or: Hsla| {
            let base = base.as_ref().filter(|_| !own).map(of);
            color(key).or(base).unwrap_or(or)
        };
        // Mixed here, not taken from the palette: some of Omarchy's muted colors are for
        // borders, and too faint to read.
        let muted = mix("quiet-text", |t| t.muted, text.opacity(0.62));
        let accent = pick("accent", |t| t.accent, text);
        let mut theme = Theme {
            background,
            text,
            muted,
            accent,
            line: mix("line", |t| t.line, text.opacity(0.1)),
            hover: mix("hover", |t| t.hover, text.opacity(0.08)),
            // Seen on every page, and never so strong that the text on it is lost.
            selection: match color("selection").or(base.as_ref().map(|t| t.selection)) {
                Some(color) if (color.l - background.l).abs() > 0.06 => color,
                _ => text.opacity(0.16),
            },
            panel: mix("panel", |t| t.panel, background.blend(text.opacity(0.04))),
            red: pick("red", |t| t.red, text),
            orange: pick("orange", |t| t.orange, text),
            yellow: pick("yellow", |t| t.yellow, text),
            green: pick("green", |t| t.green, text),
            cyan: pick("cyan", |t| t.cyan, text),
            blue: pick("blue", |t| t.blue, text),
            magenta: pick("magenta", |t| t.magenta, text),
            name: name.to_owned().into(),
            tints: [Tint {
                color: text,
                bold: false,
                italic: false,
            }; TINTS.len()],
            kind: match &base {
                Some(base) => kind.over(&base.kind),
                None => kind,
            },
        };
        for (at, (_, tone)) in TINTS.iter().enumerate() {
            let usual = match tone {
                Tone::Comment => theme.muted,
                Tone::Quoted | Tone::Added => theme.green,
                Tone::Number => theme.orange,
                Tone::Word => theme.magenta,
                Tone::Type => theme.yellow,
                Tone::Name | Tone::Key => theme.blue,
                Tone::Meta => theme.cyan,
                Tone::Removed => theme.red,
            };
            let base = base.as_ref().map(|b| b.tint(*tone));
            // The base's own tint, unless it only followed a color that is another here.
            let given = tints.iter().rev().find(|(t, ..)| t == tone);
            theme.tints[at] = match (given, base) {
                (Some((_, color, bold, italic)), base) => Tint {
                    color: color.or(base.map(|b| b.color)).unwrap_or(usual),
                    bold: *bold,
                    italic: *italic,
                },
                (None, Some(base)) => Tint {
                    color: if colors.is_empty() { base.color } else { usual },
                    ..base
                },
                (None, None) => Tint {
                    color: usual,
                    bold: false,
                    italic: false,
                },
            };
        }
        (theme, mistakes)
    }
}

const COLORS: &[&str] = &[
    "background",
    "foreground",
    "quiet-text",
    "accent",
    "selection",
    "panel",
    "line",
    "hover",
    "red",
    "orange",
    "yellow",
    "green",
    "cyan",
    "blue",
    "magenta",
];
/// What only Omarchy uses, besides every name with a _ in it.
const IGNORED: &[&str] = &["mode", "muted", "brown", "cursor"];

/// The colors of the theme the Omarchy desktop has on now, if this is one.
pub fn omarchy_current() -> Option<String> {
    let state = match std::env::var_os("XDG_STATE_HOME") {
        Some(dir) if !dir.is_empty() => dir.into(),
        _ => std::env::home_dir()?.join(".local/state"),
    };
    let text = std::fs::read_to_string(state.join("omarchy/current/theme/colors.toml")).ok()?;
    text.contains("background").then_some(text)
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
        for (name, text) in OWN.iter().chain(OMARCHY) {
            let (theme, mistakes) = Theme::read(name, text, 0);
            assert!(mistakes.is_empty(), "{name}: {mistakes:?}");
            assert!(theme.background != theme.text, "{name}");
        }
        let example = include_str!("../assets/theme.toml");
        assert_eq!(Theme::read("example", example, 0).1, []);
    }

    #[test]
    fn a_theme_says_what_is_wrong_and_takes_the_rest() {
        let text = "based-on = \"annie-dark\"\naccent = \"red\"\n\ntext-size = 200\n\
                    blue = \"#0000ff\" # sky\ncode-keyword = \"bold\"\nshape = 1\nwhat";
        let (theme, mistakes) = Theme::read("mine", text, 0);
        let lines: Vec<usize> = mistakes.iter().map(|m| m.line).collect();
        assert_eq!(lines, [2, 4, 7, 8]);
        let (dark, _) = Theme::named("annie-dark").unwrap();
        assert!(theme.background == dark.background && theme.blue != dark.blue);
        assert!(theme.tint(Tone::Word).bold && theme.tint(Tone::Word).color == dark.magenta);
    }
}
