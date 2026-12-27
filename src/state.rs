//! What annie keeps between runs, in a folder of its own: the session, the recent files,
//! and work that wasn't saved yet.

use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

use crate::file;

/// `~/.local/state/annie`, or `%LOCALAPPDATA%\annie`.
pub fn folder() -> Option<PathBuf> {
    let named = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let folder = match cfg!(windows) {
        true => named("LOCALAPPDATA"),
        false => {
            named("XDG_STATE_HOME").or_else(|| Some(std::env::home_dir()?.join(".local/state")))
        }
    };
    Some(folder?.join("annie"))
}

fn read(name: &str) -> String {
    let path = folder().map(|f| f.join(name));
    path.and_then(|p| fs::read_to_string(p).ok())
        .unwrap_or_default()
}

/// There is nothing better to do about it than to forget, so it says nothing if it can't.
fn write(name: &str, text: &str) {
    if let Some(folder) = folder()
        && fs::create_dir_all(&folder).is_ok()
    {
        let _ = file::write(&folder.join(name), text.as_bytes());
    }
}

/// The files opened lately, the last of them first.
pub fn recent() -> Vec<PathBuf> {
    read("recent").lines().map(PathBuf::from).collect()
}

pub fn opened(path: &Path) {
    put_first(path, recent(), "recent");
}

/// The folders that the Files panel was opened with lately.
pub fn recent_folders() -> Vec<PathBuf> {
    read("folders").lines().map(PathBuf::from).collect()
}

pub fn opened_folder(path: &Path) {
    put_first(path, recent_folders(), "folders");
}

fn put_first(path: &Path, mut paths: Vec<PathBuf>, name: &str) {
    paths.retain(|p| p != path);
    paths.insert(0, path.to_owned());
    paths.truncate(60);
    let lines: Vec<String> = paths.iter().filter_map(|p| line(p)).collect();
    write(name, &lines.join("\n"));
}

/// How much larger than usual the page is.
pub fn zoom() -> f32 {
    let zoom = read("zoom").trim().parse().unwrap_or(1.);
    if (0.5..=4.).contains(&zoom) { zoom } else { 1. }
}

pub fn keep_zoom(zoom: f32) {
    write("zoom", &format!("{zoom}\n"));
}

/// The marked lines of every file that has some.
pub fn bookmarks() -> Vec<(PathBuf, Vec<usize>)> {
    let text = read("bookmarks");
    let line = |line: &str| {
        let (lines, path) = line.split_once(' ')?;
        let lines: Vec<usize> = lines.split(',').flat_map(str::parse).collect();
        (!lines.is_empty()).then(|| (PathBuf::from(path), lines))
    };
    text.lines().filter_map(line).collect()
}

pub fn bookmarks_in(path: &Path) -> Vec<usize> {
    let mut all = bookmarks().into_iter();
    let mut lines = all.find(|(p, _)| p == path).map_or(Vec::new(), |(_, l)| l);
    lines.sort();
    lines.dedup();
    lines
}

pub fn keep_bookmarks(path: &Path, lines: &[usize]) {
    let mut all = bookmarks();
    let before = all.iter().position(|(p, _)| p == path);
    if before.is_none() && lines.is_empty() || before.is_some_and(|at| all[at].1 == lines) {
        return;
    }
    all.retain(|(p, _)| p != path);
    all.insert(0, (path.to_owned(), lines.to_vec()));
    let mut out = String::new();
    for (path, lines) in all.iter().filter(|(_, l)| !l.is_empty()) {
        if let Some(path) = line(path) {
            let lines: Vec<String> = lines.iter().map(usize::to_string).collect();
            let _ = writeln!(out, "{} {path}", lines.join(","));
        }
    }
    write("bookmarks", &out);
}

/// A path that can be a line of a file.
fn line(path: &Path) -> Option<String> {
    let path = path.to_str()?;
    (!path.contains(['\n', '\r'])).then(|| path.to_owned())
}

// ---- the session

