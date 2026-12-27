//! What the user can choose. It is all in one text file, `settings.toml`, which annie reads
//! again whenever it is saved, and changes a line of when something is chosen in a window.

use std::path::PathBuf;

use gpui::{App, Global, KeyBinding, Keystroke, WindowAppearance};

use crate::commands::{self, ALL, Command, Info, Run};
use crate::export::Sheet;
use crate::file;
use crate::files;
use crate::lang::{self, say};
use crate::state;
use crate::theme::{self, Theme, Type};

#[derive(Clone, Debug, PartialEq)]
pub struct Mistake {
    /// From 1.
    pub line: usize,
    pub what: String,
}

/// Where a key works.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum When {
    Always,
    Reading,
    Editing,
    /// With Vim's keys, while letters are keys.
    Normal,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// The theme's name, or nothing to follow the system.
    /// None is the system's.
    pub language: Option<String>,
    pub theme: Option<String>,
    pub light_theme: String,
    pub dark_theme: String,
    /// Saves by itself when typing pauses, and when the window is left.
    pub autosave: bool,
    /// Long lines of source go on in the next row.
    pub wrap: bool,
    /// Opens what was open the last time.
    pub restore: bool,
    /// The Files panel is at the right, and Headings at the left.
    pub swap_panels: bool,
    /// What the Files panel shows, and in which order.
    pub files: files::Look,
    /// A small map of the document along the scroll bar.
    pub map: bool,
    /// The bar under the title.
    pub toolbar: bool,
    /// The bar over a selection.
    pub selection_bar: bool,
    /// How large menus, panels and the like are, of a hundred.
    pub interface_size: f32,
    /// The lines of source have numbers.
    pub line_numbers: bool,
    /// The count of words in the corner.
    pub word_count: bool,
    /// Broken links and the like are underlined.
    pub checks: bool,
    pub vim: bool,
    /// Looks for a new version once a day.
    pub updates: bool,
    /// Links lead on to what is moved in the Files panel.
    pub follow_links: bool,
    /// What a file had in it at each save is kept on this computer.
    pub keep_versions: bool,
    /// A bar at the foot of the window: how the document is shown, where the cursor is, words.
    pub status_bar: bool,
    /// Dims all but the paragraph the cursor is in.
    pub focus: bool,
    /// Keeps the line that is typed on at one height.
    pub typewriter: bool,
    /// Brackets, quotes and ticks close by themselves, and go around what is selected.
    pub close_pairs: bool,
    /// Curly quotes, dashes and the like come of straight ones as they are typed.
    pub smart_punctuation: bool,
    /// Where pasted pictures go, from the document's folder.
    pub pictures: String,
    /// The paper and the like that exports are made for.
    pub sheet: Sheet,
    pub kind: Type,
    keys: Vec<(When, Command, Vec<String>)>,
}

/// The least and the most that `interface-size` can be.
pub const INTERFACE: (f32, f32) = (70., 200.);

impl Default for Settings {
    fn default() -> Self {
        Settings {
            language: None,
            theme: None,
            light_theme: "annie-light".into(),
            dark_theme: "annie-dark".into(),
            autosave: false,
            wrap: true,
            restore: true,
            swap_panels: false,
            files: files::Look::default(),
            map: false,
            toolbar: true,
            selection_bar: true,
            interface_size: 100.,
            line_numbers: true,
            word_count: true,
            checks: true,
            vim: false,
            updates: false,
            follow_links: true,
            keep_versions: true,
            status_bar: false,
            focus: false,
            typewriter: false,
            close_pairs: true,
            smart_punctuation: false,
            pictures: String::new(),
            sheet: Sheet::default(),
            kind: Type::default(),
            keys: Vec::new(),
        }
    }
}

impl Global for Settings {}

/// What the settings were made from, to see when any of it changes.
#[derive(Clone, Default, PartialEq)]
pub struct Source {
    text: String,
    theme: Option<(String, String)>,
    omarchy: Option<String>,
}

