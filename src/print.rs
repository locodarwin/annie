//! Printing through the system's own window for it. On Linux the desktop's portal takes a
//! PDF; on Windows the pages are drawn on the printer.

use std::path::Path;

use crate::export::Job;
use crate::lang::say;

/// Asks how to print a text and prints it, on a thread that may wait for the answer.
/// `owner` is the window that asks, from `front`. False if nothing was printed.
pub fn print(
    job: &Job,
    title: &str,
    text: &str,
    path: Option<&Path>,
    owner: isize,
) -> Result<bool, String> {
    system::print(job, title, text, path, owner)
}

/// The window in front, by the system's own name for it.
pub fn front() -> isize {
    system::front()
}

#[cfg(unix)]
mod system {
    use super::*;
    use std::ffi::{c_int, c_void};
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::os::fd::AsRawFd;
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::net::{SocketAddr, UnixStream};

    pub fn front() -> isize {
        0
    }

    pub fn print(
        job: &Job,
        title: &str,
        text: &str,
        path: Option<&Path>,
        _: isize,
    ) -> Result<bool, String> {
        let data = job.make(text, path, &[])?;
        let place = std::env::temp_dir().join(format!("annie-print-{}.pdf", std::process::id()));
        let mut options = std::fs::File::options();
        let file = options
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&place);
        let written = file.and_then(|mut file| {
            // Whoever has it open keeps it.
            std::fs::remove_file(&place)?;
            file.write_all(&data)?;
            file.seek(SeekFrom::Start(0))?;
            Ok(file)
        });
        let file = written.map_err(|e| say!("The pages can't be given to the printer: {e}", e))?;
        let asked = ask(title, &file);
        asked.map_err(|e| say!("The print window can't be opened: {e}", e))
    }

    /// Bytes as D-Bus has them: every value at a multiple of its own size.
    #[derive(Default)]
    struct Body(Vec<u8>);

    impl Body {
        fn align(&mut self, to: usize) {
            self.0.resize(self.0.len().next_multiple_of(to), 0);
        }

        fn number(&mut self, n: u32) {
            self.align(4);
            self.0.extend(n.to_le_bytes());
        }

        fn text(&mut self, s: &str) {
            self.number(s.len() as u32);
            self.0.extend(s.as_bytes());
            self.0.push(0);
        }

        /// The kind of what comes next.
        fn kind(&mut self, s: &str) {
            self.0.push(s.len() as u8);
            self.0.extend(s.as_bytes());
            self.0.push(0);
        }

        /// What `inside` puts down, with how long it is before it.
        fn list(&mut self, inside: impl FnOnce(&mut Self)) {
            self.number(0);
            let at = self.0.len() - 4;
            self.align(8);
            let from = self.0.len();
            inside(self);
            let len = (self.0.len() - from) as u32;
            self.0[at..at + 4].copy_from_slice(&len.to_le_bytes());
        }
    }

    struct Message {
        /// 2 for an answer, 3 for an error, 4 for a signal.
        kind: u8,
        member: String,
        body: Vec<u8>,
    }

    struct Bus {
        stream: UnixStream,
        serial: u32,
    }

    #[repr(C)]
    struct Piece {
        at: *const c_void,
        len: usize,
    }

    #[repr(C)]
    struct Sent {
        name: *const c_void,
        name_len: u32,
        pieces: *const Piece,
        count: usize,
        control: *const c_void,
        control_len: usize,
        flags: c_int,
    }

    #[repr(C)]
    struct Control {
        len: usize,
        level: c_int,
        kind: c_int,
        file: c_int,
        pad: c_int,
    }

    unsafe extern "C" {
        fn sendmsg(socket: c_int, message: *const Sent, flags: c_int) -> isize;
    }

    type Fails<T> = Result<T, String>;

    fn said<T>(r: std::io::Result<T>) -> Fails<T> {
        r.map_err(|e| e.to_string())
    }

    impl Bus {
        fn connect() -> Fails<Bus> {
            let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default();
            let mut stream = None;
            for one in address.split(';') {
                let parts = one.strip_prefix("unix:").unwrap_or("");
                for part in parts.split(',') {
                    let address = match part.split_once('=') {
                        Some(("path", path)) => SocketAddr::from_pathname(path),
                        Some(("abstract", name)) => SocketAddr::from_abstract_name(name),
                        _ => continue,
                    };
                    stream = stream.or(address.and_then(|a| UnixStream::connect_addr(&a)).ok());
                }
            }
            let usual = || {
                let run = std::env::var_os("XDG_RUNTIME_DIR")?;
                UnixStream::connect(Path::new(&run).join("bus")).ok()
            };
            let stream = stream
                .or_else(usual)
                .ok_or(say!("there is no session bus"))?;
            let mut bus = Bus { stream, serial: 0 };
            let user = said(std::fs::metadata("/proc/self"))?.uid().to_string();
            let user: String = user.bytes().map(|b| format!("{b:02x}")).collect();
            bus.line(&format!("\0AUTH EXTERNAL {user}\r\n"), "OK")?;
            bus.line("NEGOTIATE_UNIX_FD\r\n", "AGREE_UNIX_FD")?;
            said(bus.stream.write_all(b"BEGIN\r\n"))?;
            let to = (
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
            );
            bus.call(to, "Hello", "", Body::default(), None)?;
            bus.answer()?;
            Ok(bus)
        }

        fn line(&mut self, say: &str, hear: &str) -> Fails<()> {
            said(self.stream.write_all(say.as_bytes()))?;
            let mut line = Vec::new();
            while !line.ends_with(b"\r\n") {
                let mut byte = [0];
                said(self.stream.read_exact(&mut byte))?;
                line.push(byte[0]);
            }
            match line.starts_with(hear.as_bytes()) {
                true => Ok(()),
                false => Err(say!("the session bus doesn't let annie in").into()),
            }
        }

        fn call(
            &mut self,
            (name, path, interface): (&str, &str, &str),
            member: &str,
            kinds: &str,
            body: Body,
            file: Option<&std::fs::File>,
        ) -> Fails<()> {
            self.serial += 1;
            let mut out = Body(vec![b'l', 1, 0, 1]);
            out.number(body.0.len() as u32);
            out.number(self.serial);
            out.list(|out| {
                for (code, kind, text) in [
                    (1, "o", path),
                    (2, "s", interface),
                    (3, "s", member),
                    (6, "s", name),
                ] {
                    out.align(8);
                    out.0.push(code);
                    out.kind(kind);
                    out.text(text);
                }
                if !kinds.is_empty() {
                    out.align(8);
                    out.0.push(8);
                    out.kind("g");
                    out.kind(kinds);
                }
                if file.is_some() {
                    out.align(8);
                    out.0.push(9);
                    out.kind("u");
                    out.number(1);
                }
            });
            out.align(8);
            out.0.extend(body.0);
            let Some(file) = file else {
                return said(self.stream.write_all(&out.0));
            };
            let piece = Piece {
                at: out.0.as_ptr().cast(),
                len: out.0.len(),
            };
            let control = Control {
                len: size_of::<usize>() + 3 * size_of::<c_int>(),
                level: 1,
                kind: 1,
                file: file.as_raw_fd(),
                pad: 0,
            };
            let message = Sent {
                name: std::ptr::null(),
                name_len: 0,
                pieces: &piece,
                count: 1,
                control: (&raw const control).cast(),
                control_len: size_of::<Control>(),
                flags: 0,
            };
            // SAFETY: the message, and all that it points to, lives until this returns.
            let sent = unsafe { sendmsg(self.stream.as_raw_fd(), &message, 0) };
            match usize::try_from(sent) {
                Ok(sent) => said(self.stream.write_all(&out.0[sent..])),
                Err(_) => Err(std::io::Error::last_os_error().to_string()),
            }
        }

        fn hear(&mut self) -> Fails<Message> {
            let mut head = [0; 16];
            said(self.stream.read_exact(&mut head))?;
            let number = |at: usize| {
                u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]])
            };
            let (body, fields) = (number(4) as usize, number(12) as usize);
            if body + fields > 1 << 26 {
                return Err(say!("the session bus says something odd").into());
            }
            let mut rest = vec![0; fields.next_multiple_of(8) + body];
            said(self.stream.read_exact(&mut rest))?;
            // Of the fields, only the member's name matters, which is a text.
            let mut member = String::new();
            let mut at = 0;
            while at + 8 < fields {
                let (code, kind) = (rest[at], rest[at + 2]);
                at += 4;
                let len = match kind {
                    b'g' => rest[at] as usize + 2,
                    b'u' => 4,
                    _ => {
                        let len = u32::from_le_bytes([
                            rest[at],
                            rest[at + 1],
                            rest[at + 2],
                            rest[at + 3],
                        ]);
                        let text = rest.get(at + 4..at + 4 + len as usize);
                        if code == 3 {
                            member = String::from_utf8_lossy(text.unwrap_or(&[])).into_owned();
                        }
                        len as usize + 5
                    }
                };
                at = (at + len).next_multiple_of(8);
            }
            Ok(Message {
                kind: head[1],
                member,
                body: rest.split_off(fields.next_multiple_of(8)),
            })
        }

        /// Waits for the answer to what was called last.
        fn answer(&mut self) -> Fails<()> {
            loop {
                let message = self.hear()?;
                match message.kind {
                    2 => return Ok(()),
                    3 => return Err(why(&message)),
                    _ => {}
                }
            }
        }
    }

    fn why(message: &Message) -> String {
        let text = message.body.get(4..message.body.len().saturating_sub(1));
        let text = String::from_utf8_lossy(text.unwrap_or(&[])).into_owned();
        let missing = [
            "No such",
            "UnknownMethod",
            "not provided",
            "ServiceUnknown",
            "not activatable",
        ];
        match text.is_empty() || missing.iter().any(|m| text.contains(m)) {
            true => say!("this desktop has none. Export a PDF and print that").into(),
            false => text,
        }
    }

    /// Shows the desktop's print window, and waits until it is done with.
    fn ask(title: &str, file: &std::fs::File) -> Fails<bool> {
        let mut bus = Bus::connect()?;
        let to = (
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
        );
        let mut body = Body::default();
        body.text("type='signal',interface='org.freedesktop.portal.Request',member='Response'");
        bus.call(to, "AddMatch", "s", body, None)?;
        bus.answer()?;
        let mut body = Body::default();
        body.text("");
        body.text(title);
        // The first of the files that come along.
        body.number(0);
        body.list(|body| {
            body.align(8);
            body.text("modal");
            body.kind("b");
            body.number(1);
        });
        let to = (
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Print",
        );
        bus.call(to, "Print", "ssha{sv}", body, Some(file))?;
        loop {
            let message = bus.hear()?;
            if message.kind == 3 {
                return Err(why(&message));
            }
            if message.kind == 4 && message.member == "Response" {
                return Ok(message.body.first() == Some(&0));
            }
        }
    }
}

