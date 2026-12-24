//! What the user can choose.

use gpui::Global;

#[derive(Clone, Default)]
pub struct Settings {
    /// Saves by itself when typing pauses, and when the window is left.
    pub autosave: bool,
}

impl Global for Settings {}
