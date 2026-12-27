//! Earlier saves of files. Each file has a folder of its own for them among what annie keeps
//! between runs, and the older they are, the fewer of them stay.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::file::{self, Encoding};
use crate::{flate, state};

/// What is longer isn't kept, and isn't anyone's writing.
const LARGEST: u64 = 4_000_000;
const MOST: usize = 200;

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    /// In milliseconds since 1970.
    pub at: u64,
    pub file: PathBuf,
    /// Of what it holds, to tell whether another is the same.
    mark: u32,
}

fn since(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// The folder for a file's versions.
fn place(path: &Path) -> Option<PathBuf> {
    // FNV-1a, which will be the same in every version of annie.
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in path.as_os_str().as_encoded_bytes() {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    }
    Some(
        state::folder()?
            .join("versions")
            .join(format!("{hash:016x}")),
    )
}

/// The versions that are kept of a file, the last one first.
pub fn of(path: &Path) -> Vec<Version> {
    place(path).map_or(Vec::new(), |place| within(&place))
}

fn within(place: &Path) -> Vec<Version> {
    let files = fs::read_dir(place).into_iter().flatten().flatten();
    let version = |entry: fs::DirEntry| {
        let name = entry.file_name();
        let (at, mark) = name.to_str()?.split_once('-')?;
        Some(Version {
            at: at.parse().ok()?,
            mark: u32::from_str_radix(mark, 16).ok()?,
            file: entry.path(),
        })
    };
    let mut versions: Vec<Version> = files.filter_map(version).collect();
    versions.sort_by_key(|v| std::cmp::Reverse(v.at));
    versions
}

pub fn read(version: &Path) -> Option<String> {
    let bytes = flate::inflate(&fs::read(version).ok()?, LARGEST as usize)?;
    Some(file::decode(&bytes)?.0)
}

/// Which of them go: of those that are close together, only the last stays, and how close
/// that is grows with their age.
fn thinned(versions: &[Version], now: u64) -> Vec<&Version> {
    let mut last = None;
    let mut kept = 0;
    let goes = |version: &&Version| {
        let part = match now.saturating_sub(version.at) / 1000 {
            0..HOUR => MINUTE,
            HOUR..DAY => 10 * MINUTE,
            DAY.. if now.saturating_sub(version.at) / 1000 < 30 * DAY => HOUR,
            _ => DAY,
        };
        let here = Some((part, version.at / 1000 / part));
        let same = last == here;
        last = here;
        kept += !same as usize;
        same || kept > MOST
    };
    versions.iter().filter(goes).collect()
}

fn keep(place: &Path, bytes: &[u8], at: u64) -> std::io::Result<()> {
    if bytes.is_empty() || bytes.len() as u64 > LARGEST {
        return Ok(());
    }
    let mark = flate::crc32(bytes);
    let versions = within(place);
    let newest = versions.first();
    if newest.is_some_and(|v| v.mark == mark) {
        return Ok(());
    }
    // A file that was put back can be older than what came after it.
    let at = at.max(newest.map_or(0, |v| v.at + 1));
    fs::create_dir_all(place)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // What only its owner may read stays so.
        fs::set_permissions(place, fs::Permissions::from_mode(0o700))?;
    }
    let to = place.join(format!("{at}-{mark:08x}"));
    file::write(&to, &flate::deflate(bytes)).map_err(std::io::Error::other)?;
    for version in thinned(&within(place), at) {
        let _ = fs::remove_file(&version.file);
    }
    Ok(())
}

/// Saves a file, and keeps what was in it and what is now if `keeping`. That it can't keep
/// them is no reason not to save.
pub fn save(
    path: &Path,
    text: &str,
    encoding: Encoding,
    keeping: bool,
) -> Result<Encoding, String> {
    let place = place(path).filter(|_| keeping);
    if let Some(place) = &place
        && let Ok(about) = fs::metadata(path)
        && about.len() <= LARGEST
        && let (Ok(old), Ok(time)) = (fs::read(path), about.modified())
    {
        let _ = keep(place, &old, since(time));
    }
    let encoding = file::save(path, text, encoding)?;
    if let Some(place) = &place
        && let Some(new) = file::encode(text, encoding)
    {
        let _ = keep(place, &new, since(SystemTime::now()));
    }
    Ok(encoding)
}

/// Versions go along with a file that gets another name or place.
pub fn moved(from: &Path, to: &Path) {
    if let (Some(from), Some(to)) = (place(from), place(to))
        && from.is_dir()
    {
        // What another file of that name left is still that file's past.
        let taken = fs::create_dir_all(&to).is_ok();
        for version in within(&from).into_iter().filter(|_| taken) {
            if let Some(name) = version.file.file_name() {
                let _ = fs::rename(&version.file, to.join(name));
            }
        }
        let _ = fs::remove_dir(&from);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_kept_and_grow_fewer() {
        let place = std::env::temp_dir().join(format!("annie-versions-{}", std::process::id()));
        let now = 1_000 * DAY * 1000;
        let ago = |seconds: u64| now - seconds * 1000;
        keep(&place, "é first".as_bytes(), ago(3 * DAY)).unwrap();
        keep(&place, "é first".as_bytes(), ago(2 * DAY)).unwrap();
        keep(&place, b"second", ago(MINUTE)).unwrap();
        // Older than the one before, as after a file was put back.
        keep(&place, b"third", ago(DAY)).unwrap();
        let texts: Vec<_> = within(&place).iter().map(|v| read(&v.file)).collect();
        let is = |text: &str| Some(text.to_owned());
        // The last two are of one minute.
        assert_eq!(texts, [is("third"), is("é first")]);
        fs::remove_dir_all(&place).unwrap();

        let version = |at| Version {
            at,
            file: PathBuf::new(),
            mark: 0,
        };
        let all: Vec<Version> = (0..400).map(|i| version(ago(i * 20))).collect();
        let goes = thinned(&all, now).len();
        assert!((400 - goes) > 60 && (400 - goes) < 80, "{goes}");
        let daily: Vec<Version> = (0..40).map(|i| version(ago(i * DAY))).collect();
        assert!(thinned(&daily, now).is_empty());
    }
}