#[cfg(windows)]
mod system {
    use super::*;
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use gpui::Hsla;

    use crate::convert::Paper;
    use crate::diagram::{Area, Spot, Step};
    use crate::pdf::{Mark, Print};

    type Handle = *mut c_void;

    /// `PRINTDLGW`, as it is on 64-bit Windows.
    #[repr(C)]
    struct Ask {
        size: u32,
        owner: Handle,
        mode: Handle,
        names: Handle,
        context: Handle,
        flags: u32,
        from: u16,
        to: u16,
        least: u16,
        most: u16,
        copies: u16,
        instance: Handle,
        data: isize,
        hooks: [Handle; 2],
        templates: [*const u16; 2],
        template_handles: [Handle; 2],
    }

    #[repr(C)]
    struct Job32 {
        size: i32,
        name: *const u16,
        output: *const u16,
        kind: *const u16,
        flags: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Brush {
        style: u32,
        color: u32,
        hatch: usize,
    }

    #[repr(C)]
    struct Bitmap {
        size: u32,
        wide: i32,
        tall: i32,
        planes: u16,
        bits: u16,
        packing: u32,
        bytes: u32,
        per_meter: [i32; 2],
        colors: [u32; 2],
    }

    #[link(name = "comdlg32")]
    unsafe extern "system" {
        fn PrintDlgW(ask: *mut Ask) -> i32;
        fn CommDlgExtendedError() -> u32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetForegroundWindow() -> Handle;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalFree(memory: Handle) -> Handle;
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn GetDeviceCaps(context: Handle, what: i32) -> i32;
        fn StartDocW(context: Handle, job: *const Job32) -> i32;
        fn EndDoc(context: Handle) -> i32;
        fn AbortDoc(context: Handle) -> i32;
        fn StartPage(context: Handle) -> i32;
        fn EndPage(context: Handle) -> i32;
        fn DeleteDC(context: Handle) -> i32;
        fn BeginPath(context: Handle) -> i32;
        fn EndPath(context: Handle) -> i32;
        fn MoveToEx(context: Handle, x: i32, y: i32, before: *mut Point) -> i32;
        fn LineTo(context: Handle, x: i32, y: i32) -> i32;
        fn PolyBezierTo(context: Handle, points: *const Point, count: u32) -> i32;
        fn CloseFigure(context: Handle) -> i32;
        fn FillPath(context: Handle) -> i32;
        fn StrokePath(context: Handle) -> i32;
        fn SetPolyFillMode(context: Handle, mode: i32) -> i32;
        fn CreateSolidBrush(color: u32) -> Handle;
        fn ExtCreatePen(
            style: u32,
            width: u32,
            brush: *const Brush,
            count: u32,
            dashes: *const u32,
        ) -> Handle;
        fn SelectObject(context: Handle, object: Handle) -> Handle;
        fn DeleteObject(object: Handle) -> i32;
        fn SetStretchBltMode(context: Handle, mode: i32) -> i32;
        fn StretchDIBits(
            context: Handle,
            x: i32,
            y: i32,
            wide: i32,
            tall: i32,
            from_x: i32,
            from_y: i32,
            from_wide: i32,
            from_tall: i32,
            pixels: *const c_void,
            about: *const Bitmap,
            colors: u32,
            how: u32,
        ) -> i32;
    }

