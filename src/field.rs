//! One line of text to type in: a name, or something to look for.

use std::ops::Range;

use gpui::accesskit::ActionData;
use gpui::{
    AccessibleAction, App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Element,
    ElementId, ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Role, ShapedLine, SharedString,
    Style, TextAlign, UTF16Selection, Window, div, fill, point, prelude::*, px, relative, size,
};

use crate::buffer::Selection;
use crate::commands::{Command, Run};
use crate::spoken::{self, Line, Offer, Told};
use crate::text::{Look, shape};
use crate::theme::Theme;
use crate::unicode;

/// Its text is another.
pub struct Changed;

impl EventEmitter<Changed> for Field {}

pub struct Field {
    text: String,
    selection: Selection,
    marked: Option<Range<usize>>,
    hint: SharedString,
    focus: FocusHandle,
    size: Pixels,
    /// How far it is scrolled, when the text is longer than the room.
    aside: Pixels,
    bounds: Bounds<Pixels>,
    line: Option<ShapedLine>,
    dragging: bool,
    /// The choice below it that Enter takes, for a screen reader.
    offer: Option<Offer>,
    told: Told,
}

impl Field {
    pub fn new(
        text: &str,
        hint: impl Into<SharedString>,
        size: f32,
        cx: &mut Context<Self>,
    ) -> Self {
        Field {
            text: text.to_owned(),
            selection: Selection {
                anchor: 0,
                head: text.len(),
            },
            marked: None,
            hint: hint.into(),
            focus: cx.focus_handle(),
            size: px(size),
            aside: px(0.),
            bounds: Bounds::default(),
            line: None,
            dragging: false,
            offer: None,
            told: Told::default(),
        }
    }

    pub fn offer(&mut self, offer: Option<Offer>, cx: &mut Context<Self>) {
        self.offer = offer;
        cx.notify();
    }

