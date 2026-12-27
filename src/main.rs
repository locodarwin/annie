// No console window beside the app on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod buffer;
mod check;
mod clip;
mod code;
mod colors;
mod commands;
mod compare;
mod contents;
mod controls;
mod convert;
mod count;
mod diagram;
mod diff;
mod document;
mod editor;
mod embed;
mod emoji;
mod export;
mod field;
mod file;
mod files;
mod find;
mod flate;
mod font;
mod help;
#[allow(dead_code)] // the export will use all of it
mod html;
mod import;
mod lang;
mod markup;
mod md;
mod menu;
mod notes;
mod outline;
mod page;
mod panes;
mod pdf;
mod peek;
mod picker;
mod preferences;
mod print;
mod regex;
mod register;
mod relink;
mod search;
mod settings;
mod shell;
mod slides;
mod spoken;
mod state;
mod sys;
mod table;
mod templates;
mod text;
mod theme;
mod unicode;
mod unicode_data;
mod update;
mod versions;
mod viewer;
mod vim;
mod windows;
mod workspace;

use std::borrow::Cow;
use std::path::PathBuf;

use gpui::{App, AssetSource, SharedString};

/// The icons, which are in the program.
struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let icon: &[u8] = match path {
            "icons/caution.svg" => include_bytes!("../assets/icons/caution.svg"),
            "icons/check.svg" => include_bytes!("../assets/icons/check.svg"),
            "icons/clock.svg" => include_bytes!("../assets/icons/clock.svg"),
            "icons/headings.svg" => include_bytes!("../assets/icons/headings.svg"),
            "icons/tag.svg" => include_bytes!("../assets/icons/tag.svg"),
            "icons/copy.svg" => include_bytes!("../assets/icons/copy.svg"),
            "icons/important.svg" => include_bytes!("../assets/icons/important.svg"),
            "icons/note.svg" => include_bytes!("../assets/icons/note.svg"),
            "icons/tip.svg" => include_bytes!("../assets/icons/tip.svg"),
            "icons/warning.svg" => include_bytes!("../assets/icons/warning.svg"),
            "icons/down.svg" => include_bytes!("../assets/icons/down.svg"),
            "icons/right.svg" => include_bytes!("../assets/icons/right.svg"),
            "icons/new-file.svg" => include_bytes!("../assets/icons/new-file.svg"),
            "icons/new-folder.svg" => include_bytes!("../assets/icons/new-folder.svg"),
            "icons/pin.svg" => include_bytes!("../assets/icons/pin.svg"),
            "icons/files.svg" => include_bytes!("../assets/icons/files.svg"),
            "icons/back.svg" => include_bytes!("../assets/icons/back.svg"),
            "icons/ahead.svg" => include_bytes!("../assets/icons/ahead.svg"),
            "icons/above.svg" => include_bytes!("../assets/icons/above.svg"),
            "icons/more.svg" => include_bytes!("../assets/icons/more.svg"),
            "icons/up.svg" => include_bytes!("../assets/icons/up.svg"),
            "icons/code.svg" => include_bytes!("../assets/icons/code.svg"),
            "icons/link.svg" => include_bytes!("../assets/icons/link.svg"),
            "icons/list.svg" => include_bytes!("../assets/icons/list.svg"),
            "icons/task.svg" => include_bytes!("../assets/icons/task.svg"),
            "icons/quote.svg" => include_bytes!("../assets/icons/quote.svg"),
            "icons/panel.svg" => include_bytes!("../assets/icons/panel.svg"),
            "icons/search.svg" => include_bytes!("../assets/icons/search.svg"),
            "icons/plus.svg" => include_bytes!("../assets/icons/plus.svg"),
            "icons/menu.svg" => include_bytes!("../assets/icons/menu.svg"),
            "icons/close.svg" => include_bytes!("../assets/icons/close.svg"),
            "icons/dot.svg" => include_bytes!("../assets/icons/dot.svg"),
            "icons/maximize.svg" => include_bytes!("../assets/icons/maximize.svg"),
            "icons/minimize.svg" => include_bytes!("../assets/icons/minimize.svg"),
            "icons/restore.svg" => include_bytes!("../assets/icons/restore.svg"),
            _ => return Ok(None),
        };
        Ok(Some(Cow::Borrowed(icon)))
    }

    fn list(&self, _: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

const USAGE: &str = "usage: annie [--theme <name>] [file...]\n       annie --themes | --version";

/// The page's type, and the source's and code's.
const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../assets/fonts/Inter-Italic.ttf"),
    include_bytes!("../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../assets/fonts/Inter-SemiBoldItalic.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Italic.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-BoldItalic.ttf"),
];

fn fail(message: &str) -> ! {
    eprintln!("annie: {message}\n{USAGE}");
    std::process::exit(1);
}

fn main() {
    // A theme named here comes before the settings.
    let mut chosen = None;
    let mut files: Vec<PathBuf> = Vec::new();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str().unwrap_or_default() {
            "--theme" => {
                let name = args.next().unwrap_or_else(|| fail("--theme takes a name"));
                let name = name.to_string_lossy().into_owned();
                if theme::source(&name).is_none() {
                    fail(&format!("there is no theme {name}"));
                }
                chosen = Some(name);
            }
            "--themes" => return theme::names().iter().for_each(|name| println!("{name}")),
            "--version" | "-V" => return println!("annie {}", env!("CARGO_PKG_VERSION")),
            "--help" => return println!("{USAGE}"),
            "--" => files.extend(args.by_ref().map(PathBuf::from)),
            option if option.starts_with('-') => fail(&format!("what is {option}?")),
            _ => files.push(arg.into()),
        }
    }

    let absolute = |path: PathBuf| std::path::absolute(&path).unwrap_or(path);
    let files: Vec<PathBuf> = files.into_iter().map(absolute).collect();
    if chosen.is_none() && sys::send(&files) {
        return;
    }

    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            let fonts = FONTS.iter().map(|font| Cow::Borrowed(*font)).collect();
            if let Err(error) = cx.text_system().add_fonts(fonts) {
                eprintln!("annie: its fonts can't be used: {error}");
            }
            windows::start(files, chosen, cx);
        });
}
