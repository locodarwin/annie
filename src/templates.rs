//! What new files can begin with: the markdown files in the folder `templates` beside the
//! settings. A few are put there the first time.

use std::path::{Path, PathBuf};

use crate::diagram::{DAYS, MONTHS, days, weekday};
use crate::file;
use crate::lang::{self, say};
use crate::settings;
use crate::sys::Time;

const FIRST: &[(&str, &str)] = &[
    ("Meeting", include_str!("../assets/templates/Meeting.md")),
    ("Journal", include_str!("../assets/templates/Journal.md")),
    ("Readme", include_str!("../assets/templates/Readme.md")),
];

/// The folder, made with the first templates in it if there is none.
pub fn folder() -> Result<PathBuf, String> {
    let folder = settings::folder().ok_or(say!("There is no folder for templates"))?;
    let folder = folder.join("templates");
    if !folder.is_dir() {
        let made = std::fs::create_dir_all(&folder);
        made.map_err(|e| say!("The folder for templates can't be made: {e}", e))?;
        for (name, text) in FIRST {
            file::write(&folder.join(format!("{name}.md")), text.as_bytes())?;
        }
    }
    Ok(folder)
}

pub fn all() -> Result<Vec<PathBuf>, String> {
    let mut all = crate::files::under(&folder()?, 1000);
    all.retain(|path| {
        let ending = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        crate::document::is_markdown(ending)
    });
    Ok(all)
}

pub fn name(path: &Path) -> String {
    let name = path.file_stem().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// Puts a text among the templates, under a name that is free. Says where.
pub fn add(name: &str, text: &str) -> Result<PathBuf, String> {
    let plain = |c: char| match c {
        '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
        c if c.is_control() => ' ',
        c => c,
    };
    let name: String = name.chars().map(plain).take(60).collect();
    let name = match name.trim().trim_matches('.') {
        "" => say!("Template"),
        name => name,
    };
    let path = crate::files::free(&folder()?, &format!("{name}.md"));
    file::write(&path, text.as_bytes())?;
    Ok(path)
}

/// A template's text for now, and where the cursor goes. A name in braces that means
/// nothing here stays.
pub fn filled(text: &str, now: &Time) -> (String, usize) {
    let Time {
        year,
        month,
        day,
        hour,
        minute,
        ..
    } = *now;
    let mut out = String::with_capacity(text.len() + 64);
    let (mut rest, mut cursor) = (text, None);
    while let Some((before, after)) = rest.split_once("{{") {
        out += before;
        let word = after.split_once("}}").filter(|(w, _)| w.len() < 20);
        let filled = word.and_then(|(word, _)| {
            Some(match word.trim() {
                "date" => format!("{year}-{month:02}-{day:02}"),
                "long-date" => {
                    let month = lang::word(MONTHS[(month - 1) as usize % 12]);
                    say!("{day} {month} {year}", day, month, year)
                }
                "weekday" => {
                    let day = weekday(days(year as i64, month as i64, day as i64));
                    lang::word(DAYS[day as usize]).to_owned()
                }
                "year" => year.to_string(),
                "time" => format!("{hour:02}:{minute:02}"),
                "cursor" => {
                    cursor.get_or_insert(out.len());
                    String::new()
                }
                _ => return None,
            })
        });
        match (filled, word) {
            (Some(filled), Some((_, after))) => {
                out += &filled;
                rest = after;
            }
            _ => {
                out += "{{";
                rest = after;
            }
        }
    }
    out += rest;
    (out, cursor.unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_template_is_filled_in() {
        let now = Time {
            year: 2026,
            month: 12,
            day: 4,
            hour: 9,
            minute: 5,
            second: 0,
        };
        let text = "é {{date}} {{ long-date }} {{weekday}} {{time}} {{x}} {{ {{cursor}}!";
        let (text, cursor) = filled(text, &now);
        assert_eq!(text, "é 2026-12-04 4 December 2026 Friday 09:05 {{x}} {{ !");
        assert_eq!(&text[cursor..], "!");
    }
}