    pub fn front() -> isize {
        // SAFETY: it takes nothing, and gives a handle or null.
        unsafe { GetForegroundWindow() as isize }
    }

    pub fn print(
        job: &Job,
        title: &str,
        text: &str,
        path: Option<&Path>,
        owner: isize,
    ) -> Result<bool, String> {
        const RETURN_CONTEXT: u32 = 0x100;
        const NO_SELECTION: u32 = 4;
        const PAGES: u32 = 2;
        const ITS_OWN_COPIES: u32 = 0x40000;
        let mut ask = Ask {
            size: size_of::<Ask>() as u32,
            owner: owner as Handle,
            mode: null_mut(),
            names: null_mut(),
            context: null_mut(),
            flags: RETURN_CONTEXT | NO_SELECTION | ITS_OWN_COPIES,
            from: 1,
            to: 1,
            least: 1,
            most: 9999,
            copies: 1,
            instance: null_mut(),
            data: 0,
            hooks: [null_mut(); 2],
            templates: [null(); 2],
            template_handles: [null_mut(); 2],
        };
        // SAFETY: the struct is as Windows wants it, and what it gives back is freed.
        let chosen = unsafe {
            let chosen = PrintDlgW(&mut ask) != 0;
            for memory in [ask.mode, ask.names] {
                if !memory.is_null() {
                    GlobalFree(memory);
                }
            }
            chosen
        };
        if !chosen {
            // SAFETY: it only asks what went wrong last.
            return match unsafe { CommDlgExtendedError() } {
                0 => Ok(false),
                0x1008 => Err(say!("There is no printer on this computer").into()),
                error => Err(say!(
                    "The print window can't be opened (error {error})",
                    error = format!("{error:#x}")
                )),
            };
        }
        if ask.context.is_null() {
            return Err(say!("The printer doesn't answer").into());
        }
        let canvas = Canvas::new(ask.context);
        let paper = Paper {
            wide: canvas.paper.0,
            tall: canvas.paper.1,
            margin: job.sheet.size().margin,
        };
        let range = (ask.flags & PAGES != 0).then_some((ask.from as usize, ask.to as usize));
        let done = job.paged(text, path, paper, |print, decode| {
            canvas.document(title, print, range, decode)
        });
        // SAFETY: the context is annie's since the dialog gave it.
        unsafe { DeleteDC(ask.context) };
        done.map(|()| true)
    }

