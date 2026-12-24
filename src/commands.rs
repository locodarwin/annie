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
    NewWindow "new-window" "New window" ["ctrl-shift-n"]
    Open "open" "Open…" ["ctrl-o"]
    OpenFolder "open-folder" "Open folder…" ["ctrl-shift-o"]
    Recent "recent" "Open recent…" ["ctrl-r"]
    Save "save" "Save" ["ctrl-s"]
    SaveAs "save-as" "Save as…" ["ctrl-shift-s"]
    SaveAll "save-all" "Save all" ["ctrl-alt-s"]
    Autosave "autosave" "Save by itself" []
    Close "close" "Close" ["ctrl-w"]
    CloseOthers "close-others" "Close others" []
    Reopen "reopen" "Reopen closed file" ["ctrl-shift-t"]
    CloseWindow "close-window" "Close window" []
    Quit "quit" "Quit" ["ctrl-q"]
    ForgetSession "forget-session" "Forget the session" []

    NextTab "next-tab" "Next tab" ["ctrl-tab", "ctrl-pagedown"]
    PreviousTab "previous-tab" "Previous tab" ["ctrl-shift-tab", "ctrl-pageup"]
    TabLeft "tab-left" "Move tab left" ["ctrl-shift-pageup"]
    TabRight "tab-right" "Move tab right" ["ctrl-shift-pagedown"]
    PinTab "pin-tab" "Pin tab" []
    SplitRight "split-right" "Split right" ["ctrl-\\"]
    SplitDown "split-down" "Split down" ["ctrl-shift-\\", "ctrl-|"]
    NextPane "next-pane" "Next pane" ["f6"]
    PreviousPane "previous-pane" "Previous pane" ["shift-f6"]
    EvenPanes "even-panes" "Make panes even" []
    OnlyPane "only-pane" "Keep one pane" []
    Files "files" "Files panel" ["ctrl-shift-e"]
    Rename "rename" "Rename" ["f2"]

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

pub fn info(command: Command) -> &'static Info {
    let info = ALL.iter().find(|info| info.command == command);
    info.expect("every command is in the table")
}

pub fn name(command: Command) -> &'static str {
    info(command).name
}

pub fn named(name: &str) -> Option<Command> {
    let info = ALL.iter().find(|info| info.name == name);
    info.map(|info| info.command)
}

/// A command's first key, as people write it: `Ctrl+Shift+S`.
pub fn keys(command: Command) -> String {
    let Some(keys) = info(command).keys.first() else {
        return String::new();
    };
    let mut out = String::new();
    let mut rest = *keys;
    while let Some((held, after)) = rest.split_once('-').filter(|(_, after)| !after.is_empty()) {
        let held = match held {
            "ctrl" => "Ctrl",
            "shift" => "Shift",
            "alt" => "Alt",
            other => other,
        };
        out += held;
        out.push('+');
        rest = after;
    }
    let key = match rest {
        "pageup" => "Page Up".into(),
        "pagedown" => "Page Down".into(),
        key => key[..1].to_uppercase() + &key[1..],
    };
    out + &key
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
