//! Copying with formatting, which GPUI's clipboard has no place for: what is pasted is a
//! page in a word processor or a mail, and its text elsewhere.

/// Puts a piece of a page on the system's clipboard. This may take a moment on Linux, and
/// is for the window's own thread on Windows; `owner` is the window's own name there.
#[cfg(unix)]
pub fn formatted(html: &str, _: &str, _: isize) -> Result<(), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let wayland: (&str, &[&str]) = ("wl-copy", &["--type", "text/html"]);
    let x11: (&str, &[&str]) = (
        "xclip",
        &["-selection", "clipboard", "-t", "text/html", "-i"],
    );
    let all = match std::env::var_os("WAYLAND_DISPLAY") {
        Some(_) => [wayland, x11],
        None => [x11, wayland],
    };
    for (program, options) in all {
        let mut command = Command::new(program);
        command.args(options).stdin(Stdio::piped());
        command.stdout(Stdio::null()).stderr(Stdio::null());
        let Ok(mut child) = command.spawn() else {
            continue;
        };
        let written = child
            .stdin
            .take()
            .map(|mut to| to.write_all(html.as_bytes()));
        let done = child.wait();
        if matches!(written, Some(Ok(()))) && done.is_ok_and(|d| d.success()) {
            return Ok(());
        }
    }
    Err("To copy with formatting, install wl-clipboard (or xclip on X11)".into())
}

#[cfg(windows)]
pub fn formatted(html: &str, text: &str, owner: isize) -> Result<(), String> {
    use std::ffi::c_void;
    type Handle = *mut c_void;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(owner: Handle) -> i32;
        fn EmptyClipboard() -> i32;
        fn CloseClipboard() -> i32;
        fn SetClipboardData(kind: u32, memory: Handle) -> Handle;
        fn RegisterClipboardFormatW(name: *const u16) -> u32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalAlloc(flags: u32, len: usize) -> Handle;
        fn GlobalLock(memory: Handle) -> *mut u8;
        fn GlobalUnlock(memory: Handle) -> i32;
        fn GlobalFree(memory: Handle) -> Handle;
    }

    /// Gives bytes to the clipboard, which must be open.
    unsafe fn put(kind: u32, bytes: &[u8]) -> bool {
        // SAFETY: there is room for all the bytes, and the memory is the clipboard's once
        // it takes it.
        unsafe {
            let memory = GlobalAlloc(2, bytes.len());
            let at = GlobalLock(memory);
            if at.is_null() {
                return false;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len());
            GlobalUnlock(memory);
            let taken = !SetClipboardData(kind, memory).is_null();
            if !taken {
                GlobalFree(memory);
            }
            taken
        }
    }

    let page = marked(html);
    let text: Vec<u8> = text
        .replace("\r\n", "\n")
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    let name: Vec<u16> = "HTML Format\0".encode_utf16().collect();
    // SAFETY: the clipboard is closed again after it was opened.
    let done = unsafe {
        let kind = RegisterClipboardFormatW(name.as_ptr());
        // Another program can have it open for a moment.
        let open = (0..10).any(|i| {
            if i > 0 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            OpenClipboard(owner as Handle) != 0
        });
        if !open {
            return Err("Another program is using the clipboard".into());
        }
        EmptyClipboard();
        let done = put(kind, &page) & put(13, &text);
        CloseClipboard();
        done
    };
    match done {
        true => Ok(()),
        false => Err("Windows didn't take it on the clipboard".into()),
    }
}

/// The text that annie itself put on the clipboard last, which needs no asking about.
static OWN: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn own(text: &str) {
    let mut own = OWN.lock().unwrap_or_else(|e| e.into_inner());
    text.clone_into(&mut own);
}

pub fn is_own(text: &str) -> bool {
    let own = OWN.lock().unwrap_or_else(|e| e.into_inner());
    !own.is_empty() && *own == text
}