    /// The area that steps go around.
    fn around(steps: &[Step]) -> Area {
        let (mut from, mut to) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
        for step in steps {
            if let Step::Move(s) | Step::Line(s) | Step::Curve(_, _, s) = step {
                from = (from.0.min(s.x), from.1.min(s.y));
                to = (to.0.max(s.x), to.1.max(s.y));
            }
        }
        Area::new(from.0, from.1, to.0 - from.0, to.1 - from.1)
    }

    /// Where a page is drawn, in the dots of the printer.
    pub struct Canvas {
        context: Handle,
        /// Dots in a point.
        scale: (f32, f32),
        /// Where the dots begin on the paper.
        offset: (i32, i32),
        /// In points.
        pub paper: (f32, f32),
        /// What was filled on this page, last of all the paper: colors show it through.
        under: RefCell<Vec<(Area, Hsla)>>,
    }

    impl Canvas {
        pub fn new(context: Handle) -> Canvas {
            // SAFETY: these only ask about the context.
            let caps = |what| unsafe { GetDeviceCaps(context, what) };
            let scale = (caps(88) as f32 / 72., caps(90) as f32 / 72.);
            Canvas {
                context,
                scale,
                offset: (caps(112), caps(113)),
                paper: (caps(110) as f32 / scale.0, caps(111) as f32 / scale.1),
                under: RefCell::default(),
            }
        }