/// One tab: its file, and what was seen of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub path: PathBuf,
    pub mode: String,
    pub pinned: bool,
    pub anchor: usize,
    pub head: usize,
    pub top: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Layout {
    Pane {
        active: usize,
        tabs: Vec<Tab>,
    },
    /// Side by side if `across`, each with its share of the room.
    Split {
        across: bool,
        parts: Vec<(f32, Layout)>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    /// Its left, top, width and height.
    pub bounds: [f32; 4],
    pub maximized: bool,
    /// The Files panel's folder, how wide it is, and whether it shows.
    pub files: Option<(PathBuf, f32, bool)>,
    /// How wide the Headings panel is, and whether it shows.
    pub headings: (f32, bool),
    pub focused: usize,
    pub layout: Layout,
}

pub fn session() -> Vec<Window> {
    parse(&read("session"))
}

pub fn keep_session(windows: &[Window]) {
    write("session", &print(windows));
}

fn print(windows: &[Window]) -> String {
    let mut out = String::new();
    for w in windows {
        let [x, y, wide, high] = w.bounds;
        let (max, focused) = (w.maximized as u8, w.focused);
        let _ = writeln!(out, "window {x} {y} {wide} {high} {max} {focused}");
        if let Some((folder, width, shown)) = &w.files
            && let Some(folder) = line(folder)
        {
            let _ = writeln!(out, "files {width} {} {folder}", *shown as u8);
        }
        let (width, shown) = w.headings;
        let _ = writeln!(out, "headings {width} {}", shown as u8);
        print_layout(&w.layout, &mut out);
    }
    out
}

fn print_layout(layout: &Layout, out: &mut String) {
    match layout {
        Layout::Pane { active, tabs } => {
            let tabs = tabs.iter().filter_map(|t| Some((t, line(&t.path)?)));
            let tabs: Vec<_> = tabs.collect();
            let _ = writeln!(out, "pane {active} {}", tabs.len());
            for (t, path) in tabs {
                let (mode, pin) = (&t.mode, t.pinned as u8);
                let _ = writeln!(
                    out,
                    "tab {mode} {pin} {} {} {} {path}",
                    t.anchor, t.head, t.top
                );
            }
        }
        Layout::Split { across, parts } => {
            let _ = write!(out, "split {}", *across as u8);
            for (share, _) in parts {
                let _ = write!(out, " {share}");
            }
            out.push('\n');
            parts.iter().for_each(|(_, part)| print_layout(part, out));
        }
    }
}

/// Reads as much as makes sense.
fn parse(text: &str) -> Vec<Window> {
    let mut lines = text.lines().peekable();
    let mut windows = Vec::new();
    while let Some(line) = lines.next() {
        let Some(rest) = line.strip_prefix("window ") else {
            continue;
        };
        let n: Vec<f32> = rest.split(' ').flat_map(str::parse).collect();
        let [x, y, wide, high, max, focused] = n[..] else {
            continue;
        };
        let files = lines.peek().and_then(|l| l.strip_prefix("files "));
        let files = files.and_then(|l| {
            let mut parts = l.splitn(3, ' ');
            let (width, shown) = (parts.next()?.parse().ok()?, parts.next()? == "1");
            Some((PathBuf::from(parts.next()?), width, shown))
        });
        if files.is_some() {
            lines.next();
        }
        let headings = lines.peek().and_then(|l| l.strip_prefix("headings "));
        let headings = headings.and_then(|l| {
            let (width, shown) = l.split_once(' ')?;
            Some((width.parse().ok()?, shown == "1"))
        });
        if headings.is_some() {
            lines.next();
        }
        if let Some(layout) = parse_layout(&mut lines, 0) {
            windows.push(Window {
                bounds: [x, y, wide, high],
                maximized: max == 1.,
                files,
                headings: headings.unwrap_or((220., false)),
                focused: focused as usize,
                layout,
            });
        }
    }
    windows
}

fn parse_layout<'a>(lines: &mut impl Iterator<Item = &'a str>, depth: usize) -> Option<Layout> {
    let line = lines.next()?;
    if let Some(rest) = line.strip_prefix("pane ") {
        let (active, count) = rest.split_once(' ')?;
        let (active, count) = (active.parse().ok()?, count.parse::<usize>().ok()?);
        let tab = |line: &str| {
            let mut parts = line.strip_prefix("tab ")?.splitn(6, ' ');
            Some(Tab {
                mode: parts.next()?.into(),
                pinned: parts.next()? == "1",
                anchor: parts.next()?.parse().ok()?,
                head: parts.next()?.parse().ok()?,
                top: parts.next()?.parse().ok()?,
                path: parts.next()?.into(),
            })
        };
        let tabs = lines.take(count).filter_map(tab).collect();
        return Some(Layout::Pane { active, tabs });
    }
    let (across, shares) = line.strip_prefix("split ")?.split_once(' ')?;
    let shares: Vec<f32> = shares.split(' ').flat_map(str::parse).collect();
    if depth > 20 || shares.is_empty() || shares.iter().any(|s| !(*s > 0. && s.is_finite())) {
        return None;
    }
    let mut parts = Vec::new();
    for share in shares {
        parts.push((share, parse_layout(lines, depth + 1)?));
    }
    let across = across == "1";
    Some(Layout::Split { across, parts })
}