/// What is in use now, besides the settings themselves.
#[derive(Default)]
struct Now {
    source: Source,
    /// Named when annie was started, it comes before the one in the file.
    theme: Option<String>,
    /// One that is only looked at, in the theme picker.
    trying: Option<String>,
    /// The theme is being edited, and its file isn't written yet.
    editing: bool,
    zoom: f32,
}

impl Global for Now {}

/// `~/.config/annie`, or `%APPDATA%\annie`.
pub fn folder() -> Option<PathBuf> {
    let named = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let folder = match cfg!(windows) {
        true => named("APPDATA"),
        false => named("XDG_CONFIG_HOME").or_else(|| Some(std::env::home_dir()?.join(".config"))),
    };
    Some(folder?.join("annie"))
}

pub fn path() -> Option<PathBuf> {
    Some(folder()?.join("settings.toml"))
}

/// Each line of a file like this one that says something, with its number from 1: a name
/// and its value, or what is wrong with it. A section is `[` and its name, with no value.
pub fn entries(text: &str) -> impl Iterator<Item = (usize, Result<(&str, String), String>)> {
    text.lines().enumerate().filter_map(|(number, line)| {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        Some((number + 1, entry(line)))
    })
}

fn entry(line: &str) -> Result<(&str, String), String> {
    if let Some(section) = line.strip_prefix('[') {
        let end = section.find(']').ok_or(say!("the ] is missing"))?;
        return Ok((&line[..end + 1], String::new()));
    }
    let (key, value) = line
        .split_once('=')
        .ok_or(say!("this isn't a name, = and a value"))?;
    let (key, value) = (key.trim().trim_matches('"'), value.trim());
    // Quotes keep a # from starting a comment. A list is its values with spaces between.
    let mut out = String::new();
    let mut quoted = None;
    for c in value.chars() {
        match (c, quoted) {
            (c, Some(q)) if c == q => quoted = None,
            (c, Some(_)) => out.push(c),
            ('"' | '\'', None) => quoted = Some(c),
            ('#', None) => break,
            ('[' | ']', None) => {}
            (',', None) => out.push('\n'),
            (c, None) => out.push(c),
        }
    }
    match quoted {
        Some(_) => Err(say!("the value of {key} has no closing quote", key)),
        None => Ok((key, out.trim().to_owned())),
    }
}

impl Settings {
    fn read(text: &str) -> (Settings, Vec<Mistake>) {
        let mut settings = Settings::default();
        let mut mistakes = Vec::new();
        let mut section = None;
        for (line, entry) in entries(text) {
            let read = entry.and_then(|(key, value)| match key.strip_prefix('[') {
                Some(name) => {
                    section = Some(match name {
                        "keys" => When::Always,
                        "keys.reading" => When::Reading,
                        "keys.editing" => When::Editing,
                        _ => {
                            return Err(say!("there is no [{name}]: only [keys], [keys.reading] and [keys.editing]", name));
                        }
                    });
                    Ok(())
                }
                None => match section {
                    Some(when) => settings.key(when, key, &value),
                    None => settings.set(key, &value),
                },
            });
            if let Err(what) = read {
                mistakes.push(Mistake { line, what });
            }
        }
        (settings, mistakes)
    }

    fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        let yes = || match value {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(say!("{key} is true or false", key)),
        };
        let theme = || match theme::source(value) {
            Some(_) => Ok(value.to_owned()),
            None => Err(say!("there is no theme {value}", value)),
        };
        if let Some(read) = self.kind.read(key, value) {
            return read;
        }
        if let Some(read) = self.sheet.read(key, value) {
            return read;
        }
        match key {
            "theme" if value == "system" => self.theme = None,
            "language" => {
                self.language = match value {
                    "system" => None,
                    value if lang::find(value).is_some() => Some(value.to_owned()),
                    value => return Err(say!("annie doesn't speak {value}", value)),
                }
            }
            "theme" => self.theme = Some(theme()?),
            "light-theme" => self.light_theme = theme()?,
            "dark-theme" => self.dark_theme = theme()?,
            "autosave" => self.autosave = yes()?,
            "wrap" => self.wrap = yes()?,
            "restore" => self.restore = yes()?,
            "swap-panels" => self.swap_panels = yes()?,
            "files-order" => {
                self.files.order = match value {
                    "name" => files::Order::Name,
                    "changed" => files::Order::Changed,
                    "kind" => files::Order::Kind,
                    _ => {
                        let names = "name, changed, kind";
                        return Err(say!("{key} is one of {names}", key, names));
                    }
                }
            }
            "files-documents" => self.files.documents = yes()?,
            "files-hidden" => self.files.hidden = yes()?,
            "map" => self.map = yes()?,
            "toolbar" => self.toolbar = yes()?,
            "selection-bar" => self.selection_bar = yes()?,
            "interface-size" => {
                let size = value.trim_end_matches('%').parse().ok();
                let size = size.filter(|size| (INTERFACE.0..=INTERFACE.1).contains(size));
                let (least, most) = INTERFACE;
                self.interface_size = size.ok_or(say!(
                    "{key} is a number from {least} to {most}",
                    key,
                    least,
                    most
                ))?;
            }
            "line-numbers" => self.line_numbers = yes()?,
            "word-count" => self.word_count = yes()?,
            "checks" => self.checks = yes()?,
            "vim" => self.vim = yes()?,
            "updates" => self.updates = yes()?,
            "follow-links" => self.follow_links = yes()?,
            "keep-versions" => self.keep_versions = yes()?,
            "status-bar" => self.status_bar = yes()?,
            "focus-mode" => self.focus = yes()?,
            "typewriter" => self.typewriter = yes()?,
            "close-pairs" => self.close_pairs = yes()?,
            "smart-punctuation" => self.smart_punctuation = yes()?,
            "pictures" => self.pictures = value.to_owned(),
            _ => return Err(say!("there is no setting {key}", key)),
        }
        Ok(())
    }

    fn key(&mut self, when: When, name: &str, value: &str) -> Result<(), String> {
        let command = commands::named(name).ok_or(say!("there is no command {name}", name))?;
        let mut keys = Vec::new();
        for key in value.split('\n').map(str::trim).filter(|k| !k.is_empty()) {
            for press in key.split_whitespace() {
                let parsed = Keystroke::parse(leaked(press));
                let parsed = parsed.map_err(|_| say!("{press} is no key", press))?;
                let held = parsed.modifiers;
                let types =
                    parsed.key.chars().count() == 1 && !(held.control || held.alt || held.platform);
                if types && when != When::Reading {
                    return Err(say!(
                        "{press} by itself has to type: a key like this goes under [keys.reading]",
                        press
                    ));
                }
            }
            keys.push(key.to_owned());
        }
        self.keys.push((when, command, keys));
        Ok(())
    }

    /// Every key, and what it runs where. Later ones come first.
    fn bindings(&self) -> Vec<(When, Command, String)> {
        let mut out = Vec::new();
        for Info { command, keys, .. } in ALL {
            let given = |(when, c, _): &&(When, Command, Vec<String>)| {
                *when == When::Always && c == command
            };
            if self.keys.iter().find(given).is_none() {
                out.extend(keys.iter().map(|k| (When::Always, *command, k.to_string())));
            }
        }
        if self.vim {
            let keys = VIM
                .iter()
                .map(|(key, command)| (When::Normal, *command, key.to_string()));
            out.extend(keys);
        }
        for (when, command, keys) in &self.keys {
            out.extend(keys.iter().map(|k| (*when, *command, k.clone())));
        }
        out
    }

    /// Whether the user gave a command keys of their own.
    pub fn has_own_keys(&self, command: Command) -> bool {
        let own =
            |(when, c, _): &(When, Command, Vec<String>)| *when == When::Always && *c == command;
        self.keys.iter().any(own)
    }

    /// A command's keys as they are now, the first of them first.
    pub fn keys_of(&self, command: Command) -> Vec<(When, String)> {
        let all = self.bindings();
        let own = all.iter().filter(|(_, c, _)| *c == command);
        // One that something else took since isn't its key any more.
        let last = |when: When, key: &str| {
            let found = all.iter().rev().find(|(w, _, k)| *w == when && k == key);
            found.is_none_or(|(_, c, _)| *c == command)
        };
        own.filter(|(w, _, k)| last(*w, k))
            .map(|(w, _, k)| (*w, k.clone()))
            .collect()
    }
}

