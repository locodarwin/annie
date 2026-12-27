//! What the standard library leaves to each system: the trash, the local time, and a word
//! from one annie to another.

use crate::lang::say;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Time {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/// Paths sent by other annies, for the window's thread to wait for.
#[derive(Clone, Default)]
pub struct Mailbox(Arc<Mutex<(VecDeque<Vec<PathBuf>>, Option<Waker>)>>);

impl Mailbox {
    fn put(&self, message: &[u8]) {
        let paths = message.split(|b| *b == 0).filter(|p| !p.is_empty());
        let paths = paths.map(|p| PathBuf::from(String::from_utf8_lossy(p).into_owned()));
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        inner.0.push_back(paths.collect());
        if let Some(waker) = inner.1.take() {
            waker.wake();
        }
    }

    pub async fn next(&self) -> Vec<PathBuf> {
        std::future::poll_fn(|cx| {
            let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
            match inner.0.pop_front() {
                Some(paths) => Poll::Ready(paths),
                None => {
                    inner.1 = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        })
        .await
    }
}

/// Does work on a thread of its own, for what may wait long.
pub fn aside<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> impl Future<Output = T> {
    let place = Arc::new(Mutex::new((None, None::<Waker>)));
    let theirs = place.clone();
    std::thread::spawn(move || {
        let done = work();
        let mut place = theirs.lock().unwrap_or_else(|e| e.into_inner());
        place.0 = Some(done);
        if let Some(waker) = place.1.take() {
            waker.wake();
        }
    });
    std::future::poll_fn(move |cx| {
        let mut place = place.lock().unwrap_or_else(|e| e.into_inner());
        match place.0.take() {
            Some(done) => Poll::Ready(done),
            None => {
                place.1 = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    })
}

/// Hands the paths to an annie that already runs. False if there is none.
pub fn send(paths: &[PathBuf]) -> bool {
    let message: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    system::send(message.join("\0").as_bytes())
}

/// Takes what others send from now on.
pub fn listen() -> Mailbox {
    let mailbox = Mailbox::default();
    let to = mailbox.clone();
    std::thread::spawn(move || system::listen(|message| to.put(message)));
    mailbox
}

pub fn now() -> Time {
    system::now()
}

/// A moment by the clock here, from its seconds since 1970.
pub fn local(seconds: u64) -> Time {
    system::local(seconds as i64)
}

/// The languages that the system is to be in, the most wanted first.
pub fn languages() -> Vec<String> {
    system::languages()
}

/// The country that the system is set to, in two letters, or nothing.
pub fn region() -> String {
    let name = system::locale();
    let name = name.split(['.', '@']).next().unwrap_or("");
    let region = name.rsplit_once(['_', '-']).map_or("", |(_, r)| r);
    region.to_uppercase()
}

/// The disks there are, apart from the one with the system where that has no name.
pub fn drives() -> Vec<PathBuf> {
    system::drives()
}

pub fn trash(path: &Path) -> Result<(), String> {
    system::trash(path).map_err(|e| {
        say!(
            "{path} can't go to the trash: {e}",
            path = path.display(),
            e
        )
    })
}

#[cfg(unix)]
mod system {
    use super::*;
    use std::ffi::{c_char, c_int, c_long};
    use std::fs;
    use std::io::{self, Read, Write};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::time::Duration;

    pub fn locale() -> String {
        let named = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
        let all = ["LC_ALL", "LC_PAPER", "LANG"].into_iter().find_map(named);
        all.unwrap_or_default()
    }

    pub fn drives() -> Vec<PathBuf> {
        // Only the list of them: asking a share that is gone could take forever.
        let mounts = fs::read_to_string("/proc/self/mounts").unwrap_or_default();
        let places = mounts.lines().filter_map(|l| l.split(' ').nth(1));
        let places = places.filter(|p| {
            let from = ["/mnt/", "/media/", "/run/media/"];
            from.iter().any(|f| p.starts_with(f))
        });
        let mut out: Vec<_> = places
            .map(|p| PathBuf::from(p.replace("\\040", " ")))
            .collect();
        out.sort();
        out.dedup();
        out.truncate(12);
        out
    }

    pub fn languages() -> Vec<String> {
        let named = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
        let all = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .find_map(named);
        let own = all.unwrap_or_default();
        // The list counts only where there is a language at all.
        let list = named("LANGUAGE").filter(|_| !matches!(&*own, "" | "C" | "POSIX"));
        let list = list.unwrap_or_default();
        list.split(':').chain([&*own]).map(str::to_owned).collect()
    }

    fn socket() -> Option<PathBuf> {
        let run = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty());
        let folder = run.map(PathBuf::from).or_else(crate::state::folder)?;
        Some(folder.join("annie.sock"))
    }

    pub fn send(message: &[u8]) -> bool {
        let stream = socket().and_then(|path| UnixStream::connect(path).ok());
        stream.is_some_and(|mut stream| stream.write_all(message).is_ok())
    }

    pub fn listen(put: impl Fn(&[u8])) {
        let Some(path) = socket() else { return };
        // Nobody answered at it, so it is what a crash left.
        let _ = fs::remove_file(&path);
        let Ok(listener) = UnixListener::bind(&path) else {
            return;
        };
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut message = Vec::new();
            if stream.read_to_end(&mut message).is_ok() {
                put(&message);
            }
        }
    }

    #[repr(C)]
    struct Tm {
        sec: c_int,
        min: c_int,
        hour: c_int,
        mday: c_int,
        mon: c_int,
        year: c_int,
        wday: c_int,
        yday: c_int,
        isdst: c_int,
        gmtoff: c_long,
        zone: *const c_char,
    }

    unsafe extern "C" {
        fn time(to: *mut i64) -> i64;
        fn localtime_r(time: *const i64, to: *mut Tm) -> *mut Tm;
    }

    pub fn now() -> Time {
        // SAFETY: with nothing to write to, it only gives the time.
        local(unsafe { time(std::ptr::null_mut()) })
    }

    pub fn local(seconds: i64) -> Time {
        // SAFETY: it only writes to what it is given, which is as the C library has it on
        // 64-bit Linux, the only one annie is built for. Zeros are fine for all of it.
        let tm = unsafe {
            let mut tm: Tm = std::mem::zeroed();
            localtime_r(&seconds, &mut tm);
            tm
        };
        Time {
            year: tm.year + 1900,
            month: tm.mon as u32 + 1,
            day: tm.mday as u32,
            hour: tm.hour as u32,
            minute: tm.min as u32,
            second: tm.sec as u32,
        }
    }

    /// As the desktops agreed on: https://specifications.freedesktop.org/trash-spec
    pub fn trash(path: &Path) -> io::Result<()> {
        let from = fs::symlink_metadata(path)?;
        let home = std::env::home_dir().ok_or(io::ErrorKind::NotFound)?;
        let data = std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty());
        let data = data.map_or_else(|| home.join(".local/share"), PathBuf::from);
        let make = |folder: &Path| {
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true).mode(0o700).create(folder)
        };
        make(&data)?;
        let mut trash = data.join("Trash");
        let mut inside = path.to_owned();
        if fs::metadata(&data)?.dev() != from.dev() {
            // On another disk it goes to that disk's own trash.
            let same = |p: &&Path| fs::metadata(p).is_ok_and(|m| m.dev() == from.dev());
            let folder = path.parent().unwrap_or(path);
            let top = folder.ancestors().take_while(same).last();
            let top = top.ok_or(io::ErrorKind::NotFound)?;
            trash = top.join(format!(".Trash-{}", fs::metadata(&home)?.uid()));
            inside = path.strip_prefix(top).unwrap_or(path).to_owned();
        }
        make(&trash.join("files"))?;
        make(&trash.join("info"))?;

        let mut place = String::new();
        for byte in inside.as_os_str().as_encoded_bytes() {
            match byte {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'.' | b'-' | b'_' | b'~' => {
                    place.push(*byte as char)
                }
                _ => place.push_str(&format!("%{byte:02X}")),
            }
        }
        let t = now();
        let (y, mo, d, h, mi, s) = (t.year, t.month, t.day, t.hour, t.minute, t.second);
        let info = format!(
            "[Trash Info]\nPath={place}\nDeletionDate={y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}\n"
        );
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        for number in 1.. {
            let name = match number {
                1 => name.to_string(),
                _ => format!("{name}.{number}"),
            };
            // Making the note first is what claims the name.
            let note = trash.join("info").join(format!("{name}.trashinfo"));
            let made = fs::File::options().write(true).create_new(true).open(&note);
            let mut file = match made {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                made => made?,
            };
            let to = trash.join("files").join(&name);
            if to.exists() {
                fs::remove_file(&note)?;
                continue;
            }
            let moved = file
                .write_all(info.as_bytes())
                .and_then(|()| fs::rename(path, &to));
            if moved.is_err() {
                let _ = fs::remove_file(&note);
            }
            return moved;
        }
        unreachable!()
    }
}

#[cfg(windows)]
mod system {
    use super::*;
    use std::ffi::c_void;
    use std::fs::File;
    use std::io::{self, Read, Write};
    use std::mem::ManuallyDrop;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;
    use std::ptr::{null, null_mut};

    type Handle = *mut c_void;

    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        weekday: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }

    /// `SHFILEOPSTRUCTW`, as it is on 64-bit Windows.
    #[repr(C)]
    struct FileOperation {
        window: Handle,
        what: u32,
        from: *const u16,
        to: *const u16,
        flags: u16,
        aborted: i32,
        names: *mut c_void,
        title: *const u16,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(to: *mut SystemTime);
        fn SystemTimeToTzSpecificLocalTime(
            zone: *const c_void,
            from: *const SystemTime,
            to: *mut SystemTime,
        ) -> i32;
        fn GetUserDefaultUILanguage() -> u16;
        fn GetLogicalDrives() -> u32;
        fn GetUserDefaultLocaleName(name: *mut u16, length: i32) -> i32;
        fn CreateNamedPipeW(
            name: *const u16,
            open: u32,
            mode: u32,
            instances: u32,
            out_size: u32,
            in_size: u32,
            timeout: u32,
            security: *const c_void,
        ) -> Handle;
        fn ConnectNamedPipe(pipe: Handle, overlapped: *mut c_void) -> i32;
        fn DisconnectNamedPipe(pipe: Handle) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn AllowSetForegroundWindow(process: u32) -> i32;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHFileOperationW(operation: *mut FileOperation) -> i32;
    }

    pub fn locale() -> String {
        let mut name = [0; 85];
        // SAFETY: the length is that of the room there is, which is the most it takes.
        let length = unsafe { GetUserDefaultLocaleName(name.as_mut_ptr(), name.len() as i32) };
        String::from_utf16_lossy(&name[..(length - 1).max(0) as usize])
    }

    pub fn languages() -> Vec<String> {
        // The one that Windows itself is in, by its number.
        // SAFETY: it takes nothing.
        let language = unsafe { GetUserDefaultUILanguage() } & 0x3FF;
        let codes = [
            (0x07, "de"),
            (0x09, "en"),
            (0x0A, "es"),
            (0x0C, "fr"),
            (0x13, "nl"),
            (0x14, "nb"),
            (0x19, "ru"),
            (0x1D, "sv"),
            (0x22, "uk"),
        ];
        let known = codes.iter().find(|(number, _)| *number == language);
        known
            .map(|(_, code)| code.to_string())
            .into_iter()
            .collect()
    }

    pub fn drives() -> Vec<PathBuf> {
        // SAFETY: it takes nothing.
        let there = unsafe { GetLogicalDrives() };
        let letters = ('A'..='Z').enumerate();
        letters
            .filter(|(at, _)| there & (1 << at) != 0)
            .map(|(_, letter)| PathBuf::from(format!(r"{letter}:\")))
            .collect()
    }

    fn pipe() -> String {
        let user = std::env::var("USERNAME").unwrap_or_default();
        format!(r"\\.\pipe\annie-{user}")
    }

    pub fn send(message: &[u8]) -> bool {
        for _ in 0..20 {
            match File::options().write(true).open(pipe()) {
                Ok(mut file) => {
                    // The other annie may come to the front.
                    // SAFETY: it takes a number, and this one means any process.
                    unsafe { AllowSetForegroundWindow(u32::MAX) };
                    return file.write_all(message).is_ok();
                }
                // It is busy with someone else for a moment.
                Err(e) if e.raw_os_error() == Some(231) => {
                    std::thread::sleep(std::time::Duration::from_millis(25))
                }
                Err(_) => return false,
            }
        }
        false
    }

    pub fn listen(put: impl Fn(&[u8])) {
        const INBOUND: u32 = 1;
        const FIRST: u32 = 0x80000;
        const LOCAL_ONLY: u32 = 8;
        let name: Vec<u16> = pipe().encode_utf16().chain([0]).collect();
        // SAFETY: the name ends in a zero and outlives the call.
        let handle = unsafe {
            let (open, mode) = (INBOUND | FIRST, LOCAL_ONLY);
            CreateNamedPipeW(name.as_ptr(), open, mode, 1, 0, 65536, 0, null())
        };
        if handle.is_null() || handle as isize == -1 {
            return;
        }
        // SAFETY: the pipe is this thread's, and is never closed.
        let mut file = ManuallyDrop::new(unsafe { File::from_raw_handle(handle) });
        loop {
            // SAFETY: as above. A message that was sent before this still arrives.
            unsafe { ConnectNamedPipe(handle, null_mut()) };
            let mut message = Vec::new();
            if file.read_to_end(&mut message).is_ok() {
                put(&message);
            }
            // SAFETY: as above.
            unsafe { DisconnectNamedPipe(handle) };
        }
    }

    fn time(t: &SystemTime) -> Time {
        Time {
            year: t.year as i32,
            month: t.month as u32,
            day: t.day as u32,
            hour: t.hour as u32,
            minute: t.minute as u32,
            second: t.second as u32,
        }
    }

    pub fn now() -> Time {
        let mut t = SystemTime::default();
        // SAFETY: it only writes to what it is given.
        unsafe { GetLocalTime(&mut t) };
        time(&t)
    }

    pub fn local(seconds: i64) -> Time {
        let (year, month, day) = crate::diagram::date(seconds.div_euclid(86_400));
        let within = seconds.rem_euclid(86_400);
        let there = SystemTime {
            year: year as u16,
            month: month as u16,
            day: day as u16,
            hour: (within / 3600) as u16,
            minute: (within / 60 % 60) as u16,
            second: (within % 60) as u16,
            ..SystemTime::default()
        };
        let mut here = SystemTime::default();
        // SAFETY: it reads the one and writes the other. No zone is the one that is set.
        let done = unsafe { SystemTimeToTzSpecificLocalTime(null(), &there, &mut here) };
        time(if done == 0 { &there } else { &here })
    }

    pub fn trash(path: &Path) -> io::Result<()> {
        const DELETE: u32 = 3;
        // Undoable, and without any window of its own. It asks before it deletes something
        // for good, as on a disk that has no trash.
        const FLAGS: u16 = 0x40 | 0x10 | 0x4 | 0x4000;
        // A list of names, each ended by a zero, ended by another.
        let from: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
        let mut operation = FileOperation {
            window: null_mut(),
            what: DELETE,
            from: from.as_ptr(),
            to: null(),
            flags: FLAGS,
            aborted: 0,
            names: null_mut(),
            title: null(),
        };
        // SAFETY: every pointer in it is null or outlives the call.
        match unsafe { SHFileOperationW(&mut operation) } {
            0 if operation.aborted == 0 => Ok(()),
            0 => Err(io::Error::other(say!("it was cancelled"))),
            code => Err(io::Error::from_raw_os_error(code)),
        }
    }
}
