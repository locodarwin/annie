//! What a screen reader is told: text with a cursor in it, and what is said by itself.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::accesskit::{Live, Node, NodeId, Rect, TextPosition, TextSelection};
use gpui::{
    A11ySubtreeBuilder, Bounds, Div, Pixels, Role, SharedString, Stateful, Window, prelude::*,
};

use crate::buffer::Selection;
use crate::unicode;

/// The most letters in a run: the places of its words are kept in bytes.
const MOST: usize = 200;

/// A line of a text, with what ends it.
pub struct Line {
    pub number: usize,
    /// Where it starts in the text.
    pub at: usize,
    pub text: String,
    pub area: Option<Bounds<Pixels>>,
}

struct Run {
    id: NodeId,
    at: usize,
    /// How long each of its letters is.
    letters: Vec<u8>,
}

/// What was told last, to find a place again that is asked for.
#[derive(Clone, Default)]
pub struct Told(Rc<RefCell<Vec<Run>>>);

impl Told {
    /// The place in the text that a screen reader means.
    fn at(&self, place: &TextPosition) -> Option<usize> {
        let runs = self.0.borrow();
        let run = runs.iter().find(|run| run.id == place.node)?;
        let before = run.letters.iter().take(place.character_index);
        Some(run.at + before.map(|len| *len as usize).sum::<usize>())
    }

    pub fn selection(&self, asked: &TextSelection) -> Option<Selection> {
        Some(Selection {
            anchor: self.at(&asked.anchor)?,
            head: self.at(&asked.focus)?,
        })
    }
}

/// Where words start: after a space, and where letters meet signs.
fn starts(letters: &[&str]) -> Vec<u8> {
    let kind = |letter: &str| match letter.chars().next() {
        Some(c) if c.is_whitespace() => 0,
        Some(c) if c.is_alphanumeric() || c == '_' => 1,
        _ => 2,
    };
    let mut starts = Vec::new();
    let mut before = 0;
    for (i, letter) in letters.iter().enumerate() {
        let now = kind(letter);
        if now != 0 && now != before {
            starts.push(i as u8);
        }
        before = now;
    }
    starts
}

fn rect(area: Bounds<Pixels>, scale: f32) -> Rect {
    let at = |p: Pixels| (f32::from(p) * scale) as f64;
    Rect {
        x0: at(area.left()),
        y0: at(area.top()),
        x1: at(area.right()),
        y1: at(area.bottom()),
    }
}

/// Tells of lines of a text and of what is selected. The lines are in order, and what is
/// selected is in them.
pub fn tell(
    lines: &[Line],
    selection: Selection,
    scale: f32,
    told: &Told,
    to: &mut A11ySubtreeBuilder,
) {
    let mut runs: Vec<Run> = Vec::new();
    for line in lines {
        let mut letters = Vec::new();
        let mut at = 0;
        while at < line.text.len() {
            let mut next = unicode::next(&line.text, at);
            if line.text[at..].starts_with("\r\n") {
                next = at + 2;
            }
            // So many marks on one letter are no letter any more.
            if next - at > u8::MAX as usize {
                next = line.text.floor_char_boundary(at + u8::MAX as usize);
            }
            letters.push(&line.text[at..next]);
            at = next;
        }
        let mut parts: Vec<&[&str]> = letters.chunks(MOST).collect();
        if parts.is_empty() {
            parts.push(&[]);
        }
        let id = |part: usize| (line.number, part);
        let ids: Vec<NodeId> = (0..parts.len())
            .map(|part| to.synthetic_node_id(id(part)))
            .collect();
        let mut at = line.at;
        for (i, part) in parts.iter().enumerate() {
            let mut node = Node::new(Role::TextRun);
            let text: String = part.concat();
            let long: Vec<u8> = part.iter().map(|letter| letter.len() as u8).collect();
            node.set_character_lengths(long.clone());
            node.set_word_starts(starts(part));
            if let Some(area) = line.area {
                node.set_bounds(rect(area, scale));
            }
            if i > 0 {
                node.set_previous_on_line(ids[i - 1]);
            }
            if let Some(next) = ids.get(i + 1) {
                node.set_next_on_line(*next);
            }
            let len = text.len();
            node.set_value(text);
            to.push_child(ids[i], node);
            runs.push(Run {
                id: ids[i],
                at,
                letters: long,
            });
            at += len;
        }
    }
    let place = |offset: usize| {
        let run = runs.partition_point(|run| run.at <= offset);
        let run = &runs[run.saturating_sub(1)];
        let mut at = run.at;
        let before = run.letters.iter().take_while(|len| {
            at += **len as usize;
            at <= offset
        });
        TextPosition {
            node: run.id,
            character_index: before.count(),
        }
    };
    if !runs.is_empty() {
        to.parent_node().set_text_selection(TextSelection {
            anchor: place(selection.anchor),
            focus: place(selection.head),
        });
    }
    *told.0.borrow_mut() = runs;
}

/// One of the choices that are offered while something is typed: what it says, which one
/// it is, and of how many.
#[derive(Clone)]
pub struct Offer {
    pub said: SharedString,
    pub at: usize,
    pub count: usize,
}

/// Tells of the choice that Enter takes, while the cursor stays in the text.
pub fn offer(offer: Option<Offer>, to: &mut A11ySubtreeBuilder) {
    let Some(offer) = offer else { return };
    let id = to.synthetic_node_id("offer");
    let mut node = Node::new(Role::ListBoxOption);
    node.set_label(offer.said.to_string());
    node.set_selected(true);
    // Counted from nothing here, and from one by what tells it.
    node.set_position_in_set(offer.at);
    node.set_size_of_set(offer.count);
    if to.push_child(id, node) {
        to.parent_node().set_active_descendant(id);
    }
}

/// A piece of a page that is only read.
pub struct Piece {
    pub at: usize,
    /// The level, if it is a heading.
    pub heading: Option<u8>,
    pub text: String,
    pub area: Option<Bounds<Pixels>>,
}

pub fn page(pieces: &[Piece], scale: f32, to: &mut A11ySubtreeBuilder) {
    for piece in pieces {
        let mut node = match piece.heading {
            Some(level) => {
                let mut node = Node::new(Role::Heading);
                node.set_level(level as usize);
                node.set_label(piece.text.clone());
                node
            }
            None => {
                let mut node = Node::new(Role::Label);
                node.set_value(piece.text.clone());
                node
            }
        };
        if let Some(area) = piece.area {
            node.set_bounds(rect(area, scale));
        }
        let id = to.synthetic_node_id(("piece", piece.at));
        to.push_child(id, node);
    }
}

/// Something that is said when it comes or changes, without being gone to.
pub fn aloud(it: Stateful<Div>, said: impl Into<SharedString>) -> Stateful<Div> {
    let said = said.into();
    let live = !said.is_empty();
    it.role(Role::Status)
        .aria_label(said)
        .a11y_synthetic_children(move |to| {
            if live {
                to.parent_node().set_live(Live::Polite);
            }
        })
}

/// Something with a name and a role.
pub fn called(it: Stateful<Div>, role: Role, name: impl Into<SharedString>) -> Stateful<Div> {
    it.role(role).aria_label(name)
}

/// Whether anyone listens, and what is told is worth working out.
pub fn is_heard(window: &Window) -> bool {
    window.is_a11y_active()
}
