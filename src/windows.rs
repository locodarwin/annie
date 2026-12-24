//! All of annie's windows: opening them, what they are brought back from, and leaving them
//! all.

use std::path::PathBuf;
use std::time::Duration;

use gpui::{
    App, Bounds, Entity, EntityId, Focusable, Global, TitlebarOptions, WeakEntity,
    WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowHandle, WindowOptions,
    point, prelude::*, px, size,
};

use crate::document::{self, Document};
use crate::state;
use crate::sys;
use crate::theme::Theme;
use crate::workspace::{Start, Workspace};

struct Open {
    handle: WindowHandle<Workspace>,
    workspace: WeakEntity<Workspace>,
    /// Opened for a few files, it leaves the session as it was.
    guest: bool,
}

#[derive(Default)]
struct Windows {
    open: Vec<Open>,
    /// The session's windows were brought back already.
    restored: bool,
    /// The next window is the first, and brings back what wasn't saved.
    recover: bool,
    /// The session as it was last written.
    kept: Vec<state::Window>,
    /// The theme follows the system.
    follow: bool,
}

impl Global for Windows {}

/// `alone` neither hears from other annies nor touches what they keep.
pub fn start(files: Vec<PathBuf>, follow: bool, alone: bool, cx: &mut App) {
    cx.set_global(Windows {
        follow,
        restored: alone,
        recover: !alone,
        ..Default::default()
    });
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
    receive(files, cx);

    if !alone {
        let mailbox = sys::listen();
        cx.spawn(async move |cx| {
            loop {
                let files = mailbox.next().await;
                cx.update(|cx| receive(files, cx));
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                cx.update(keep);
            }
        })
        .detach();
    }
    // Whether another program changed a file that is open.
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(1000))
                .await;
            cx.update(|cx| {
                for document in document::all(cx) {
                    document.update(cx, |document, cx| document.check(cx));
                }
            });
        }
    })
    .detach();
    cx.activate(true);
}

fn handles(cx: &mut App) -> Vec<WindowHandle<Workspace>> {
    let open = &mut cx.global_mut::<Windows>().open;
    open.retain(|w| w.workspace.upgrade().is_some());
    open.iter().map(|w| w.handle).collect()
}

/// Opens files in the window in front, or in one of their own if there is none. No files
/// mean a new window, or all of the session's.
fn receive(files: Vec<PathBuf>, cx: &mut App) {
    if files.is_empty() {
        let restored = std::mem::replace(&mut cx.global_mut::<Windows>().restored, true);
        let session = if restored {
            Vec::new()
        } else {
            state::session()
        };
        if session.is_empty() {
            return new(cx);
        }
        for window in session {
            open(Start::Session(window), false, cx);
        }
        return;
    }
    let active = cx.active_window();
    let handles = handles(cx);
    let front = handles
        .iter()
        .find(|h| Some(h.window_id()) == active.map(|a| a.window_id()));
    let Some(front) = front.or(handles.last()) else {
        return open(Start::Files(files), true, cx);
    };
    let _ = front.update(cx, |workspace, window, cx| {
        for file in files {
            workspace.open(file, window, cx);
        }
        window.activate_window();
    });
}

pub fn new(cx: &mut App) {
    let guest = !cx.global::<Windows>().restored;
    open(Start::Files(Vec::new()), guest, cx);
}

