//! The panel in which a theme's colors are changed, with the page beside it in them. What
//! changes goes into the theme's file, as if it was written there.

use std::path::PathBuf;
use std::time::Duration;

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, Hsla, Rgba, Role,
    SharedString, Task, Window, div, linear_color_stop, linear_gradient, prelude::*,
};

use super::{TINTS, Theme, ui};
use crate::commands::Run;
use crate::controls::{button, pad, pressable, tabbed};
use crate::field::{Changed, Field};
use crate::lang::{say, text, word};
use crate::settings;

pub enum Event {
    /// The theme on the screen has other colors.
    Changed,
    /// The file is made or has changed, and its theme is to be the one in use.
    Saved(Result<String, String>),
    Open(PathBuf),
    Closed,
}

/// The colors by their names in the file, and what they are here.
const PARTS: &[(&str, &[(&str, &str)])] = &[
    (
        text!("Page"),
        &[
            ("background", text!("Page")),
            ("foreground", text!("Text")),
            ("quiet-text", text!("Quiet text")),
            ("accent", text!("Links and accents")),
            ("selection", text!("Selected text")),
            ("panel", text!("Panels and code")),
            ("line", text!("Lines")),
            ("hover", text!("Under the pointer")),
        ],
    ),
    (
        text!("Palette"),
        &[
            ("red", text!("Red")),
            ("orange", text!("Orange")),
            ("yellow", text!("Yellow")),
            ("green", text!("Green")),
            ("cyan", text!("Cyan")),
            ("blue", text!("Blue")),
            ("magenta", text!("Magenta")),
        ],
    ),
    (
        text!("Code"),
        &[
            ("code-comment", text!("Comments")),
            ("code-string", text!("Text in quotes")),
            ("code-number", text!("Numbers")),
            ("code-keyword", text!("Keywords")),
            ("code-type", text!("Types")),
            ("code-function", text!("Functions")),
            ("code-key", text!("Keys and fields")),
            ("code-meta", text!("Attributes")),
            ("code-added", text!("Added lines")),
            ("code-removed", text!("Removed lines")),
        ],
    ),
];

pub struct Colors {
    focus: FocusHandle,
    /// The theme's name, and its file's text.
    name: String,
    text: String,
    /// It has no file yet, and gets one with the first change.
    new: bool,
    chosen: Option<&'static str>,
    /// The chosen color as hue, saturation and value, each to 1. A gray keeps its hue here.
    color: [f32; 3],
    hex: Entity<Field>,
    /// Writes the file, a while after the last change.
    saving: Option<Task<()>>,
}

impl EventEmitter<Event> for Colors {}

impl Focusable for Colors {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn path(name: &str) -> Option<PathBuf> {
    Some(super::folder()?.join(format!("{name}.toml")))
}

impl Colors {
    /// Edits the theme in use if it is the user's own, or a new one that is based on it.
    pub fn new(cx: &mut Context<Self>) -> Self {
        let own = settings::theme_name(cx);
        let file = own.as_deref().and_then(path);
        let text = file.and_then(|path| std::fs::read_to_string(path).ok());
        let (name, text, new) = match (own, text) {
            (Some(name), Some(text)) => (name, text, false),
            (own, _) => {
                let text = match &own {
                    Some(name) => format!("based-on = \"{name}\"\n"),
                    None => super::omarchy_current().unwrap_or_default(),
                };
                let base = own.unwrap_or("omarchy".into());
                let names = super::names();
                let free = |n: usize| match n {
                    1 => format!("my-{base}"),
                    n => format!("my-{base}-{n}"),
                };
                let name = (1..).map(free).find(|name| !names.contains(name));
                (name.unwrap_or_default(), text, true)
            }
        };
        let hex = cx.new(|cx| Field::new("", "#000000", 12.5, cx));
        cx.subscribe(&hex, |this, field, _: &Changed, cx| {
            let typed = field.read(cx).text().trim().to_owned();
            let typed = format!("#{}", typed.trim_start_matches('#'));
            if let Some(color) = super::hex(&typed)
                && typed != written(this.color)
            {
                this.color = parts(color);
                this.change(cx);
            }
        })
        .detach();
        Colors {
            focus: cx.focus_handle(),
            name,
            text,
            new,
            chosen: None,
            color: [0.; 3],
            hex,
            saving: None,
        }
    }

