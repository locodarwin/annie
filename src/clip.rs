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
    }
}
