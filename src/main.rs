// No console window beside the app on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod shell;
mod theme;

use std::borrow::Cow;

use gpui::{
    App, AssetSource, Bounds, Context, SharedString, TitlebarOptions, Window,
    WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowOptions, div, prelude::*,
    px, size,
};
use theme::Theme;

struct Annie;

impl Render for Annie {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div().size_full().into_any_element();
        shell::shell("Untitled".into(), page, window, cx)
    }
}

/// The icons, which are in the program.
struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let icon: &[u8] = match path {
            "icons/close.svg" => include_bytes!("../assets/icons/close.svg"),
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

const USAGE: &str = "usage: annie [--theme <name>]\n       annie --themes | --version";

fn fail(message: &str) -> ! {
    eprintln!("annie: {message}\n{USAGE}");
    std::process::exit(1);
}

fn main() {
    // A theme named here stays; otherwise annie follows the system.
    let mut chosen = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--theme" => {
                let name = args.next().unwrap_or_else(|| fail("--theme takes a name"));
                let theme = Theme::named(&name);
                chosen = Some(theme.unwrap_or_else(|| fail(&format!("there is no theme {name}"))));
            }
            "--themes" => return theme::names().for_each(|name| println!("{name}")),
            "--version" | "-V" => return println!("annie {}", env!("CARGO_PKG_VERSION")),
            "--help" => return println!("{USAGE}"),
            _ => fail(&format!("what is {arg}?")),
        }
    }

    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            let follow = chosen.is_none();
            cx.set_global(chosen.unwrap_or_else(|| Theme::for_system(cx.window_appearance())));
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
                cx.new(|_| Annie)
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
