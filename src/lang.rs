//! What annie says, in the language of whoever uses it. English stands in the code, and is
//! what the others are looked up by: each has a file in `assets/languages`.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct Language {
    pub code: &'static str,
    /// What it calls itself.
    pub name: &'static str,
    text: &'static str,
    /// Which of the forms split by `|` goes with a number.
    form: fn(u64) -> usize,
    words: OnceLock<HashMap<&'static str, &'static str>>,
}

const fn language(
    code: &'static str,
    name: &'static str,
    text: &'static str,
    form: fn(u64) -> usize,
) -> Language {
    Language {
        code,
        name,
        text,
        form,
        words: OnceLock::new(),
    }
}

fn one(n: u64) -> usize {
    (n != 1) as usize
}

fn french(n: u64) -> usize {
    (n > 1) as usize
}

/// 1, 21, 31…; 2 to 4, 22 to 24…; and the others.
fn slavic(n: u64) -> usize {
    match (n % 10, n % 100) {
        (1, r) if r != 11 => 0,
        (2..=4, r) if !(12..=14).contains(&r) => 1,
        _ => 2,
    }
}

pub static ALL: [Language; 9] = [
    language("en", "English", "", one),
    language(
        "de",
        "Deutsch",
        include_str!("../assets/languages/de.txt"),
        one,
    ),
    language(
        "es",
        "Español",
        include_str!("../assets/languages/es.txt"),
        one,
    ),
    language(
        "fr",
        "Français",
        include_str!("../assets/languages/fr.txt"),
        french,
    ),
    language(
        "nl",
        "Nederlands",
        include_str!("../assets/languages/nl.txt"),
        one,
    ),
    language(
        "nb",
        "Norsk",
        include_str!("../assets/languages/nb.txt"),
        one,
    ),
    language(
        "sv",
        "Svenska",
        include_str!("../assets/languages/sv.txt"),
        one,
    ),
    language(
        "uk",
        "Українська",
        include_str!("../assets/languages/uk.txt"),
        slavic,
    ),
    language(
        "ru",
        "Русский",
        include_str!("../assets/languages/ru.txt"),
        slavic,
    ),
];

static NOW: AtomicUsize = AtomicUsize::new(0);

impl Language {
    /// A text on one line, and what it is in this language on the next, further in.
    fn words(&self) -> &HashMap<&'static str, &'static str> {
        let bare = |text: &'static str| match text.contains('\\') {
            true => &*text.replace("\\n", "\n").leak(),
            false => text,
        };
        self.words.get_or_init(|| {
            let mut out = HashMap::new();
            let mut key = "";
            for line in self.text.lines() {
                match line.strip_prefix('\t') {
                    Some(said) => _ = out.insert(bare(key), bare(said)),
                    None => key = line,
                }
            }
            out
        })
    }
}

/// The language with this code, also as in `de_AT.UTF-8`. Norwegian has more than one.
pub fn find(code: &str) -> Option<usize> {
    let code = code.split(['_', '-', '.', '@']).next()?.to_lowercase();
    let code = match code.as_str() {
        "no" | "nn" => "nb",
        code => code,
    };
    ALL.iter().position(|l| l.code == code)
}

/// Turns to a language, or to the system's.
pub fn choose(code: Option<&str>) {
    let system = || crate::sys::languages().iter().find_map(|l| find(l));
    let at = code.and_then(find).or_else(system).unwrap_or(0);
    NOW.store(at, Ordering::Relaxed);
}

pub fn now() -> &'static Language {
    &ALL[NOW.load(Ordering::Relaxed)]
}