        /// A page in memory instead of on paper, at 144 dots to an inch.
        #[cfg(test)]
        pub fn in_memory(print: &Print, draw: impl Fn(&Canvas)) -> (u32, u32, Vec<u8>) {
            #[link(name = "gdi32")]
            unsafe extern "system" {
                fn CreateCompatibleDC(like: Handle) -> Handle;
                fn CreateDIBSection(
                    context: Handle,
                    about: *const Bitmap,
                    colors: u32,
                    pixels: *mut *mut u8,
                    file: Handle,
                    offset: u32,
                ) -> Handle;
            }
            let (wide, tall) = ((print.wide * 2.) as i32, (print.tall * 2.) as i32);
            let about = Bitmap {
                size: size_of::<Bitmap>() as u32,
                wide,
                tall: -tall,
                planes: 1,
                bits: 32,
                packing: 0,
                bytes: 0,
                per_meter: [0; 2],
                colors: [0; 2],
            };
            let mut at = null_mut();
            let len = (wide * tall * 4) as usize;
            // SAFETY: the bitmap has as many bytes as its size says, and is white first.
            let context = unsafe {
                let context = CreateCompatibleDC(null_mut());
                let bitmap = CreateDIBSection(context, &about, 0, &mut at, null_mut(), 0);
                assert!(!bitmap.is_null() && !at.is_null());
                SelectObject(context, bitmap);
                std::slice::from_raw_parts_mut(at, len).fill(255);
                context
            };
            draw(&Canvas {
                context,
                scale: (2., 2.),
                offset: (0, 0),
                paper: (print.wide, print.tall),
                under: RefCell::default(),
            });
            // SAFETY: as above.
            let pixels = unsafe { std::slice::from_raw_parts(at, len) };
            let turned = pixels.as_chunks::<4>().0.iter();
            let turned = turned.flat_map(|p| [p[2], p[1], p[0], 255]).collect();
            (wide as u32, tall as u32, turned)
        }

        fn document(
            self,
            title: &str,
            print: &Print,
            range: Option<(usize, usize)>,
            decode: crate::convert::Decode,
        ) -> Result<(), String> {
            let name: Vec<u16> = title.encode_utf16().chain([0]).collect();
            let about = Job32 {
                size: size_of::<Job32>() as i32,
                name: name.as_ptr(),
                output: null(),
                kind: null(),
                flags: 0,
            };
            // SAFETY: the context is a printer's, and the name outlives the call.
            if unsafe { StartDocW(self.context, &about) } <= 0 {
                // The user may have been asked for a file to print to, and said no.
                return Ok(());
            }
            for (i, page) in print.pages.iter().enumerate() {
                if range.is_some_and(|(from, to)| i + 1 < from || i + 1 > to) {
                    continue;
                }
                // SAFETY: a page is begun in the document, and ended before the next.
                let drawn = unsafe {
                    let begun = StartPage(self.context) > 0;
                    if begun {
                        self.page(print, page, decode);
                    }
                    begun && EndPage(self.context) > 0
                };
                if !drawn {
                    // SAFETY: the document that was begun is given up.
                    unsafe { AbortDoc(self.context) };
                    return Err(say!("The printer stopped").into());
                }
            }
            // SAFETY: the document that was begun is ended.
            unsafe { EndDoc(self.context) };
            Ok(())
        }