/// What is on the clipboard as a page or a piece of one. Another program answers, so this can
/// take a while: not for the window's own thread.
#[cfg(unix)]
pub fn html() -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let ask = |program: &str, options: &[&str]| {
        let mut command = Command::new(program);
        command.args(options).stdin(Stdio::null());
        command.stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = command.spawn().ok()?;
        let mut from = child.stdout.take()?;
        let read = std::thread::spawn(move || {
            let mut data = Vec::new();
            let _ = from.read_to_end(&mut data);
            data
        });
        let begun = Instant::now();
        while !read.is_finished() && begun.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(2));
        }
        if !read.is_finished() {
            let _ = child.kill();
        }
        let done = child.wait().ok()?;
        let data = read.join().ok()?;
        done.success().then_some(data)
    };
    // Where GNOME has no other way, wl-paste takes the focus for a moment. Its clipboard is
    // there for X11 programs too.
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some() && !desktop.contains("GNOME");
    let data = if wayland {
        let kinds = ask("wl-paste", &["--list-types"])?;
        let kinds = String::from_utf8_lossy(&kinds);
        kinds.lines().find(|k| *k == "text/html")?;
        ask("wl-paste", &["--no-newline", "--type", "text/html"])?
    } else {
        ask(
            "xclip",
            &["-selection", "clipboard", "-o", "-t", "text/html"],
        )?
    };
    let (text, _) = match data.get(1) {
        // Some programs give it in UTF-16, without saying so.
        Some(0) => crate::file::decode(&[&b"\xFF\xFE"[..], &data].concat())?,
        _ => crate::file::decode(&data)?,
    };
    (!text.trim().is_empty()).then_some(text)
}

#[cfg(windows)]
pub fn html() -> Option<String> {
    use std::ffi::c_void;
    type Handle = *mut c_void;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(owner: Handle) -> i32;
        fn CloseClipboard() -> i32;
        fn GetClipboardData(kind: u32) -> Handle;
        fn RegisterClipboardFormatW(name: *const u16) -> u32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalLock(memory: Handle) -> *mut u8;
        fn GlobalUnlock(memory: Handle) -> i32;
        fn GlobalSize(memory: Handle) -> usize;
    }

    let name: Vec<u16> = "HTML Format\0".encode_utf16().collect();
    // SAFETY: the memory is the clipboard's, and is only read while that is open.
    let data = unsafe {
        let kind = RegisterClipboardFormatW(name.as_ptr());
        let open = (0..10).any(|i| {
            if i > 0 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            OpenClipboard(std::ptr::null_mut()) != 0
        });
        if !open {
            return None;
        }
        let memory = GetClipboardData(kind);
        let at = match memory.is_null() {
            true => std::ptr::null_mut(),
            false => GlobalLock(memory),
        };
        let data = match at.is_null() {
            true => None,
            false => Some(std::slice::from_raw_parts(at, GlobalSize(memory)).to_vec()),
        };
        if data.is_some() {
            GlobalUnlock(memory);
        }
        CloseClipboard();
        data
    };
    fragment(&data?)
}

/// The piece that was copied, out of all that Windows has with it.
#[cfg(any(windows, test))]
fn fragment(data: &[u8]) -> Option<String> {
    let head = String::from_utf8_lossy(data.get(..data.len().min(600))?).into_owned();
    let at = |name: &str| {
        let from = head.find(name)? + name.len();
        let digits = head[from..].split(['\r', '\n']).next()?;
        digits.trim().parse::<usize>().ok()
    };
    let piece = data.get(at("StartFragment:")?..at("EndFragment:")?)?;
    Some(String::from_utf8_lossy(piece).into_owned())
}

/// A page as Windows wants it on the clipboard: with where its parts are, in bytes.
#[cfg(any(windows, test))]
fn marked(html: &str) -> Vec<u8> {
    let head = |a: usize, b: usize, c: usize, d: usize| {
        format!(
            "Version:0.9\r\nStartHTML:{a:010}\r\nEndHTML:{b:010}\r\nStartFragment:{c:010}\r\n\
             EndFragment:{d:010}\r\n"
        )
    };
    let start = head(0, 0, 0, 0).len();
    let before = "<html><body>\r\n<!--StartFragment-->";
    let after = "<!--EndFragment-->\r\n</body></html>";
    let from = start + before.len();
    let to = from + html.len();
    let mut out = head(start, to + after.len(), from, to);
    out.extend([before, html, after]);
    out.push('\0');
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_parts_are_where_it_says() {
        let page = super::marked("<p>Größe</p>");
        let text = String::from_utf8(page.clone()).unwrap();
        let at = |name: &str| -> usize {
            let from = text.find(name).unwrap() + name.len() + 1;
            text[from..from + 10].parse().unwrap()
        };
        assert_eq!(
            &page[at("StartFragment")..at("EndFragment")],
            "<p>Größe</p>".as_bytes()
        );
        assert!(page[at("StartHTML")..].starts_with(b"<html>"));
        assert!(page[..at("EndHTML")].ends_with(b"</html>"));
        assert_eq!(super::fragment(&page).as_deref(), Some("<p>Größe</p>"));
    }
}