    /// Whether the file itself has this color, and it isn't from the theme below.
    fn given(&self, key: &str) -> bool {
        let named = |entry: Result<(&str, String), String>| entry.is_ok_and(|(k, _)| k == key);
        settings::entries(&self.text).any(|(_, entry)| named(entry))
    }

    /// The words after a color of code: bold, italic.
    fn style(&self, key: &str, cx: &App) -> Option<(bool, bool)> {
        let (_, tone) = TINTS.iter().find(|(k, _)| *k == key)?;
        let (_, bold, italic) = cx.global::<Theme>().look_of(*tone);
        Some((bold, italic))
    }

    fn choose(&mut self, key: &'static str, cx: &mut Context<Self>) {
        self.chosen = (self.chosen != Some(key)).then_some(key);
        self.color = parts(shown(key, cx.global::<Theme>()));
        self.show_hex(cx);
        cx.notify();
    }

    fn show_hex(&mut self, cx: &mut Context<Self>) {
        let text = written(self.color);
        self.hex.update(cx, |field, cx| field.set(text, cx));
    }

    /// Takes the chosen color into the theme.
    fn change(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.chosen else { return };
        let look = self.style(key, cx).unwrap_or_default();
        self.write(key, look, cx);
    }

    fn write(&mut self, key: &str, (bold, italic): (bool, bool), cx: &mut Context<Self>) {
        let mut value = written(self.color);
        value += if bold { " bold" } else { "" };
        value += if italic { " italic" } else { "" };
        self.text = settings::with(&self.text, key, &value);
        self.apply(cx);
    }

