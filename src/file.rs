//! Reading files and saving them.

use crate::lang::say;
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

/// How a file writes its letters. What is saved is written as it was.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Encoding {
    #[default]
    Utf8,
    /// With a byte order mark, as the two after it have.
    Utf8Mark,
    Utf16Little,
    Utf16Big,
    /// Windows' own for western languages, of which Latin-1 is a part.
    Windows1252,
}

impl Encoding {
    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf8 | Encoding::Utf8Mark => "UTF-8",
            Encoding::Utf16Little => "UTF-16",
            Encoding::Utf16Big => "UTF-16 BE",
            Encoding::Windows1252 => "Windows-1252",
        }
    }
}

/// The text in some bytes, and how it is written. None if they aren't text, or if it couldn't
/// be written back as it was.
pub fn decode(bytes: &[u8]) -> Option<(String, Encoding)> {
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let (pairs, odd) = rest.as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|p| unit(*p)).collect();
        String::from_utf16(&units).ok().filter(|_| odd.is_empty())
    };
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        let text = std::str::from_utf8(rest).ok()?;
        return Some((text.to_owned(), Encoding::Utf8Mark));
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFF\xFE") {
        return Some((wide(rest, u16::from_le_bytes)?, Encoding::Utf16Little));
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFE\xFF") {
        return Some((wide(rest, u16::from_be_bytes)?, Encoding::Utf16Big));
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Some((text.to_owned(), Encoding::Utf8));
    }
    // Text has no such bytes, and nearly everything else does.
    let odd = |b: &u8| *b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C | 0x1B);
    let text = || bytes.iter().map(|b| from_1252(*b)).collect();
    (!bytes.iter().any(odd)).then(|| (text(), Encoding::Windows1252))
}

/// None if a letter isn't one that the encoding has.
pub fn encode(text: &str, encoding: Encoding) -> Option<Vec<u8>> {
    let wide = |mark: [u8; 2], bytes: fn(u16) -> [u8; 2]| {
        let mut out = mark.to_vec();
        out.extend(text.encode_utf16().flat_map(bytes));
        out
    };
    Some(match encoding {
        Encoding::Utf8 => text.as_bytes().to_vec(),
        Encoding::Utf8Mark => [b"\xEF\xBB\xBF", text.as_bytes()].concat(),
        Encoding::Utf16Little => wide([0xFF, 0xFE], u16::to_le_bytes),
        Encoding::Utf16Big => wide([0xFE, 0xFF], u16::to_be_bytes),
        Encoding::Windows1252 => {
            let byte = |c: char| match u8::try_from(c) {
                Ok(byte) if from_1252(byte) == c => Some(byte),
                _ => (0x80..=0x9F).find(|b| from_1252(*b) == c),
            };
            return text.chars().map(byte).collect();
        }
    })
}

/// A file's text as it is, and how it is written.
pub fn read(path: &Path) -> Result<(String, Encoding), String> {
    let name = path.display();
    let bytes =
        fs::read(path).map_err(|e| say!("{name} can't be read: {why}", name, why = why(&e)))?;
    decode(&bytes).ok_or_else(|| say!("{name} isn't text, so annie would damage it", name))
}

/// Writes the text beside the file, then puts it in the file's place, so that the file is
/// always either the old one or the new one, whole. Says how it was written: as UTF-8 if the
/// text now has letters that the encoding it had has not.
pub fn save(path: &Path, text: &str, encoding: Encoding) -> Result<Encoding, String> {
    let (data, encoding) = match encode(text, encoding) {
        Some(data) => (data, encoding),
        None => (text.as_bytes().to_vec(), Encoding::Utf8),
    };
    write_beside(path, &data).map_err(|e| {
        say!(
            "{path} can't be saved: {why}",
            path = path.display(),
            why = why(&e)
        )
    })?;
    Ok(encoding)
}

/// Writes a file that isn't text in the same way.
pub fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    write_beside(path, data).map_err(|e| {
        say!(
            "{path} can't be written: {why}",
            path = path.display(),
            why = why(&e)
        )
    })
}

fn write_beside(path: &Path, data: &[u8]) -> io::Result<()> {
    // Through a link, the file it leads to is the one replaced.
    let path = &fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let beside: PathBuf = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let written = (|| {
        let mut file = File::options().write(true).create_new(true).open(&beside)?;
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
        io::ErrorKind::NotFound => say!("there is no such file or folder").into(),
        io::ErrorKind::PermissionDenied => say!("you aren't allowed to").into(),
        io::ErrorKind::IsADirectory => say!("it is a folder").into(),
        io::ErrorKind::StorageFull => say!("the disk is full").into(),
        io::ErrorKind::ReadOnlyFilesystem => say!("it is read-only").into(),
        _ => error.to_string(),
    }
}

/// A letter as Windows has long written it in one byte. The few bytes that it has no letter
/// for stand for themselves.
pub fn from_1252(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž',
        '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}',
        'ž', 'Ÿ',
    ];
    match byte {
        0x80..=0x9F => HIGH[byte as usize - 0x80],
        _ => byte as char,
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
            b"\xFF\xFEa\0\r\0\n\0\xE9\0\x3D\xD8\x00\xDE",
            b"\xFE\xFF\0a\0\n",
            b"caf\xE9 \x80 \x81 \x93x\x94\r\n",
        ] {
            fs::write(&path, bytes).unwrap();
            let (text, encoding) = read(&path).unwrap();
            save(&path, crate::buffer::Buffer::new(text).text(), encoding).unwrap();
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        assert_eq!(decode(b"caf\xE9 \x80").unwrap().0, "café €");
        let went = save(&path, "漢", Encoding::Windows1252).unwrap();
        assert_eq!(
            (went, fs::read(&path).unwrap()),
            (Encoding::Utf8, "漢".into())
        );
        fs::write(&path, b"\x89PNG\r\n\x1a\n\0\0").unwrap();
        assert!(read(&path).unwrap_err().contains("a file.md"));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
