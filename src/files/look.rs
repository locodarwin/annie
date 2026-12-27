//! What the Files panel has in it: a folder's tree in some order, or what is found by name.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::SystemTime;

use gpui::SharedString;

use super::{LEFT_OUT, natural};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Order {
    #[default]
    Name,
    /// The last changed first.
    Changed,
    Kind,
}

/// What shows, and how it is sorted.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Look {
    pub order: Order,
    pub documents: bool,
    pub hidden: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Row {
    pub path: PathBuf,
    pub name: SharedString,
    /// The folder it was found in, from the panel's on.
    pub place: SharedString,
    pub depth: usize,
    pub folder: bool,
}

pub fn is_document(path: &Path) -> bool {
    let kind = path.extension().and_then(|e| e.to_str());
    let kind = kind.unwrap_or_default().to_lowercase();
    [
        "md", "markdown", "mdown", "mkd", "mkdn", "mdx", "txt", "text",
    ]
    .contains(&&*kind)
}

/// Whether a system hides it, or keeps it for itself.
fn is_hidden(entry: &fs::DirEntry, name: &str) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if entry.metadata().is_ok_and(|m| m.file_attributes() & 2 != 0) {
            return true;
        }
    }
    let _ = entry;
    let own = [
        "thumbs.db",
        "desktop.ini",
        "$recycle.bin",
        "system volume information",
    ];
    name.starts_with('.') || own.contains(&&*name.to_lowercase())
}

/// What a folder and the open ones in it hold, folders first.
pub fn list(
    folder: &Path,
    open: &BTreeSet<PathBuf>,
    look: Look,
    depth: usize,
    rows: &mut Vec<Row>,
) -> io::Result<()> {
    let mut found: Vec<(Row, SystemTime)> = Vec::new();
    for entry in fs::read_dir(folder)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !look.hidden && is_hidden(&entry, &name) {
            continue;
        }
        let path = entry.path();
        let folder = is_folder(&entry);
        if look.documents && !folder && !is_document(&path) {
            continue;
        }
        let changed = match look.order {
            Order::Changed => entry.metadata().and_then(|m| m.modified()).ok(),
            _ => None,
        };
        let row = Row {
            folder,
            path,
            name: name.into(),
            place: "".into(),
            depth,
        };
        found.push((row, changed.unwrap_or(SystemTime::UNIX_EPOCH)));
    }
    found.sort_by_cached_key(|(row, changed)| {
        let kind = match look.order {
            Order::Kind if !row.folder => row.path.extension().map(|e| e.to_ascii_lowercase()),
            _ => None,
        };
        let changed = std::cmp::Reverse(if row.folder {
            SystemTime::UNIX_EPOCH
        } else {
            *changed
        });
        (!row.folder, changed, kind, natural(&row.name))
    });
    for (row, _) in found {
        let inside = (row.folder && open.contains(&row.path)).then(|| row.path.clone());
        rows.push(row);
        if let Some(inside) = inside.filter(|_| depth < 40) {
            // One that can't be read has nothing to show.
            let _ = list(&inside, open, look, depth + 1, rows);
        }
    }
    Ok(())
}

fn is_folder(entry: &fs::DirEntry) -> bool {
    match entry.file_type() {
        Ok(kind) if kind.is_symlink() => entry.path().is_dir(),
        Ok(kind) => kind.is_dir(),
        Err(_) => false,
    }
}

/// How many files and folders are looked at, for a folder with a whole disk in it.
pub const MOST_SEEN: usize = 100_000;
const MOST_FOUND: usize = 500;

/// The files and folders below one whose names have some words in them, also in part. A
/// word may be in the name of the folder instead. It gives up once `now` isn't `turn`.
pub fn seek(folder: &Path, words: &str, look: Look, turn: usize, now: &AtomicUsize) -> Vec<Row> {
    let words = words.to_lowercase();
    let words: Vec<&str> = words.split_whitespace().collect();
    let mut found = Vec::new();
    let mut folders = std::collections::VecDeque::from([folder.to_owned()]);
    let mut seen = 0;
    while let Some(inside) = folders.pop_front() {
        let place = inside.strip_prefix(folder).unwrap_or(&inside);
        let place = place.to_string_lossy().into_owned();
        let above = place.to_lowercase();
        for entry in fs::read_dir(&inside).into_iter().flatten().flatten() {
            seen += 1;
            if seen > MOST_SEEN || now.load(Relaxed) != turn {
                folders.clear();
                break;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_dir = is_folder(&entry);
            if !look.hidden && is_hidden(&entry, &name) || is_dir && LEFT_OUT.contains(&&*name) {
                continue;
            }
            // A link to a folder could lead around in a circle.
            if is_dir && !entry.path().is_symlink() {
                folders.push_back(entry.path());
            }
            let lower = name.to_lowercase();
            let of_it = words.iter().filter(|w| lower.contains(**w)).count();
            let fits = of_it > 0 && words.iter().all(|w| lower.contains(w) || above.contains(w));
            if !fits || look.documents && !is_dir && !is_document(&entry.path()) {
                continue;
            }
            let begins = words.first().is_some_and(|w| lower.starts_with(w));
            let key = (words.len() - of_it, !begins, natural(&name));
            let row = Row {
                path: entry.path(),
                name: name.into(),
                place: place.clone().into(),
                depth: 0,
                folder: is_dir,
            };
            found.push((key, row));
        }
    }
    found.sort_by(|(a, x), (b, y)| a.cmp(b).then_with(|| x.path.cmp(&y.path)));
    found.truncate(MOST_FOUND);
    found.into_iter().map(|(_, row)| row).collect()
}
