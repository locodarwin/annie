//! Makes annie the program that opens markdown files, for this user only.

/// How it went: what to tell, and a page of the system's settings where the user has to
/// say yes, if they do.
pub struct Done {
    pub said: String,
    pub page: Option<&'static str>,
}

#[cfg(not(windows))]
pub fn register() -> Result<Done, String> {
    use std::path::PathBuf;

    use crate::file;

    const KINDS: [&str; 2] = ["text/markdown", "text/x-markdown"];
    let named = |name: &str, or: &str| {
        let given = std::env::var_os(name).map(PathBuf::from);
        let given = given.filter(|p| p.is_absolute());
        given.or_else(|| Some(std::env::home_dir()?.join(or)))
    };
    let homeless = say!("There is no home folder to put it in");
    let data = named("XDG_DATA_HOME", ".local/share").ok_or(homeless)?;
    let config = named("XDG_CONFIG_HOME", ".config").ok_or(homeless)?;
    let failed = |e| say!("annie can't be registered: {error}", error = e);
    let put = |path: PathBuf, text: &str| {
        let folder = path.parent().map_or(Ok(()), std::fs::create_dir_all);
        folder.map_err(failed)?;
        file::write(&path, text.as_bytes())
    };

    // An AppImage runs from a place that is gone when it ends.
    let program = std::env::var_os("APPIMAGE").map(PathBuf::from);
    let program = match program {
        Some(program) => program,
        None => std::env::current_exe().map_err(failed)?,
    };
    let entry = include_str!("../assets/annie.desktop");
    let entry = entry.replace(
        "Exec=annie",
        &format!("Exec={}", quoted(&program.to_string_lossy())),
    );
    let applications = data.join("applications");
    put(applications.join("annie.desktop"), &entry)?;
    let icon = data.join("icons/hicolor/scalable/apps/annie.svg");
    put(icon, include_str!("../assets/annie.svg"))?;
    // Many desktops look for programs in a list that this makes. Without it they find
    // annie all the same, some only after the next start.
    let _ = std::process::Command::new("update-desktop-database")
        .arg(&applications)
        .output();

    let list = config.join("mimeapps.list");
    let mut text = match std::fs::read_to_string(&list) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(failed(e)),
    };
    for kind in KINDS {
        text = with_default(&text, kind, "annie.desktop");
    }
    // It may be a link to where the user keeps such files.
    put(std::fs::canonicalize(&list).unwrap_or(list), &text)?;
    Ok(Done {
        said: say!("Markdown files open with annie now").into(),
        page: None,
    })
}

/// A path as `Exec=` takes it.
#[cfg(not(windows))]
fn quoted(path: &str) -> String {
    let mut out = String::from('"');
    for c in path.chars() {
        match c {
            // Once for the quotes, and once for the file.
            '"' | '`' | '$' => out.extend(['\\', '\\', c]),
            '\\' => out += "\\\\\\\\",
            '%' => out += "%%",
            c => out.push(c),
        }
    }
    out + "\""
}

/// A `mimeapps.list` in which a kind of file opens with this program.
#[cfg(not(windows))]
fn with_default(text: &str, kind: &str, program: &str) -> String {
    const HEAD: &str = "[Default Applications]";
    let mut out: Vec<String> = Vec::new();
    let (mut inside, mut at) = (false, None);
    for line in text.lines() {
        let said = line.trim();
        if said.starts_with('[') {
            inside = said == HEAD;
        }
        if inside && said.split('=').next().is_some_and(|k| k.trim() == kind) {
            continue;
        }
        out.push(line.to_owned());
        if inside && !said.is_empty() {
            at = Some(out.len());
        }
    }
    let new = format!("{kind}={program}");
    match at {
        Some(at) => out.insert(at, new),
        None => {
            if !out.is_empty() {
                out.push(String::new());
            }
            out.extend([HEAD.to_owned(), new]);
        }
    }
    out.join("\n") + "\n"
}