    /// Goes back to the color of the theme that this one is based on.
    fn forget(&mut self, key: &str, cx: &mut Context<Self>) {
        let named = |line: &&str| {
            let line = line.trim_start();
            !line.split_once('=').is_some_and(|(k, _)| k.trim() == key)
        };
        let lines: Vec<&str> = self.text.lines().filter(named).collect();
        self.text = lines.join("\n") + "\n";
        self.apply(cx);
        self.color = parts(shown(key, cx.global::<Theme>()));
        self.show_hex(cx);
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        settings::show_theme(&self.name, &self.text, cx);
        cx.emit(Event::Changed);
        cx.notify();
        self.saving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(350))
                .await;
            let _ = this.update(cx, |this, cx| this.save(cx));
        }));
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        self.saving = None;
        let made = path(&self.name).ok_or(say!("There is no folder for themes").to_owned());
        let made = made.and_then(|path| {
            let folder = path.parent().map_or(Ok(()), std::fs::create_dir_all);
            folder.map_err(|e| say!("The theme can't be saved: {e}", e))?;
            crate::file::write(&path, self.text.as_bytes())
        });
        let made = made.map(|()| {
            self.new = false;
            self.name.clone()
        });
        cx.emit(Event::Saved(made));
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if self.saving.is_some() {
            self.save(cx);
        }
        cx.emit(Event::Closed);
    }

    // ---- how it looks

    fn picker(&self, key: &'static str, cx: &Context<Self>) -> AnyElement {
        let [hue, saturation, value] = self.color;
        let theme = cx.global::<Theme>();
        let (line, muted, hover, text) = (theme.line, theme.muted, theme.hover, theme.text);
        let clear = |color: Hsla| color.opacity(0.);
        let (white, black) = (gpui::white(), gpui::black());
        let full = Hsla::from(rgb_of([hue, 1., 1.]));
        const HIGH: f32 = 132.;
        let knob = |x: f32, y: f32| {
            div()
                .absolute()
                .left(gpui::relative(x))
                .top(gpui::relative(y))
                .size(ui(12.))
                .mt(ui(-6.))
                .ml(ui(-6.))
                .rounded_full()
                .border_2()
                .border_color(white)
                .shadow_sm()
        };
        let layer = |angle: f32, from: Hsla, to: Hsla| {
            let (from, to) = (linear_color_stop(from, 0.), linear_color_stop(to, 1.));
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .rounded(ui(6.))
                .bg(linear_gradient(angle, from, to))
        };
        let (square, strip) = (cx.entity(), cx.entity());
        let square = div()
            .relative()
            .h(ui(HIGH))
            .rounded(ui(6.))
            .bg(full)
            .child(layer(90., white, clear(white)))
            .child(layer(0., black, clear(black)))
            .child(knob(saturation, 1. - value))
            .child(pad("shade", move |at, _, _, cx| {
                square.update(cx, |this, cx| {
                    this.color = [this.color[0], at.x, 1. - at.y];
                    this.show_hex(cx);
                    this.change(cx);
                })
            }));
        let sixth = |i: usize| {
            let at = |i: usize| Hsla::from(rgb_of([i as f32 / 6., 1., 1.]));
            let stops = (
                linear_color_stop(at(i), 0.),
                linear_color_stop(at(i + 1), 1.),
            );
            div()
                .flex_1()
                .h_full()
                .when(i == 0, |d| d.rounded_l(ui(5.)))
                .when(i == 5, |d| d.rounded_r(ui(5.)))
                .bg(linear_gradient(90., stops.0, stops.1))
        };
        let hues = div()
            .relative()
            .h(ui(12.))
            .child(div().size_full().flex().children((0..6).map(sixth)))
            .child(knob(hue, 0.5))
            .child(pad("hue", move |at, _, _, cx| {
                strip.update(cx, |this, cx| {
                    this.color[0] = at.x.min(0.9999);
                    this.show_hex(cx);
                    this.change(cx);
                })
            }));
        let styled = |name: &'static str, letter: &'static str, on: bool, to: (bool, bool)| {
            let this = cx.entity();
            let it = div()
                .id(name)
                .size(ui(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(ui(6.))
                .when(on, |d| d.bg(text.opacity(0.13)))
                .hover(move |d| d.bg(hover))
                .child(letter);
            pressable(it, Role::Button, name, cx, move |_, cx| {
                this.update(cx, |this, cx| this.write(key, to, cx))
            })
            .aria_toggled(gpui::Toggled::from(on))
        };
        let style = self.style(key, cx).map(|(bold, italic)| {
            div()
                .flex()
                .child(
                    styled(say!("Bold"), "B", bold, (!bold, italic))
                        .font_weight(gpui::FontWeight::BOLD),
                )
                .child(styled(say!("Italic"), "I", italic, (bold, !italic)).italic())
        });
        let back = self.given(key).then(|| {
            let this = cx.entity();
            let it = div()
                .id("back")
                .px(ui(7.))
                .py(ui(4.))
                .rounded(ui(6.))
                .text_color(muted)
                .hover(move |d| d.bg(hover))
                .child(say!("Reset"));
            pressable(
                it,
                Role::Button,
                say!("The color it had"),
                cx,
                move |_, cx| this.update(cx, |this, cx| this.forget(key, cx)),
            )
        });
        div()
            .flex()
            .flex_col()
            .gap(ui(12.))
            .px(ui(8.))
            .pt(ui(8.))
            .pb(ui(12.))
            .child(square)
            .child(hues)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(ui(6.))
                    .child(
                        div()
                            .w(ui(86.))
                            .px(ui(8.))
                            .py(ui(4.))
                            .rounded(ui(6.))
                            .border_1()
                            .border_color(line)
                            .child(self.hex.clone()),
                    )
                    .children(style)
                    .child(div().flex_1())
                    .children(back),
            )
            .into_any_element()
    }

    fn row(&self, key: &'static str, name: &'static str, cx: &Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>();
        let (hover, line, muted) = (theme.hover, theme.line, theme.muted);
        let color = shown(key, theme);
        let chosen = self.chosen == Some(key);
        let value = written(parts(color));
        let this = cx.entity();
        let it = div()
            .id(key)
            .h(ui(32.))
            .px(ui(8.))
            .flex()
            .items_center()
            .gap(ui(10.))
            .rounded(ui(7.))
            .hover(move |d| d.bg(hover))
            .child(
                div()
                    .size(ui(18.))
                    .flex_none()
                    .rounded(ui(5.))
                    .border_1()
                    .border_color(line)
                    .bg(color),
            )
            .child(div().flex_1().min_w_0().truncate().child(name))
            .child(
                div()
                    .text_size(ui(11.5))
                    .text_color(match self.given(key) {
                        true => theme.text,
                        false => muted,
                    })
                    .child(value.clone()),
            );
        let row = pressable(it, Role::Button, name, cx, move |_, cx| {
            this.update(cx, |this, cx| this.choose(key, cx))
        })
        .aria_value(value)
        .aria_expanded(chosen);
        div()
            .child(row)
            .when(chosen, |d| d.child(self.picker(key, cx)))
            .into_any_element()
    }
}