/// The keys that Vim has something of its own for.
const VIM: &[(&str, Command)] = &[
    ("ctrl-r", Command::Redo),
    ("ctrl-d", Command::HalfDown),
    ("ctrl-u", Command::HalfUp),
    ("ctrl-f", Command::PageDown),
    ("ctrl-b", Command::PageUp),
    ("ctrl-e", Command::ScrollDown),
    ("ctrl-y", Command::ScrollUp),
    ("ctrl-o", Command::Back),
    ("ctrl-i", Command::Forward),
];

/// A key as people write it: `Ctrl+Shift+S`.
pub fn spelled(keys: &str) -> String {
    let press = |press: &str| {
        let mut out = String::new();
        let mut rest = press;
        while let Some((held, after)) = rest.split_once('-').filter(|(_, a)| !a.is_empty()) {
            out += &match held {
                "ctrl" | "secondary" => say!("Ctrl").to_owned(),
                "cmd" | "super" | "win" => say!("Super").to_owned(),
                "shift" => say!("Shift").to_owned(),
                held => held[..1].to_uppercase() + &held[1..],
            };
            out.push('+');
            rest = after;
        }
        out + &match rest {
            "pageup" => say!("PgUp").to_owned(),
            "pagedown" => say!("PgDn").to_owned(),
            "escape" => say!("Esc").to_owned(),
            "delete" => say!("Del").to_owned(),
            "insert" => say!("Ins").to_owned(),
            "home" => say!("Home").to_owned(),
            "end" => say!("End").to_owned(),
            "space" => say!("Space").to_owned(),
            "backspace" => say!("Backspace").to_owned(),
            "enter" => say!("Enter").to_owned(),
            "left" => say!("Left").to_owned(),
            "right" => say!("Right").to_owned(),
            "up" => say!("Up").to_owned(),
            "down" => say!("Down").to_owned(),
            key => {
                let first = key.chars().next().map_or(0, char::len_utf8);
                key[..first].to_uppercase() + &key[first..]
            }
        }
    };
    let presses: Vec<String> = keys.split_whitespace().map(press).collect();
    presses.join(" ")
}

/// The keys of a command, for a menu. Empty if it has none.
pub fn key(command: Command, cx: &App) -> String {
    let keys = cx.global::<Settings>().keys_of(command);
    let first = keys.iter().find(|(when, _)| *when != When::Reading);
    first
        .or(keys.first())
        .map(|(_, key)| spelled(key))
        .unwrap_or_default()
}

/// GPUI wants its keys to last as long as the program. There are only so many of them.
fn leaked(text: &str) -> &'static str {
    use std::cell::RefCell;
    use std::collections::HashSet;
    thread_local!(static KEPT: RefCell<HashSet<&'static str>> = RefCell::default());
    KEPT.with_borrow_mut(|kept| match kept.get(text) {
        Some(same) => same,
        None => {
            let new: &'static str = String::from(text).leak();
            kept.insert(new);
            new
        }
    })
}

// ---- in use

/// Reads the files that say how annie looks and works. Not to be done at every frame.
pub fn read(theme: Option<String>) -> Source {
    let text = path().and_then(|p| std::fs::read_to_string(p).ok());
    let text = text.unwrap_or_default();
    let theme = theme.and_then(|name| Some((name.clone(), theme::source(&name)?)));
    Source {
        text,
        theme,
        omarchy: theme::omarchy_current(),
    }
}

/// The name of the theme in use, for `read`. None if it is the desktop's.
pub fn theme_name(cx: &App) -> Option<String> {
    let (settings, now) = (cx.global::<Settings>(), cx.global::<Now>());
    let named = now.trying.as_ref().or(now.theme.as_ref());
    if let Some(name) = named.or(settings.theme.as_ref()) {
        return Some(name.clone());
    }
    let usual = Settings::default();
    let dark = matches!(
        cx.window_appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    );
    // Omarchy's own goes with the desktop, unless others were chosen for light and dark.
    let own = (&settings.light_theme, &settings.dark_theme);
    if own == (&usual.light_theme, &usual.dark_theme) && now.source.omarchy.is_some() {
        return None;
    }
    let name = if dark {
        &settings.dark_theme
    } else {
        &settings.light_theme
    };
    Some(name.clone())
}