    pub fn hint(&self) -> SharedString {
        self.hint.clone()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set(&mut self, text: String, cx: &mut Context<Self>) {
        if text != self.text {
            self.replace(0..self.text.len(), &text, cx);
        }
    }

    pub fn select(&mut self, range: Range<usize>) {
        self.selection = Selection {
            anchor: range.start,
            head: range.end,
        };
    }

    fn replace(&mut self, range: Range<usize>, new: &str, cx: &mut Context<Self>) {
        let new = new.replace(['\n', '\r', '\t'], " ");
        self.text.replace_range(range.clone(), &new);
        self.selection = Selection::at(range.start + new.len());
        self.marked = None;
        cx.emit(Changed);
        cx.notify();
    }

    fn go(&mut self, to: usize, extend: bool) {
        let anchor = if extend { self.selection.anchor } else { to };
        self.selection = Selection { anchor, head: to };
    }

    fn run(&mut self, command: Command, cx: &mut Context<Self>) -> bool {
        use Command::*;
        let Selection { head, .. } = self.selection;
        let range = self.selection.range();
        let text = &self.text;
        let (left, right) = (unicode::prev(text, head), unicode::next(text, head));
        let word_left = unicode::word_start(text, head);
        let word_right = unicode::word_end(text, head);
        let end = text.len();
        match command {
            Left if !range.is_empty() => self.go(range.start, false),
            Right if !range.is_empty() => self.go(range.end, false),
            Left | SelectLeft => self.go(left, command == SelectLeft),
            Right | SelectRight => self.go(right, command == SelectRight),
            WordLeft | SelectWordLeft => self.go(word_left, command == SelectWordLeft),
            WordRight | SelectWordRight => self.go(word_right, command == SelectWordRight),
            LineStart | SelectLineStart => self.go(0, command == SelectLineStart),
            LineEnd | SelectLineEnd => self.go(end, command == SelectLineEnd),
            SelectAll => self.select(0..end),
            Backspace | Delete | BackspaceWord | DeleteWord => {
                let gone = match command {
                    _ if !range.is_empty() => range,
                    Backspace => left..head,
                    Delete => head..right,
                    BackspaceWord => word_left..head,
                    _ => head..word_right,
                };
                if !gone.is_empty() {
                    self.replace(gone, "", cx);
                }
            }
            // With nothing to copy it is the owner's.
            Copy if range.is_empty() => return false,
            Copy | Cut => {
                if !range.is_empty() {
                    let chosen = self.text[range.clone()].to_owned();
                    cx.write_to_clipboard(ClipboardItem::new_string(chosen));
                    if command == Cut {
                        self.replace(range, "", cx);
                    }
                }
            }
            Paste => {
                if let Some(new) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.replace(range, new.trim_end_matches(['\n', '\r']), cx);
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    fn hit(&self, at: Point<Pixels>) -> usize {
        let x = at.x - self.bounds.left() + self.aside;
        let line = self.line.as_ref().filter(|_| !self.text.is_empty());
        line.map_or(0, |line| line.closest_index_for_x(x))
            .min(self.text.len())
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let at = self.hit(event.position);
        match event.click_count {
            1 => {
                self.go(at, event.modifiers.shift);
                self.dragging = true;
            }
            2 => self.select(unicode::word_at(&self.text, at)),
            _ => self.select(0..self.text.len()),
        }
        cx.notify();
    }

    fn bytes(&self, range: &Range<usize>) -> Range<usize> {
        let place = |units: usize| {
            let mut left = units;
            let found = self.text.char_indices().find(|(_, c)| {
                let done = left == 0;
                left = left.saturating_sub(c.len_utf16());
                done
            });
            found.map_or(self.text.len(), |(i, _)| i)
        };
        place(range.start)..place(range.end)
    }

    fn units(&self, range: &Range<usize>) -> Range<usize> {
        let count = |at: usize| self.text[..at].encode_utf16().count();
        count(range.start)..count(range.end)
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.bytes(&range);
        *actual = Some(self.units(&range));
        Some(self.text[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.units(&self.selection.range()),
            reversed: self.selection.head < self.selection.anchor,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select(self.bytes(&range));
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.units(&(0..self.text.len())).end)
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.units(range))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|range| self.bytes(&range))
            .or(self.marked.take())
            .unwrap_or(self.selection.range());
        self.replace(range, new, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|range| self.bytes(&range))
            .or(self.marked.take())
            .unwrap_or(self.selection.range());
        let start = range.start;
        self.replace(range, new, cx);
        self.marked = (!new.is_empty()).then_some(start..self.selection.head);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let at = self.bytes(&range).start;
        let x = self.line.as_ref()?.x_for_index(at) - self.aside;
        let origin = self.bounds.origin + point(x, px(0.));
        Some(Bounds::new(origin, size(px(1.), self.bounds.size.height)))
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range, bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let at = self.hit(at);
        Some(self.units(&(0..at)).end)
    }
}

impl Focusable for Field {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Field {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let role = match self.offer {
            Some(_) => Role::EditableComboBox,
            None => Role::TextInput,
        };
        let mut field = div().id("field").role(role).aria_label(self.hint.clone());
        if spoken::is_heard(window) {
            let line = Line {
                number: 0,
                at: 0,
                text: self.text.clone(),
                area: Some(self.bounds),
            };
            let (told, offer) = (self.told.clone(), self.offer.clone());
            let (selection, scale) = (self.selection, window.scale_factor());
            let this = cx.entity().downgrade();
            field = field
                .aria_value(self.text.clone())
                .a11y_synthetic_children(move |to| {
                    spoken::tell(&[line], selection, scale, &told, to);
                    spoken::offer(offer, to);
                })
                .on_a11y_action(AccessibleAction::SetTextSelection, {
                    let this = this.clone();
                    move |data, _, cx| {
                        let Some(ActionData::SetTextSelection(asked)) = data else {
                            return;
                        };
                        let _ = this.update(cx, |this, cx| {
                            this.selection = this.told.selection(asked).unwrap_or(this.selection);
                            cx.notify();
                        });
                    }
                })
                .on_a11y_action(AccessibleAction::SetValue, move |data, _, cx| {
                    if let Some(ActionData::Value(new)) = data {
                        let _ = this.update(cx, |this, cx| this.set(new.to_string(), cx));
                    }
                });
        }
        field
            .w_full()
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, Run(command): &Run, _, cx| {
                if !this.run(*command, cx) {
                    cx.propagate();
                }
            }))
            .child(Text(cx.entity()))
    }
}

/// Its text, which has to be laid out before the cursor can be placed in it.
struct Text(Entity<Field>);

impl Element for Text {
    type RequestLayoutState = ();
    type PrepaintState = (ShapedLine, Hitbox);

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = (self.0.read(cx).size * 1.5).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> (ShapedLine, Hitbox) {
        let theme = cx.global::<Theme>();
        let (ink, muted) = (theme.text, theme.muted);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let line = self.0.update(cx, |field, _| {
            let empty = field.text.is_empty();
            let text = match empty {
                true => field.hint.clone(),
                false => field.text.clone().into(),
            };
            let look = Look {
                font: gpui::font("Inter"),
                size: field.size,
                color: if empty { muted.opacity(0.8) } else { ink },
                back: None,
                underline: None,
                strike: false,
                raise: px(0.),
            };
            let line = shape(text, &look, window);
            let at = match empty {
                true => px(0.),
                false => line.x_for_index(field.selection.head),
            };
            let room = bounds.size.width - px(2.);
            field.aside = field.aside.min(at).max(at - room);
            let most = (line.width - room).max(px(0.));
            field.aside = field.aside.clamp(px(0.), most);
            field.bounds = bounds;
            field.line = Some(line.clone());
            line
        });
        (line, hitbox)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (line, hitbox): &mut (ShapedLine, Hitbox),
        window: &mut Window,
        cx: &mut App,
    ) {
        let field = self.0.read(cx);
        let focus = field.focus.clone();
        let (range, head, aside) = (field.selection.range(), field.selection.head, field.aside);
        let marked = field.marked.clone();
        let empty = field.text.is_empty();
        let theme = cx.global::<Theme>();
        let (accent, back) = (theme.accent, theme.selection);
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        window.set_cursor_style(CursorStyle::IBeam, hitbox);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let origin = bounds.origin - point(aside, px(0.));
            let place = |at: usize| if empty { px(0.) } else { line.x_for_index(at) };
            let area = |from: usize, to: usize| {
                let (from, to) = (place(from), place(to));
                Bounds::new(
                    origin + point(from, px(0.)),
                    size(to - from, bounds.size.height),
                )
            };
            if !range.is_empty() {
                window.paint_quad(fill(area(range.start, range.end), back));
            }
            if let Some(marked) = marked {
                let mut under = area(marked.start, marked.end);
                under.origin.y = under.bottom() - px(1.);
                under.size.height = px(1.);
                window.paint_quad(fill(under, accent));
            }
            let _ = line.paint(
                origin,
                bounds.size.height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
            if focus.is_focused(window) {
                let mut at = area(head, head);
                at.size.width = px(1.5);
                window.paint_quad(fill(at, accent));
            }
        });

        let (field, hitbox) = (self.0.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase.bubble() && event.button == MouseButton::Left && hitbox.is_hovered(window) {
                field.update(cx, |field, cx| field.mouse_down(event, window, cx));
            }
        });
        if !self.0.read(cx).dragging {
            return;
        }
        let field = self.0.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, _, _, cx| {
            field.update(cx, |field, cx| {
                field.go(field.hit(event.position), true);
                cx.notify();
            });
        });
        let field = self.0.clone();
        window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
            field.update(cx, |field, cx| {
                field.dragging = false;
                cx.notify();
            });
        });
    }
}
