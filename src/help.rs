//! Help: every command and its keys, as a page.

use crate::lang::{say, word};
use gpui::App;

use crate::commands::{self, ALL};
use crate::settings::{self, Settings, When, spelled};
use crate::theme;

pub fn text(cx: &App) -> String {
    let settings = cx.global::<Settings>();
    let path = |path: Option<std::path::PathBuf>| path.unwrap_or_default().display().to_string();
    let every = say!(
        "Every command can be run by its name: {palette} opens a list, and typing a part of the name finds it.",
        palette = key(commands::Command::Palette, cx)
    );
    let change = say!(
        "The keys can be changed, along with everything else, in the settings: {open} opens them. They are in {settings}, and count as soon as the file is saved.",
        open = key(commands::Command::Settings, cx),
        settings = format!("`{}`", path(settings::path()))
    );
    let theme = say!(
        "A theme is a file in {themes}, named after the theme, such as {name}. It counts as soon as it is saved. This is one, and it can leave out any of these lines:",
        themes = format!("`{}`", path(theme::folder())),
        name = "`mine.toml`"
    );
    let mut out = format!(
        "# {}\n\n{every}\n\n{change}\n\n## {}\n\n{theme}\n\n```toml\n{}```\n\n{}\n",
        say!("Keys and commands"),
        say!("Your own theme"),
        include_str!("../assets/theme.toml"),
        say!(
            "The fonts, the text size and the line length can stand in the settings too, and those come before the theme's."
        ),
    );
    for group in commands::groups() {
        out += &format!(
            "\n## {}\n\n| {} | {} | {} |\n| --- | --- | --- |\n",
            word(group),
            say!("Command"),
            say!("Keys"),
            say!("Name in the settings")
        );
        for info in ALL.iter().filter(|info| info.group == group) {
            let keys = settings.keys_of(info.command);
            let keys = keys.iter().map(|(when, key)| {
                let key = shown(&spelled(key));
                match when {
                    When::Always => key,
                    When::Reading => say!("{key} while reading", key),
                    When::Editing => say!("{key} while editing", key),
                    When::Normal => say!("{key} in Vim's normal mode", key),
                }
            });
            let keys = keys.collect::<Vec<_>>().join(", ");
            out += &format!("| {} | {keys} | `{}` |\n", info.title(), info.name);
        }
    }
    out
}

fn key(command: commands::Command, cx: &App) -> String {
    match settings::key(command, cx) {
        key if key.is_empty() => format!("`{}`", commands::name(command)),
        key => shown(&key),
    }
}

/// A key as code, where a sign that means something in markdown is only itself.
fn shown(key: &str) -> String {
    match key.contains('`') {
        true => format!("`` {key} ``"),
        false => format!("`{}`", key.replace('|', "\\|")),
    }
}