pub fn word(text: &'static str) -> &'static str {
    now().words().get(text).copied().unwrap_or(text)
}

/// Puts values where a text has their names. Where a text has more than one form, `{n}` says
/// which.
pub fn fill(text: &'static str, with: &[(&str, &dyn Display)]) -> String {
    let language = now();
    let known = language.words().get(text);
    let (text, form) = match known {
        Some(text) => (*text, language.form),
        None => (text, one as fn(u64) -> usize),
    };
    let count = with.iter().find(|(name, _)| *name == "n");
    let count = count.map(|(_, n)| n.to_string());
    let text = match count {
        Some(n) if text.contains('|') => {
            let digits: String = n.chars().filter(char::is_ascii_digit).collect();
            let at = form(digits.parse().unwrap_or(0));
            text.split('|').nth(at).or(text.rsplit('|').next())
        }
        _ => Some(text),
    };
    let mut out = String::new();
    let mut rest = text.unwrap_or("");
    while let Some(at) = rest.find('{') {
        out += &rest[..at];
        rest = &rest[at + 1..];
        let name = rest.split('}').next().unwrap_or("");
        match with.iter().find(|(n, _)| *n == name) {
            Some((_, value)) => {
                out += &value.to_string();
                rest = &rest[name.len() + 1..];
            }
            None => out.push('{'),
        }
    }
    out + rest
}

/// A text in the language of now: `say!("Save")`, `say!("Save {name}?", name)`.
macro_rules! say {
    ($text:literal) => {
        $crate::lang::word($text)
    };
    ($text:literal, $($name:ident $(= $value:expr)?),+ $(,)?) => {
        $crate::lang::fill($text, &[$((stringify!($name), &$crate::lang::say!(@ $name $($value)?))),+])
    };
    (@ $name:ident) => { $name };
    (@ $name:ident $value:expr) => { $value };
}

/// A text in a table, to be looked up with [`word`] where it is shown.
macro_rules! text {
    ($text:literal) => {
        $text
    };
}

pub(crate) use {say, text};

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Every text that the code asks for, from the code itself.
    fn wanted() -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut folders = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(folder) = folders.pop() {
            for path in std::fs::read_dir(folder).unwrap().flatten() {
                let path = path.path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let code = std::fs::read_to_string(&path).unwrap();
                if path.ends_with("lang.rs") {
                    continue;
                }
                for part in ["say!(", "text!("]
                    .iter()
                    .flat_map(|m| code.split(m).skip(1))
                {
                    let Some(text) = part.trim_start().strip_prefix('"') else {
                        continue;
                    };
                    let mut end = 0;
                    while !text[end..].starts_with('"') {
                        end += 1 + text[end..].starts_with('\\') as usize;
                        while !text.is_char_boundary(end) {
                            end += 1;
                        }
                    }
                    out.insert(text[..end].replace("\\\"", "\"").replace("\\\\", "\\"));
                }
            }
        }
        for info in crate::commands::ALL {
            out.extend([info.title.to_owned(), info.group.to_owned()]);
        }
        let dates = crate::diagram::MONTHS.iter().chain(&crate::diagram::DAYS);
        out.extend(dates.map(|d| d.to_string()));
        out
    }

    /// What has a value in it, in order.
    fn names(text: &str) -> BTreeSet<&str> {
        let parts = text.split('{').skip(1);
        parts
            .filter_map(|p| p.split_once('}'))
            .map(|p| p.0)
            .collect()
    }

    #[test]
    fn every_language_says_everything() {
        let wanted = wanted();
        if let Ok(path) = std::env::var("ANNIE_TEXTS") {
            let all: Vec<_> = wanted.iter().map(|t| &**t).collect();
            return std::fs::write(path, all.join("\n")).unwrap();
        }
        let mut wrong = Vec::new();
        for language in &ALL[1..] {
            let words = language.words();
            for text in &wanted {
                let Some(said) = words.get(&**text) else {
                    wrong.push(format!("{}: nothing for {text:?}", language.code));
                    continue;
                };
                let forms = if text.contains('|') {
                    (language.form)(5) + 1
                } else {
                    1
                };
                let mut fine = said.split('|').count() == forms && !said.is_empty();
                // Every form of a language can be for more than one number, except in English.
                fine &= said.split('|').all(|s| {
                    let last = text.split('|').next_back().unwrap_or(text);
                    let least = names(last)
                        .into_iter()
                        .all(|n| n == "n" || names(s).contains(n));
                    least && names(s).is_subset(&names(last))
                });
                fine &= text.starts_with(' ') == said.starts_with(' ');
                fine &= text.ends_with('…') == said.ends_with('…');
                if !fine {
                    wrong.push(format!("{}: {said:?} for {text:?}", language.code));
                }
            }
            let more = words.keys().filter(|k| !wanted.contains(**k));
            wrong.extend(more.map(|k| format!("{}: nobody asks for {k:?}", language.code)));
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn numbers_have_their_forms() {
        let all: Vec<usize> = [1, 2, 5, 11, 12, 21, 22, 25, 111].map(slavic).into();
        assert_eq!(all, [0, 1, 2, 2, 2, 0, 1, 2, 2]);
        assert_eq!(
            fill("{n} word|{n} words", &[("n", &"1,001")]),
            "1,001 words"
        );
        assert_eq!(find("de_AT.UTF-8"), find("de"));
        assert_eq!(find("nn-NO"), find("nb"));
        assert_eq!(find("C"), None);
    }
}
