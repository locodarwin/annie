//! Everything annie can be told to do, in one table: what it is called, and its keys.

use gpui::{Action, App, KeyBinding};

/// Runs a command. The only action there is, so that keys, menus and the palette all say
/// the same thing.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = annie, no_json)]
pub struct Run(pub Command);

pub struct Info {
    pub command: Command,
    /// Its name in the settings file.
    pub name: &'static str,
    pub title: &'static str,
    pub keys: &'static [&'static str],
}

macro_rules! commands {
    ($($command:ident $name:literal $title:literal [$($key:literal),*])*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
        pub enum Command { $($command),* }
        pub const ALL: &[Info] = &[$(Info {
            command: Command::$command,
            name: $name,
            title: $title,
            keys: &[$($key),*],
        }),*];
    };
}

commands! {
    New "new" "New file" ["ctrl-n", "ctrl-t"]
    Open "open" "Open…" ["ctrl-o"]
    Save "save" "Save" ["ctrl-s"]
    SaveAs "save-as" "Save as…" ["ctrl-shift-s"]
    SaveAll "save-all" "Save all" ["ctrl-alt-s"]
    Close "close" "Close" ["ctrl-w"]
    NextTab "next-tab" "Next tab" ["ctrl-tab", "ctrl-pagedown"]
    PreviousTab "previous-tab" "Previous tab" ["ctrl-shift-tab", "ctrl-pageup"]
    Quit "quit" "Quit" ["ctrl-q"]

    Undo "undo" "Undo" ["ctrl-z"]
    Redo "redo" "Redo" ["ctrl-shift-z", "ctrl-y"]
    Cut "cut" "Cut" ["ctrl-x", "shift-delete"]
    Copy "copy" "Copy" ["ctrl-c", "ctrl-insert"]
    Paste "paste" "Paste" ["ctrl-v", "shift-insert"]
    SelectAll "select-all" "Select all" ["ctrl-a"]
    SelectLine "select-line" "Select line" ["ctrl-l"]
    DeleteLine "delete-line" "Delete line" ["ctrl-shift-k"]

    Live "live" "Live editing" ["alt-1"]
    Preview "preview" "Live preview" ["alt-2"]
    Source "source" "Source" ["alt-3"]
    Reading "reading" "Reading" ["alt-4"]
    NextMode "next-mode" "Next way of showing the document" ["ctrl-e"]
    Bold "bold" "Bold" ["ctrl-b"]
    Italic "italic" "Italic" ["ctrl-i"]
    Code "code" "Code" ["ctrl-`"]
    Strike "strike" "Strikethrough" ["ctrl-shift-x"]
    Link "link" "Link" ["ctrl-k"]
    Paragraph "paragraph" "Plain paragraph" ["ctrl-0"]
    Heading1 "heading-1" "Heading 1" ["ctrl-1"]
    Heading2 "heading-2" "Heading 2" ["ctrl-2"]
    Heading3 "heading-3" "Heading 3" ["ctrl-3"]
    Heading4 "heading-4" "Heading 4" ["ctrl-4"]
    Heading5 "heading-5" "Heading 5" ["ctrl-5"]
    Heading6 "heading-6" "Heading 6" ["ctrl-6"]

    Wrap "wrap" "Wrap long lines" ["alt-z"]
    NextTheme "next-theme" "Next theme" ["f8"]
    PreviousTheme "previous-theme" "Previous theme" ["shift-f8"]

    Left "left" "Move left" ["left"]
    Right "right" "Move right" ["right"]
    Up "up" "Move up" ["up"]
    Down "down" "Move down" ["down"]
    WordLeft "word-left" "Move a word left" ["ctrl-left"]
    WordRight "word-right" "Move a word right" ["ctrl-right"]
    LineStart "line-start" "Go to the start of the line" ["home"]
    LineEnd "line-end" "Go to the end of the line" ["end"]
    PageUp "page-up" "Move a page up" ["pageup"]
    PageDown "page-down" "Move a page down" ["pagedown"]
    Top "top" "Go to the start" ["ctrl-home"]
    Bottom "bottom" "Go to the end" ["ctrl-end"]
    SelectLeft "select-left" "Select left" ["shift-left"]
    SelectRight "select-right" "Select right" ["shift-right"]
    SelectUp "select-up" "Select up" ["shift-up"]
    SelectDown "select-down" "Select down" ["shift-down"]
    SelectWordLeft "select-word-left" "Select a word left" ["ctrl-shift-left"]
    SelectWordRight "select-word-right" "Select a word right" ["ctrl-shift-right"]
    SelectLineStart "select-line-start" "Select to the start of the line" ["shift-home"]
    SelectLineEnd "select-line-end" "Select to the end of the line" ["shift-end"]
    SelectPageUp "select-page-up" "Select a page up" ["shift-pageup"]
    SelectPageDown "select-page-down" "Select a page down" ["shift-pagedown"]
    SelectTop "select-top" "Select to the start" ["ctrl-shift-home"]
    SelectBottom "select-bottom" "Select to the end" ["ctrl-shift-end"]
    ScrollUp "scroll-up" "Scroll up" ["ctrl-up"]
    ScrollDown "scroll-down" "Scroll down" ["ctrl-down"]

    Newline "newline" "New line" ["enter"]
    LineBreak "line-break" "New line in the same paragraph" ["shift-enter"]
    JumpNote "jump-note" "Go between a footnote and its text" ["alt-n"]
    Tick "tick" "Tick a checkbox" ["ctrl-enter"]
    Indent "indent" "Indent" ["tab"]
    Outdent "outdent" "Outdent" ["shift-tab"]
    Backspace "backspace" "Delete back" ["backspace", "shift-backspace"]
    Delete "delete" "Delete" ["delete"]
    BackspaceWord "backspace-word" "Delete a word back" ["ctrl-backspace"]
    DeleteWord "delete-word" "Delete a word" ["ctrl-delete"]
}

pub fn bind(cx: &mut App) {
    let keys = ALL.iter().flat_map(|info| {
        let run = Run(info.command);
        info.keys
            .iter()
            .map(move |key| KeyBinding::new(key, run.clone(), Some("Annie")))
    });
    cx.bind_keys(keys);
}