/// The color that something named has in a theme, on its page.
fn shown(key: &str, theme: &Theme) -> Hsla {
    let color = match key {
        "background" => theme.background,
        "foreground" => theme.text,
        "quiet-text" => theme.muted,
        "accent" => theme.accent,
        "selection" => theme.selection,
        "panel" => theme.panel,
        "line" => theme.line,
        "hover" => theme.hover,
        "red" => theme.red,
        "orange" => theme.orange,
        "yellow" => theme.yellow,
        "green" => theme.green,
        "cyan" => theme.cyan,
        "blue" => theme.blue,
        "magenta" => theme.magenta,
        key => match TINTS.iter().find(|(k, _)| *k == key) {
            Some((_, tone)) => theme.look_of(*tone).0,
            None => theme.text,
        },
    };
    theme.background.blend(color)
}

fn parts(color: Hsla) -> [f32; 3] {
    let Rgba { r, g, b, .. } = color.to_rgb();
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let wide = most - least;
    let hue = if wide < 1e-5 {
        0.
    } else if most == r {
        ((g - b) / wide).rem_euclid(6.)
    } else if most == g {
        (b - r) / wide + 2.
    } else {
        (r - g) / wide + 4.
    };
    [hue / 6., if most > 0. { wide / most } else { 0. }, most]
}

fn rgb_of([hue, saturation, value]: [f32; 3]) -> Rgba {
    let part = |n: f32| {
        let k = (n + hue * 6.) % 6.;
        value - value * saturation * k.min(4. - k).clamp(0., 1.)
    };
    Rgba {
        r: part(5.),
        g: part(3.),
        b: part(1.),
        a: 1.,
    }
}

fn written(color: [f32; 3]) -> String {
    let Rgba { r, g, b, .. } = rgb_of(color);
    let part = |v: f32| (v * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", part(r), part(g), part(b))
}

impl Render for Colors {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let (muted, line) = (theme.muted, theme.line);
        let part = |(title, colors): &(&'static str, &'static [(&'static str, &'static str)])| {
            let rows: Vec<_> = colors
                .iter()
                .map(|(key, name)| self.row(key, word(name), cx))
                .collect();
            div()
                .pt(ui(14.))
                .child(
                    div()
                        .px(ui(8.))
                        .pb(ui(4.))
                        .text_size(ui(11.5))
                        .text_color(muted)
                        .child(word(title)),
                )
                .children(rows)
        };
        let parts: Vec<_> = PARTS.iter().map(part).collect();
        let (close, open) = (cx.entity(), cx.entity());
        let said: SharedString = match self.new {
            true => say!(
                "The first change makes a theme of your own, {name}.",
                name = self.name
            )
            .into(),
            false => say!("Changes go into {name}.toml.", name = self.name).into(),
        };
        div()
            .id("colors")
            .role(Role::Group)
            .aria_label(say!("Colors of the theme"))
            .size_full()
            .flex()
            .flex_col()
            .text_size(ui(12.5))
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, Run(command): &Run, window, cx| {
                if !tabbed(*command, window, cx) {
                    cx.propagate();
                }
            }))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.close(cx);
                }
            }))
            .child(
                div()
                    .px(ui(16.))
                    .pt(ui(12.))
                    .child(
                        div()
                            .text_size(ui(14.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(say!("Colors")),
                    )
                    .child(
                        div()
                            .pt(ui(4.))
                            .line_height(ui(18.))
                            .text_color(muted)
                            .child(said),
                    ),
            )
            .child(
                div()
                    .id("all")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(ui(8.))
                    .pb(ui(12.))
                    .children(parts),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(ui(6.))
                    .p(ui(10.))
                    .border_t_1()
                    .border_color(line)
                    .when(!self.new, |d| {
                        d.child(button(say!("Open the file"), false, cx, move |_, cx| {
                            open.update(cx, |this, cx| {
                                cx.emit(Event::Open(path(&this.name).unwrap_or_default()))
                            })
                        }))
                    })
                    .child(button(say!("Done"), true, cx, move |_, cx| {
                        close.update(cx, |this, cx| this.close(cx))
                    })),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_stay_what_they_are() {
        for text in [
            "#000000", "#ffffff", "#b4552d", "#2f6699", "#7f7f7f", "#01fe80", "#ff00ff",
        ] {
            assert_eq!(written(parts(super::super::hex(text).unwrap())), text);
        }
    }
}