// ---- work that wasn't saved

/// Where a document's unsaved text goes while it has some.
pub fn recovery_file() -> Option<PathBuf> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let since = since.unwrap_or_default().as_millis();
    let number = COUNT.fetch_add(1, Ordering::Relaxed);
    Some(folder()?.join("recovery").join(format!("{since}-{number}")))
}

pub fn keep_recovery(at: &Path, path: Option<&Path>, text: &str) {
    let path = path.and_then(line).unwrap_or_default();
    let folder = at.parent().unwrap_or(at);
    if fs::create_dir_all(folder).is_ok() {
        let _ = file::write(at, format!("{path}\n{text}").as_bytes());
    }
}

/// What an annie that ended all at once left: the file, whose text it is, and the text.
pub fn recovered() -> Vec<(PathBuf, Option<PathBuf>, String)> {
    let folder = folder().map(|f| f.join("recovery"));
    let files = folder.and_then(|f| fs::read_dir(f).ok());
    let mut files: Vec<PathBuf> = files
        .into_iter()
        .flatten()
        .flatten()
        .map(|f| f.path())
        .collect();
    files.sort();
    files.retain(|f| f.extension().is_none());
    let read = |at: PathBuf| {
        let all = fs::read_to_string(&at).ok()?;
        let (path, text) = all.split_once('\n')?;
        let path = Some(path).filter(|p| !p.is_empty()).map(PathBuf::from);
        Some((at, path, text.to_owned()))
    };
    files.into_iter().filter_map(read).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_comes_back() {
        let tab = |path: &str, pinned| Tab {
            path: path.into(),
            mode: "live".into(),
            pinned,
            anchor: 3,
            head: 40,
            top: 12.5,
        };
        let pane = |tabs| Layout::Pane { active: 1, tabs };
        let inner = Layout::Split {
            across: false,
            parts: vec![(1., pane(vec![])), (2.5, pane(vec![tab("/c", false)]))],
        };
        let first = pane(vec![tab("/a b/c d.md", true), tab("/é", false)]);
        let windows = vec![
            Window {
                bounds: [1., 2., 800., 600.5],
                maximized: true,
                files: Some(("/a b".into(), 240., true)),
                headings: (200., true),
                focused: 2,
                layout: Layout::Split {
                    across: true,
                    parts: vec![(0.5, first), (0.5, inner)],
                },
            },
            Window {
                bounds: [0.; 4],
                maximized: false,
                files: None,
                headings: (200., true),
                focused: 0,
                layout: pane(vec![]),
            },
        ];
        assert_eq!(parse(&print(&windows)), windows);
        assert_eq!(parse("window 1 2\nsplit 1 0 nan\npane"), vec![]);
    }
}
