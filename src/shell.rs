//! The window: its title bar, its buttons and its edges, around whatever it holds. annie
//! draws these itself, so that they take the theme's colors, except where the desktop
//! insists on its own.

use gpui::{
    AnyElement, App, Bounds, BoxShadow, CursorStyle, Decorations, HitboxBehavior, MouseButton,
    Pixels, Point, ResizeEdge, Role, SharedString, Size, Window, WindowControlArea, black, canvas,
    div, point, prelude::*, px, svg,
};

use crate::commands::{Command, Run};
use crate::theme::{Theme, ui};

const TITLE_BAR: f32 = 38.;
/// The room around the window that its shadow falls on and its edges are dragged by.
const EDGE: Pixels = px(12.);
const CORNER: Pixels = px(10.);

/// `tabs` is whether the title is needed even under a title bar of the desktop's own, and
/// `bare` whether there is only the page.
pub fn shell(
    left: AnyElement,
    title: AnyElement,
    tabs: bool,
    bare: bool,
    page: AnyElement,
    window: &mut Window,
    cx: &App,
) -> AnyElement {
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
            // Windows leaves the title bar to annie; a Linux desktop that draws its own
            // has one above this already.
            return framed([false; 4])
                .when(cfg!(windows) || tabs, |d| {
                    d.child(title_bar(left, title, cfg!(windows), window, cx))
                })
                .child(div().flex_1().min_h_0().child(page))
                .into_any_element();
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
                .child(title_bar(left, title, true, window, cx))
                .child(div().flex_1().min_h_0().child(page)),
        )
        .into_any_element()
}

fn title_bar(
    left: AnyElement,
    title: AnyElement,
    buttons: bool,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.global::<Theme>();
    let controls = window.window_controls();
    let (grow, grow_icon) = match window.is_maximized() {
        true => ("Restore", "restore"),
        false => ("Maximize", "maximize"),
    };
    div()
        .id("title-bar")
        .h(ui(TITLE_BAR))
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
        // As wide as the buttons, so that the title is in the middle of the window.
        .child(div().w(ui(120.)).flex_none().child(left))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .justify_center()
                .child(title),
        )
        .child(
            div()
                .w(ui(120.))
                .h_full()
                .flex_none()
                .flex()
                .justify_end()
                .items_center()
                .pr(ui(6.))
                .when(buttons && controls.minimize, |d| {
                    d.child(button(
                        "Minimize",
                        "minimize",
                        WindowControlArea::Min,
                        theme,
                        |w, _| w.minimize_window(),
                    ))
                })
                .when(buttons && controls.maximize, |d| {
                    d.child(button(
                        grow,
                        grow_icon,
                        WindowControlArea::Max,
                        theme,
                        |w, _| w.zoom_window(),
                    ))
                })
                .when(buttons, |d| {
                    d.child(button(
                        "Close",
                        "close",
                        WindowControlArea::Close,
                        theme,
                        |w, cx| w.dispatch_action(Box::new(Run(Command::CloseWindow)), cx),
                    ))
                }),
        )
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
