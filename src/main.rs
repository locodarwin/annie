// No console window beside the app on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod buffer;
mod code;
#[allow(dead_code)] // the palette and the settings will read all of it
mod commands;
mod document;
mod editor;
mod field;
mod file;
mod files;
#[allow(dead_code)] // the export will use all of it
mod html;
mod md;
mod menu;
mod page;
mod panes;
mod picker;
mod settings;
mod shell;
mod state;
mod sys;
mod text;
mod theme;
mod unicode;
mod unicode_data;
mod windows;
mod workspace;

use std::borrow::Cow;
use std::path::PathBuf;

use gpui::{App, AssetSource, SharedString};
use theme::Theme;

/// The icons, which are in the program.
struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let icon: &[u8] = match path {
            "icons/caution.svg" => include_bytes!("../assets/icons/caution.svg"),
            "icons/check.svg" => include_bytes!("../assets/icons/check.svg"),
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
    // A theme named here stays; otherwise annie follows the system.
    let mut chosen = None;
    let mut files: Vec<PathBuf> = Vec::new();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str().unwrap_or_default() {
            "--theme" => {
                let name = args.next().unwrap_or_else(|| fail("--theme takes a name"));
                let name = name.to_string_lossy();
                let theme = Theme::named(&name);
                chosen = Some(theme.unwrap_or_else(|| fail(&format!("there is no theme {name}"))));
            }
            "--themes" => return theme::names().for_each(|name| println!("{name}")),
            "--version" | "-V" => return println!("annie {}", env!("CARGO_PKG_VERSION")),
            "--help" => return println!("{USAGE}"),
            "--" => files.extend(args.by_ref().map(PathBuf::from)),
            option if option.starts_with('-') => fail(&format!("what is {option}?")),
            _ => files.push(arg.into()),
        }
    }

    // With a theme of its own it is an annie of its own.
    let alone = chosen.is_some();
    let absolute = |path: PathBuf| std::path::absolute(&path).unwrap_or(path);
    let files: Vec<PathBuf> = files.into_iter().map(absolute).collect();
    if !alone && sys::send(&files) {
        return;
    }

    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            let follow = chosen.is_none();
            cx.set_global(chosen.unwrap_or_else(|| Theme::for_system(cx.window_appearance())));
            let fonts = FONTS.iter().map(|font| Cow::Borrowed(*font)).collect();
            if let Err(error) = cx.text_system().add_fonts(fonts) {
                eprintln!("annie: its fonts can't be used: {error}");
            }
            commands::bind(cx);
            cx.set_global(settings::Settings::default());
            windows::start(files, follow, alone, cx);
        });
}
