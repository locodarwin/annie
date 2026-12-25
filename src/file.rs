//! Reading files and saving them.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// When a file was last written, and how long it is: whether it is still the one that was
/// read. None if there is no file.
pub type Stamp = Option<(SystemTime, u64)>;

pub fn stamp(path: &Path) -> Stamp {
    let about = fs::metadata(path).ok()?;
    Some((about.modified().ok()?, about.len()))
}

/// A file's text as it is, and whether it began with a byte order mark.
pub fn read(path: &Path) -> Result<(String, bool), String> {
    let name = path.display();
    let bytes = fs::read(path).map_err(|e| format!("{name} can't be read: {}", why(&e)))?;
    let mut text = String::from_utf8(bytes)
        .map_err(|_| format!("{name} isn't UTF-8 text, so annie would damage it"))?;
    let mark = text.starts_with('\u{FEFF}');
    if mark {
        text.drain(..3);
    }
    Ok((text, mark))
}

/// Writes the text beside the file, then puts it in the file's place, so that the file is
/// always either the old one or the new one, whole.
pub fn save(path: &Path, text: &str, mark: bool) -> Result<(), String> {
    write_beside(path, text.as_bytes(), mark)
        .map_err(|e| format!("{} can't be saved: {}", path.display(), why(&e)))
}

/// Writes a file that isn't text in the same way.
pub fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    write_beside(path, data, false)
        .map_err(|e| format!("{} can't be written: {}", path.display(), why(&e)))
}

fn write_beside(path: &Path, data: &[u8], mark: bool) -> io::Result<()> {
    // Through a link, the file it leads to is the one replaced.
    let path = &fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let beside: PathBuf = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let written = (|| {
        let mut file = File::options().write(true).create_new(true).open(&beside)?;
        if mark {
            file.write_all("\u{FEFF}".as_bytes())?;
        }
        file.write_all(data)?;
        if let Ok(old) = fs::metadata(path) {
            if old.permissions().readonly() {
                return Err(io::ErrorKind::ReadOnlyFilesystem.into());
            }
            file.set_permissions(old.permissions())?;
        }
        file.sync_all()?;
        drop(file);
        fs::rename(&beside, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&beside);
    }
    written
}

fn why(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound => "there is no such file or folder".into(),
        io::ErrorKind::PermissionDenied => "you aren't allowed to".into(),
        io::ErrorKind::IsADirectory => "it is a folder".into(),
        io::ErrorKind::StorageFull => "the disk is full".into(),
        io::ErrorKind::ReadOnlyFilesystem => "it is read-only".into(),
        _ => error.to_string(),
    }
}

/// The path in a link, where `%20` stands for a space.
pub fn from_link(link: &str) -> String {
    let mut bytes = Vec::with_capacity(link.len());
    let mut rest = link.as_bytes();
    while let [first, after @ ..] = rest {
        let hex = after.get(..2).and_then(|h| std::str::from_utf8(h).ok());
        let code = hex.and_then(|h| u8::from_str_radix(h, 16).ok());
        match (first, code) {
            (b'%', Some(code)) => {
                bytes.push(code);
                rest = &after[2..];
            }
            _ => {
                bytes.push(*first);
                rest = after;
            }
        }
    }
    String::from_utf8(bytes).unwrap_or(link.to_owned())
}

/// A path as it can stand in a link's brackets.
pub fn to_link(path: &str) -> String {
    let mut link = String::with_capacity(path.len());
    for c in path.chars() {
        match c {
            ' ' | '(' | ')' | '%' | '#' | '?' | '<' | '>' | '\\' => {
                link.push_str(&format!("%{:02X}", c as u32))
            }
            c => link.push(c),
        }
    }
    link
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_comes_back_byte_for_byte() {
        let dir = std::env::temp_dir().join(format!("annie-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a file.md");
        for bytes in [
            "\u{FEFF}# One\r\ntwo\n\n\tthree  \r\r\n".as_bytes(),
            b"",
            b"no last line",
            "\n\n\u{0}é\n".as_bytes(),
        ] {
            fs::write(&path, bytes).unwrap();
            let (text, mark) = read(&path).unwrap();
            save(&path, crate::buffer::Buffer::new(text).text(), mark).unwrap();
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        fs::write(&path, b"caf\xe9").unwrap();
        assert!(read(&path).unwrap_err().contains("a file.md"));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