#[cfg(windows)]
pub fn register() -> Result<Done, String> {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    const USER: isize = 0x8000_0001_u32 as i32 as isize;
    const TEXT: u32 = 1;
    const TEXT_ONLY: u32 = 2;
    const KINDS_CHANGED: i32 = 0x0800_0000;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegSetKeyValueW(
            root: isize,
            key: *const u16,
            name: *const u16,
            kind: u32,
            data: *const c_void,
            size: u32,
        ) -> u32;
        fn RegGetValueW(
            root: isize,
            key: *const u16,
            name: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> u32;
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHChangeNotify(event: i32, flags: u32, one: *const c_void, two: *const c_void);
    }

    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let set = |key: &str, name: &str, value: &str| {
        let (key, name, value) = (wide(key), wide(name), wide(value));
        // SAFETY: the texts end in a zero and outlive the call, and the size is the value's.
        let code = unsafe {
            RegSetKeyValueW(
                USER,
                key.as_ptr(),
                name.as_ptr(),
                TEXT,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            )
        };
        match code {
            0 => Ok(()),
            code => {
                let error = std::io::Error::from_raw_os_error(code as i32);
                Err(say!("annie can't be registered: {error}", error))
            }
        }
    };
    let get = |key: &str, name: &str| {
        let (key, name) = (wide(key), wide(name));
        let mut value = [0u16; 260];
        let mut size = size_of_val(&value) as u32;
        // SAFETY: the texts end in a zero, and the value has room for the size given.
        let code = unsafe {
            RegGetValueW(
                USER,
                key.as_ptr(),
                name.as_ptr(),
                TEXT_ONLY,
                null_mut(),
                value.as_mut_ptr().cast(),
                &mut size,
            )
        };
        let end = value.iter().position(|c| *c == 0).unwrap_or(0);
        (code == 0).then(|| String::from_utf16_lossy(&value[..end]))
    };

    let program = std::env::current_exe().map_err(|e| say!("annie can't find itself: {e}", e))?;
    let program = program.to_string_lossy();
    let open = format!("\"{program}\" \"%1\"");
    let icon = format!("\"{program}\",0");
    const CLASS: &str = r"Software\Classes\annie.md";
    const ABLE: &str = r"Software\annie\Capabilities";
    set(CLASS, "", say!("Markdown document"))?;
    set(&format!(r"{CLASS}\DefaultIcon"), "", &icon)?;
    set(&format!(r"{CLASS}\shell\open\command"), "", &open)?;
    set(ABLE, "ApplicationName", "annie")?;
    set(
        ABLE,
        "ApplicationDescription",
        say!("Read and write markdown"),
    )?;
    for ending in [".md", ".markdown"] {
        set(&format!(r"{ABLE}\FileAssociations"), ending, "annie.md")?;
        let kind = format!(r"Software\Classes\{ending}");
        set(&format!(r"{kind}\OpenWithProgids"), "annie.md", "")?;
        set(&kind, "", "annie.md")?;
    }
    set(r"Software\RegisteredApplications", "annie", ABLE)?;
    // SAFETY: this event takes nothing.
    unsafe { SHChangeNotify(KINDS_CHANGED, 0, null(), null()) };

    // What the user once chose there counts for more, and only they can change it.
    let chosen = get(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.md\UserChoice",
        "ProgId",
    );
    Ok(match chosen {
        Some(other) if other != "annie.md" => Done {
            said: say!("Windows lets only you decide this: choose annie for .md there").into(),
            page: Some("ms-settings:defaultapps?registeredAppUser=annie"),
        },
        _ => Done {
            said: say!("Markdown files open with annie now").into(),
            page: None,
        },
    })
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn other_programs_stay() {
        let text = "[Added Associations]\ntext/markdown=x.desktop;\n\n[Default Applications]\n\
                    text/html=b.desktop\ntext/markdown=x.desktop\n\n[Other]\na=b\n";
        let new = "[Added Associations]\ntext/markdown=x.desktop;\n\n[Default Applications]\n\
                   text/html=b.desktop\ntext/markdown=annie.desktop\n\n[Other]\na=b\n";
        assert_eq!(with_default(text, "text/markdown", "annie.desktop"), new);
        let new = with_default("", "text/markdown", "annie.desktop");
        assert_eq!(new, "[Default Applications]\ntext/markdown=annie.desktop\n");
        assert_eq!(quoted("/a b/50%$"), "\"/a b/50%%\\\\$\"");
    }
}
use crate::lang::say;