        fn spot(&self, spot: Spot) -> Point {
            Point {
                x: (spot.x * self.scale.0).round() as i32 - self.offset.0,
                y: (spot.y * self.scale.1).round() as i32 - self.offset.1,
            }
        }

        /// Printers know nothing of colors that others show through, so these are mixed
        /// with what is there.
        fn mixed(&self, color: Hsla, at: Spot) -> Hsla {
            let under = self.under.borrow();
            let has =
                |a: &Area| (a.x..=a.x + a.w).contains(&at.x) && (a.y..=a.y + a.h).contains(&at.y);
            let there = under.iter().rfind(|(area, _)| has(area));
            there.map_or(gpui::white(), |t| t.1).blend(color)
        }

        fn color(&self, color: Hsla) -> u32 {
            let c = color.to_rgb();
            let part = |v: f32| (v * 255.).round() as u32;
            part(c.r) | part(c.g) << 8 | part(c.b) << 16
        }

        fn path(&self, steps: impl Iterator<Item = Step>) {
            // SAFETY: the context is good, and the points outlive each call.
            unsafe {
                BeginPath(self.context);
                for step in steps {
                    match step {
                        Step::Move(a) => {
                            let a = self.spot(a);
                            MoveToEx(self.context, a.x, a.y, null_mut());
                        }
                        Step::Line(a) => {
                            let a = self.spot(a);
                            LineTo(self.context, a.x, a.y);
                        }
                        Step::Curve(a, b, c) => {
                            let all = [a, b, c].map(|p| self.spot(p));
                            PolyBezierTo(self.context, all.as_ptr(), 3);
                        }
                        Step::Close => {
                            CloseFigure(self.context);
                        }
                    }
                }
                EndPath(self.context);
            }
        }

        fn fill(&self, color: Hsla) {
            // SAFETY: the brush is let go of before it is deleted.
            unsafe {
                let brush = CreateSolidBrush(self.color(color));
                let before = SelectObject(self.context, brush);
                SetPolyFillMode(self.context, 2);
                FillPath(self.context);
                SelectObject(self.context, before);
                DeleteObject(brush);
            }
        }

        fn stroke(&self, color: Hsla, wide: f32, dashed: bool) {
            let dot = |points: f32| ((points * self.scale.0).round() as u32).max(1);
            let brush = Brush {
                style: 0,
                color: self.color(color),
                hatch: 0,
            };
            let dashes = [dot(3.4), dot(2.7)];
            // Geometric, with round ends, and dashes as given.
            let style = 0x10000 | if dashed { 7 } else { 0 };
            let (count, dashes) = if dashed {
                (2, dashes.as_ptr())
            } else {
                (0, null())
            };
            // SAFETY: the pen is let go of before it is deleted.
            unsafe {
                let pen = ExtCreatePen(style, dot(wide), &brush, count, dashes);
                let before = SelectObject(self.context, pen);
                StrokePath(self.context);
                SelectObject(self.context, before);
                DeleteObject(pen);
            }
        }