pub fn start(theme: Option<String>, cx: &mut App) -> Vec<String> {
    let zoom = state::zoom();
    let source = read(None);
    cx.set_global(Settings::default());
    cx.set_global(Now {
        source: source.clone(),
        theme,
        trying: None,
        editing: false,
        zoom,
    });
    let empty = Theme::read("", "", 0).0;
    cx.set_global(empty);
    apply(source, cx)
}

/// Whether what was read is another than what is in use.
pub fn is_new(source: &Source, cx: &App) -> bool {
    let now = cx.global::<Now>();
    !now.editing && now.source != *source
}

/// Takes what was read into use, and says what is wrong with it.
pub fn apply(source: Source, cx: &mut App) -> Vec<String> {
    let (settings, mistakes) = Settings::read(&source.text);
    lang::choose(settings.language.as_deref());
    let mut wrong: Vec<String> = mistakes
        .iter()
        .map(|m| {
            say!(
                "settings.toml, line {line}: {what}",
                line = m.line,
                what = m.what
            )
        })
        .collect();
    theme::set_ui_scale(settings.interface_size / 100.);
    cx.set_global(settings);
    cx.global_mut::<Now>().source = source;
    bind(cx);

    // The settings may name another theme than the one that was read.
    let name = theme_name(cx);
    let source = &mut cx.global_mut::<Now>().source;
    if source.theme.as_ref().map(|(name, _)| name) != name.as_ref() {
        source.theme = name.and_then(|name| Some((name.clone(), theme::source(&name)?)));
    }
    let (theme, mistakes) = match (&source.theme, &source.omarchy) {
        (Some((name, text)), _) => Theme::read(name, text, 0),
        (None, Some(text)) => Theme::read("Omarchy's", text, 0),
        (None, None) => Theme::named("annie-light").expect("it is in the program"),
    };
    let name = theme.name.clone();
    wrong.extend(mistakes.iter().map(|m| {
        say!(
            "{name}.toml, line {line}: {what}",
            name,
            line = m.line,
            what = m.what
        )
    }));
    let kind = cx.global::<Settings>().kind.over(&theme.kind);
    let fonts = [&kind.font, &kind.heading_font, &kind.code_font];
    if fonts.iter().any(|f| f.is_some()) {
        let known = cx.text_system().all_font_names();
        let missing = fonts
            .into_iter()
            .flatten()
            .filter(|f| !known.iter().any(|k| k == *f));
        wrong.extend(missing.map(|font| say!("There is no font {font} on this computer", font)));
    }
    cx.set_global(theme);
    set_type(cx);
    wrong
}

fn set_type(cx: &mut App) {
    let kind = cx
        .global::<Settings>()
        .kind
        .over(&cx.global::<Theme>().kind);
    theme::set_type(&kind, cx.global::<Now>().zoom);
}

fn bind(cx: &mut App) {
    let bindings = cx.global::<Settings>().bindings();
    cx.clear_key_bindings();
    cx.bind_keys(bindings.iter().map(|(when, command, key)| {
        let place = match when {
            When::Always => "Annie",
            When::Reading => "Annie > Reading",
            When::Editing => "Annie > Editing",
            When::Normal => "Annie > Normal",
        };
        KeyBinding::new(leaked(key), Run(*command), Some(place))
    }));
}

/// Looks at a theme without choosing it, or no longer.
pub fn try_theme(name: Option<String>, cx: &mut App) {
    cx.global_mut::<Now>().trying = name;
    let source = cx.global::<Now>().source.clone();
    apply(source, cx);
}

/// Puts a theme on the screen from its text, before that is in a file.
pub fn show_theme(name: &str, text: &str, cx: &mut App) {
    let now = cx.global_mut::<Now>();
    now.editing = true;
    now.source.theme = Some((name.to_owned(), text.to_owned()));
    cx.set_global(Theme::read(name, text, 0).0);
    set_type(cx);
}

