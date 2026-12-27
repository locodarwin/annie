//! The window: its bar, its buttons and its edges, around whatever it holds. annie
//! draws these itself, so that they take the theme's colors, except where the desktop
//! insists on its own.

use gpui::{
    AnyElement, App, Bounds, BoxShadow, CursorStyle, Decorations, Div, HitboxBehavior, MouseButton,
    Pixels, Point, ResizeEdge, Role, SharedString, Size, Stateful, Window, WindowControlArea,
    black, canvas, div, point, prelude::*, px, svg,
};

use crate::commands::{Command, Run};
use crate::lang::say;
use crate::theme::{Theme, ui};

/// How high the bar is at the top, over the page and over the panel at the left.
pub const BAR: f32 = 42.;
/// The room around the window that its shadow falls on and its edges are dragged by.
const EDGE: Pixels = px(12.);
const CORNER: Pixels = px(10.);

/// Whether the window's buttons are annie's to draw. A Linux desktop may have a title bar of
/// its own above this.
pub fn ours(window: &Window) -> bool {
    cfg!(windows) || !matches!(window.window_decorations(), Decorations::Server)
}

/// `bare` is whether there is only the page.
pub fn shell(bare: bool, page: AnyElement, window: &mut Window, cx: &App) -> AnyElement {
    let theme = cx.global::<Theme>();
    let framed = |corners: [bool; 4]| {
        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(theme.background)
            .text_color(theme.text)
            .when(corners[0], |d| d.rounded_tl(CORNER))
            .when(corners[1], |d| d.rounded_tr(CORNER))
            .when(corners[2], |d| d.rounded_bl(CORNER))
            .when(corners[3], |d| d.rounded_br(CORNER))
    };
    if bare {
        window.set_client_inset(px(0.));
        return framed([false; 4]).child(page).into_any_element();
    }
    let tiling = match window.window_decorations() {
        Decorations::Server => {
            window.set_client_inset(px(0.));
            return framed([false; 4]).child(page).into_any_element();
        }
        Decorations::Client { tiling } => tiling,
    };
    window.set_client_inset(EDGE);
    let corners = [
        !(tiling.top || tiling.left),
        !(tiling.top || tiling.right),
        !(tiling.bottom || tiling.left),
        !(tiling.bottom || tiling.right),
    ];
    div()
        .id("edges")
        .size_full()
        .when(!tiling.top, |d| d.pt(EDGE))
        .when(!tiling.bottom, |d| d.pb(EDGE))
        .when(!tiling.left, |d| d.pl(EDGE))
        .when(!tiling.right, |d| d.pr(EDGE))
        .child(edge_cursors())
        .on_mouse_move(|_, window, _| window.refresh())
        .on_mouse_down(MouseButton::Left, |event, window, _| {
            let size = window.window_bounds().get_bounds().size;
            if let Some(edge) = edge_at(event.position, size) {
                window.start_window_resize(edge);
            }
        })
        .child(
            framed(corners)
                .on_mouse_move(|_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .border_1()
                .border_color(theme.line)
                .when(!tiling.is_tiled(), |d| {
                    d.shadow(vec![
                        BoxShadow::new(px(0.), px(2.), black().opacity(0.28)).blur_radius(px(9.)),
                    ])
                })
                .child(page),
        )
        .into_any_element()
}

/// A row at the top, by which the window is dragged. What can be pressed in it has to
/// occlude it.
pub fn bar(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .h(ui(BAR))
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .window_control_area(WindowControlArea::Drag)
        .when(cfg!(not(windows)), |d| {
            d.on_mouse_down(MouseButton::Left, |event, window, _| {
                match event.click_count {
                    2 => window.zoom_window(),
                    _ => window.start_window_move(),
                }
            })
            .on_mouse_down(MouseButton::Right, |event, window, _| {
                window.show_window_menu(event.position)
            })
        })
}

/// The window's own buttons, for the right end of the bar.
pub fn buttons(window: &Window, cx: &App) -> Option<impl IntoElement> {
    let theme = cx.global::<Theme>();
    let controls = window.window_controls();
    let (grow, grow_icon) = match window.is_maximized() {
        true => (say!("Restore"), "restore"),
        false => (say!("Maximize"), "maximize"),
    };
    let (min, max, close) = (
        WindowControlArea::Min,
        WindowControlArea::Max,
        WindowControlArea::Close,
    );
    let buttons = div()
        .flex()
        .flex_none()
        .items_center()
        .pl(ui(10.))
        .pr(ui(6.))
        .when(controls.minimize, |d| {
            d.child(button(say!("Minimize"), "minimize", min, theme, |w, _| {
                w.minimize_window()
            }))
        })
        .when(controls.maximize, |d| {
            d.child(button(grow, grow_icon, max, theme, |w, _| w.zoom_window()))
        })
        .child(button(say!("Close"), "close", close, theme, |w, cx| {
            w.dispatch_action(Box::new(Run(Command::CloseWindow)), cx)
        }));
    ours(window).then_some(buttons)
}

fn button(
    name: &'static str,
    icon: &'static str,
    area: WindowControlArea,
    theme: &Theme,
    act: fn(&mut Window, &mut App),
) -> impl IntoElement {
    let (hover, text) = (theme.hover, theme.text);
    div()
        .id(name)
        .role(Role::Button)
        .aria_label(name)
        .group(name)
        .size(ui(30.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(ui(6.))
        .hover(move |d| d.bg(hover))
        // Keeps the title bar under it from being dragged. Stopping the press instead would
        // keep Windows from hearing of it, and the button from working.
        .occlude()
        .window_control_area(area)
        // On Windows the system does it, from the area above.
        .when(cfg!(not(windows)), |d| {
            d.on_click(move |_, window, cx| act(window, cx))
        })
        .child(
            svg()
                .path(SharedString::from(format!("icons/{icon}.svg")))
                .size(ui(16.))
                .text_color(theme.muted)
                .group_hover(name, move |s| s.text_color(text)),
        )
}

/// Shows, along the window's edges, which way each one drags.
fn edge_cursors() -> impl IntoElement {
    canvas(
        |_, window, _| {
            let size = window.window_bounds().get_bounds().size;
            window.insert_hitbox(
                Bounds::new(point(px(0.), px(0.)), size),
                HitboxBehavior::Normal,
            )
        },
        |_, hitbox, window, _| {
            let size = window.window_bounds().get_bounds().size;
            let Some(edge) = edge_at(window.mouse_position(), size) else {
                return;
            };
            let cursor = match edge {
                ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
                ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
                ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
                ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
            };
            window.set_cursor_style(cursor, &hitbox);
        },
    )
    .absolute()
    .size_full()
}

fn edge_at(at: Point<Pixels>, size: Size<Pixels>) -> Option<ResizeEdge> {
    let (left, right) = (at.x < EDGE, at.x > size.width - EDGE);
    let (top, bottom) = (at.y < EDGE, at.y > size.height - EDGE);
    Some(match (top, bottom, left, right) {
        (true, _, true, _) => ResizeEdge::TopLeft,
        (true, _, _, true) => ResizeEdge::TopRight,
        (_, true, true, _) => ResizeEdge::BottomLeft,
        (_, true, _, true) => ResizeEdge::BottomRight,
        (true, ..) => ResizeEdge::Top,
        (_, true, ..) => ResizeEdge::Bottom,
        (_, _, true, _) => ResizeEdge::Left,
        (_, _, _, true) => ResizeEdge::Right,
        _ => return None,
    })
}