fn open(start: Start, guest: bool, cx: &mut App) {
    let bounds = match &start {
        Start::Session(window) if window.bounds[2] >= 300. && window.bounds[3] >= 200. => {
            let [x, y, width, height] = window.bounds.map(px);
            let bounds = Bounds::new(point(x, y), size(width, height));
            // Not on a screen that is gone.
            let seen = cx.displays().iter().any(|d| d.bounds().intersects(&bounds));
            let bounds = match seen {
                true => bounds,
                false => Bounds::centered(None, bounds.size, cx),
            };
            match window.maximized {
                true => WindowBounds::Maximized(bounds),
                false => WindowBounds::Windowed(bounds),
            }
        }
        _ => WindowBounds::Windowed(Bounds::centered(None, size(px(1080.), px(760.)), cx)),
    };
    let options = WindowOptions {
        window_bounds: Some(bounds),
        window_min_size: Some(size(px(360.), px(240.))),
        titlebar: Some(TitlebarOptions {
            title: Some("annie".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        app_id: Some("annie".into()),
        window_decorations: Some(WindowDecorations::Client),
        // For the shadow and the round corners annie draws on Linux.
        window_background: match cfg!(windows) {
            true => WindowBackgroundAppearance::Opaque,
            false => WindowBackgroundAppearance::Transparent,
        },
        ..Default::default()
    };
    let follow = cx.global::<Windows>().follow;
    let opened = cx.open_window(options, move |window, cx| {
        if follow {
            window
                .observe_window_appearance(|window, cx| {
                    cx.set_global(Theme::for_system(window.appearance()));
                    window.refresh();
                })
                .detach();
        }
        let workspace = cx.new(|cx| Workspace::new(start, window, cx));
        window.focus(&workspace.focus_handle(cx), cx);
        workspace
    });
    cx.spawn(async move |cx| {
        let handle = match opened.await {
            Ok(handle) => handle,
            Err(error) => return eprintln!("annie: a window can't be opened: {error}"),
        };
        cx.update(|cx| {
            let Ok(workspace) = handle.entity(cx) else {
                return;
            };
            let windows = cx.global_mut::<Windows>();
            windows.open.push(Open {
                handle,
                workspace: workspace.downgrade(),
                guest,
            });
            if std::mem::take(&mut windows.recover) {
                let _ = handle.update(cx, |this, window, cx| this.recover(window, cx));
            }
        });
    })
    .detach();
}

/// The documents that windows other than this one show.
pub fn shown_beside(window: EntityId, cx: &App) -> Vec<Entity<Document>> {
    let open = cx.global::<Windows>().open.iter();
    let others = open.filter(|w| w.workspace.entity_id() != window);
    others
        .filter_map(|w| w.workspace.upgrade())
        .flat_map(|w| w.read(cx).documents(cx))
        .collect()
}

/// Writes down the session, if it is another than before.
fn keep(cx: &mut App) {
    let open = cx.global::<Windows>().open.iter().filter(|w| !w.guest);
    let own: Vec<WindowHandle<Workspace>> = open.map(|w| w.handle).collect();
    let state = |this: &mut Workspace, window: &mut _, cx: &mut Context<_>| this.state(window, cx);
    let states: Vec<_> = own
        .iter()
        .filter_map(|h| h.update(cx, state).ok())
        .collect();
    let windows = cx.global_mut::<Windows>();
    if !states.is_empty() && windows.kept != states {
        state::keep_session(&states);
        windows.kept = states;
    }
}

/// A window goes. The last one is what comes back the next time.
pub fn closing(last: state::Window, window: EntityId, cx: &mut App) {
    let windows = cx.global_mut::<Windows>();
    windows.open.retain(|w| w.workspace.upgrade().is_some());
    let Some(at) = windows
        .open
        .iter()
        .position(|w| w.workspace.entity_id() == window)
    else {
        return;
    };
    let gone = windows.open.remove(at);
    if gone.guest {
        return;
    }
    match windows.open.iter().any(|w| !w.guest) {
        true => cx.defer(keep),
        false => state::keep_session(&[last]),
    }
}

pub fn forget_session(cx: &mut App) {
    state::keep_session(&[]);
    // Nothing is kept from here on.
    let windows = cx.global_mut::<Windows>();
    windows.open.iter_mut().for_each(|w| w.guest = true);
}

pub fn quit(cx: &mut App) {
    keep(cx);
    cx.quit();
}