/// The file of the theme that was edited is written now. Says which setting is to name it.
pub fn theme_saved(cx: &mut App) -> &'static str {
    let now = cx.global_mut::<Now>();
    now.editing = false;
    let dark = matches!(
        cx.window_appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    );
    let now = cx.global::<Now>();
    let system = cx.global::<Settings>().theme.is_none() && now.theme.is_none();
    match (system && now.source.omarchy.is_none(), dark) {
        (true, true) => "dark-theme",
        (true, false) => "light-theme",
        (false, _) => "theme",
    }
}

/// Another theme than the one annie was started with was chosen since.
pub fn free_theme(cx: &mut App) {
    let now = cx.global_mut::<Now>();
    (now.theme, now.trying) = (None, None);
}

pub fn zoom(cx: &App) -> f32 {
    cx.global::<Now>().zoom
}

pub fn set_zoom(zoom: f32, cx: &mut App) {
    let zoom = zoom.clamp(0.5, 4.);
    cx.global_mut::<Now>().zoom = zoom;
    state::keep_zoom(zoom);
    set_type(cx);
}

/// Writes one setting into the file, and leaves the rest of it as it is.
pub fn write(key: &str, value: &str, cx: &mut App) -> Result<Vec<String>, String> {
    rewrite(&|text| with(text, key, value), cx)
}

/// Writes the keys of a command into the file, or takes them out for the usual ones.
pub fn write_keys(
    command: Command,
    keys: Option<&[String]>,
    cx: &mut App,
) -> Result<Vec<String>, String> {
    rewrite(&|text| with_keys(text, commands::name(command), keys), cx)
}

fn rewrite(new: &dyn Fn(&str) -> String, cx: &mut App) -> Result<Vec<String>, String> {
    let path = path().ok_or(say!("There is no folder for the settings"))?;
    let text = match path.exists() {
        true => file::read(&path)?.0,
        false => FIRST.to_owned(),
    };
    let text = new(&text);
    let made = path.parent().map_or(Ok(()), std::fs::create_dir_all);
    made.map_err(|e| say!("The settings can't be saved: {e}", e))?;
    file::write(&path, text.as_bytes())?;
    let mut source = cx.global::<Now>().source.clone();
    source.text = text;
    Ok(apply(source, cx))
}

/// The text with a setting in it: in place of the one that is there, or of the example of
/// it, or at the end of the settings, which is before the keys.
pub fn with(text: &str, key: &str, value: &str) -> String {
    let plain = ["true", "false"].contains(&value) || value.parse::<f32>().is_ok();
    let new = match plain {
        true => format!("{key} = {value}"),
        false => format!("{key} = \"{value}\""),
    };
    let mut lines: Vec<&str> = text.lines().collect();
    let end = lines.iter().position(|l| l.trim().starts_with('['));
    let end = end.unwrap_or(lines.len());
    let names = |line: &str, start: &str| {
        let line = line.trim().strip_prefix(start);
        line.is_some_and(|l| l.split_once('=').is_some_and(|(k, _)| k.trim() == key))
    };
    let own = lines[..end].iter().rposition(|l| names(l, ""));
    let example = || lines[..end].iter().position(|l| names(l, "# "));
    match own.or_else(example) {
        Some(at) => lines[at] = &new,
        None => {
            let filled = lines[..end].iter().rposition(|l| !l.trim().is_empty());
            lines.insert(filled.map_or(0, |at| at + 1), &new);
        }
    }
    lines.join("\n") + "\n"
}

