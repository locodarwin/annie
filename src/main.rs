// No console window beside the app on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod buffer;
mod code;
#[allow(dead_code)] // the palette and the settings will read all of it
mod commands;
mod document;
mod editor;
mod file;
#[allow(dead_code)] // the export will use all of it
mod html;
mod md;
mod page;
mod shell;
mod text;
mod theme;
mod unicode;
mod unicode_data;
mod workspace;

use std::borrow::Cow;
use std::path::PathBuf;

use gpui::{
    App, AssetSource, Bounds, Focusable, SharedString, TitlebarOptions, WindowBackgroundAppearance,
    WindowBounds, WindowDecorations, WindowOptions, prelude::*, px, size,
};
use theme::Theme;
use workspace::Workspace;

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
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1080.), px(760.)),
                    cx,
                ))),
                window_min_size: Some(size(px(360.), px(240.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("annie".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                app_id: Some("annie".into()),
                window_decorations: Some(WindowDecorations::Client),
                // For the shadow and the round corners annie draws on Linux.
                window_background: match cfg!(windows) {
                    true => WindowBackgroundAppearance::Opaque,
                    false => WindowBackgroundAppearance::Transparent,
                },
                ..Default::default()
            };
            cx.open_window(options, move |window, cx| {
                if follow {
                    window
                        .observe_window_appearance(|window, cx| {
                            cx.set_global(Theme::for_system(window.appearance()));
                            window.refresh();
                        })
                        .detach();
                }
                let workspace = cx.new(|cx| Workspace::new(files, window, cx));
                window.focus(&workspace.focus_handle(cx), cx);
                workspace
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