        pub fn page(&self, print: &Print, page: &[Mark], decode: crate::convert::Decode) {
            self.under.borrow_mut().clear();
            if let Some(color) = print.background {
                let whole = Area::new(0., 0., print.wide, print.tall);
                self.under.borrow_mut().push((whole, color));
                let corners = [
                    (0., 0.),
                    (print.wide, 0.),
                    (print.wide, print.tall),
                    (0., print.tall),
                ];
                let corners = corners.map(|(x, y)| Spot { x, y });
                let steps = corners.iter().enumerate().map(|(i, c)| match i {
                    0 => Step::Move(*c),
                    _ => Step::Line(*c),
                });
                self.path(steps.chain([Step::Close]));
                self.fill(color);
            }
            for mark in page {
                match mark {
                    Mark::Text {
                        face,
                        size,
                        color,
                        x,
                        y,
                        glyphs,
                    } => {
                        let face = &print.faces[*face];
                        // The letters' own shapes, so that any printer has every font.
                        let steps = glyphs.iter().flat_map(|(glyph, off, _)| {
                            let place = move |s: Spot| Spot {
                                x: x + off + s.x * size,
                                y: y + s.y * size,
                            };
                            face.drawn(*glyph).into_iter().map(move |step| match step {
                                Step::Move(a) => Step::Move(place(a)),
                                Step::Line(a) => Step::Line(place(a)),
                                Step::Curve(a, b, c) => Step::Curve(place(a), place(b), place(c)),
                                Step::Close => Step::Close,
                            })
                        });
                        self.path(steps);
                        self.fill(self.mixed(*color, Spot { x: *x, y: *y }));
                    }
                    Mark::Shape {
                        steps,
                        fill,
                        stroke,
                    } => {
                        let area = around(steps);
                        let middle = Spot {
                            x: area.x + area.w / 2.,
                            y: area.y + area.h / 2.,
                        };
                        if let Some(color) = fill {
                            let color = self.mixed(*color, middle);
                            self.path(steps.iter().copied());
                            self.fill(color);
                            self.under.borrow_mut().push((area, color));
                        }
                        if let Some((color, wide, dashed)) = stroke {
                            self.path(steps.iter().copied());
                            self.stroke(self.mixed(*color, middle), *wide, *dashed);
                        }
                    }
                    Mark::Picture(media, area) => {
                        if let Some((wide, tall, pixels)) = decode(media) {
                            self.picture(wide, tall, &pixels, area);
                        }
                    }
                    Mark::Link(..) => {}
                }
            }
        }

        fn picture(&self, wide: u32, tall: u32, pixels: &[u8], area: &Area) {
            let middle = Spot {
                x: area.x + area.w / 2.,
                y: area.y + area.h / 2.,
            };
            let back = self.mixed(gpui::transparent_black(), middle).to_rgb();
            let back = [back.r, back.g, back.b].map(|v| v * 255.);
            let mut out = Vec::with_capacity(pixels.len());
            // From the last row to the first, blue first, on the color of the paper.
            for row in pixels.chunks_exact(wide as usize * 4).rev() {
                for pixel in row.as_chunks::<4>().0 {
                    let much = pixel[3] as f32 / 255.;
                    let mix = |i: usize| (pixel[i] as f32 * much + back[i] * (1. - much)) as u8;
                    out.extend([mix(2), mix(1), mix(0), 0]);
                }
            }
            let about = Bitmap {
                size: size_of::<Bitmap>() as u32,
                wide: wide as i32,
                tall: tall as i32,
                planes: 1,
                bits: 32,
                packing: 0,
                bytes: 0,
                per_meter: [0; 2],
                colors: [0; 2],
            };
            let from = self.spot(Spot {
                x: area.x,
                y: area.y,
            });
            let to = self.spot(Spot {
                x: area.x + area.w,
                y: area.y + area.h,
            });
            // SAFETY: there are as many pixels as the size says.
            unsafe {
                SetStretchBltMode(self.context, 4);
                StretchDIBits(
                    self.context,
                    from.x,
                    from.y,
                    to.x - from.x,
                    to.y - from.y,
                    0,
                    0,
                    wide as i32,
                    tall as i32,
                    out.as_ptr().cast(),
                    &about,
                    0,
                    0x00CC_0020,
                );
            }
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::system::Canvas;

    /// Draws a page of a document as a printer would get it, in memory, for a look.
    #[test]
    fn a_page_in_memory() {
        let Ok(path) = std::env::var("ANNIE_PRINT") else {
            return;
        };
        let text = std::fs::read_to_string(&path).unwrap();
        let path = std::path::Path::new(&path);
        let job = crate::export::Job {
            format: crate::export::Format::Pdf,
            sheet: Default::default(),
            theme: crate::theme::Theme::named("annie-light").unwrap().0,
            kind: Default::default(),
            home: Default::default(),
            renderer: gpui::SvgRenderer::new(std::sync::Arc::new(())),
        };
        let paper = job.sheet.size();
        job.paged(&text, Some(path), paper, |print, decode| {
            for (i, page) in print.pages.iter().enumerate() {
                let (wide, tall, pixels) =
                    Canvas::in_memory(print, |canvas| canvas.page(print, page, decode));
                let png = crate::convert::png(wide, tall, &pixels);
                std::fs::write(path.with_extension(format!("{i}.png")), png).unwrap();
            }
        });
    }
}