/// The text with a command's keys in its `[keys]`, or without a line for them. They go last,
/// where they win over another command's.
fn with_keys(text: &str, name: &str, keys: Option<&[String]>) -> String {
    let quoted = |key: &String| match key.contains('"') {
        true => format!("'{key}'"),
        false => format!("\"{key}\""),
    };
    let new = keys.map(|keys| match keys {
        [one] => format!("{name} = {}", quoted(one)),
        keys => format!(
            "{name} = [{}]",
            keys.iter().map(quoted).collect::<Vec<_>>().join(", ")
        ),
    });
    let mut out: Vec<String> = Vec::new();
    // Where the last line is that says something in the section.
    let mut end = None;
    let mut inside = false;
    for line in text.lines() {
        let said = line.trim();
        if said.starts_with('[') {
            inside = said.starts_with("[keys]");
        }
        if inside
            && !said.starts_with('#')
            && let Some((key, _)) = said.split_once('=')
            && key.trim().trim_matches('"') == name
        {
            continue;
        }
        out.push(line.to_owned());
        if inside && !said.is_empty() && !said.starts_with('#') {
            end = Some(out.len());
        }
    }
    if let Some(new) = new {
        match end {
            Some(at) => out.insert(at, new),
            None => out.extend([String::new(), "[keys]".into(), new]),
        }
    }
    out.join("\n") + "\n"
}

/// The file as it first is, with an example of each setting.
pub const FIRST: &str = include_str!("../assets/settings.toml");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mistakes_have_their_line() {
        let text = "theme = \"nord\"\nautosave = yes\ntext-size = 18 # big\n\nsize = 3\n\
                    [keys]\nbold = \"ctrl-shift-b\"\nitalic = [\"alt-i\", \"f7\"]\nfly = \"f1\"\n\
                    save = \"s\"\n[keys.reading]\nscroll-down = \"j\"\n[mouse]\n";
        let (settings, mistakes) = Settings::read(text);
        let lines: Vec<usize> = mistakes.iter().map(|m| m.line).collect();
        assert_eq!(lines, [2, 5, 9, 10, 13]);
        assert_eq!(settings.theme.as_deref(), Some("nord"));
        assert_eq!(settings.kind.text_size, Some(18.));
        let keys = |c| settings.keys_of(c).into_iter().map(|(_, k)| k);
        assert_eq!(keys(Command::Italic).collect::<Vec<_>>(), ["alt-i", "f7"]);
        assert_eq!(
            keys(Command::ScrollDown).collect::<Vec<_>>(),
            ["ctrl-down", "j"]
        );
    }

    #[test]
    fn a_setting_goes_in_its_place() {
        let (first, mistakes) = Settings::read(FIRST);
        assert!(
            mistakes.is_empty() && first == Settings::default(),
            "{mistakes:?}"
        );
        let text = with(FIRST, "theme", "nord");
        let text = with(&text, "text-size", "18");
        let text = with(&text, "theme", "gruvbox");
        assert_eq!(text.lines().count(), FIRST.lines().count());
        let (settings, mistakes) = Settings::read(&text);
        assert!(mistakes.is_empty());
        assert_eq!(settings.theme.as_deref(), Some("gruvbox"));
        assert_eq!(
            with("[keys]\nnew = \"f2\"\n", "wrap", "false"),
            "wrap = false\n[keys]\nnew = \"f2\"\n"
        );
    }

    #[test]
    fn keys_go_in_their_section() {
        let two = ["ctrl-b".to_owned(), "f7".to_owned()];
        let text = with_keys(FIRST, "bold", Some(&two));
        let (settings, mistakes) = Settings::read(&text);
        assert!(mistakes.is_empty(), "{mistakes:?}");
        assert!(settings.has_own_keys(Command::Bold));
        let one = ["ctrl-'".to_owned()];
        let text = with_keys(&text, "italic", Some(&one));
        let text = with_keys(&text, "bold", Some(&one));
        assert!(text.ends_with("\n[keys]\nitalic = \"ctrl-'\"\nbold = \"ctrl-'\"\n"));
        let text = with_keys(
            "[keys]\nbold = \"f7\"\n\n[keys.reading]\nbold = \"b\"\n",
            "bold",
            None,
        );
        assert_eq!(text, "[keys]\n\n[keys.reading]\nbold = \"b\"\n");
    }

    #[test]
    fn every_example_is_right() {
        let mut text = String::new();
        for line in FIRST.lines() {
            let example = line
                .strip_prefix("# ")
                .filter(|l| l.contains(" = ") || l.starts_with('['));
            text += example.unwrap_or("");
            text.push('\n');
        }
        assert_eq!(Settings::read(&text).1, []);
    }
}
