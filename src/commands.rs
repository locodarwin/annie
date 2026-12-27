//! Everything annie can be told to do, in one table: what it is called, and its keys.

use gpui::Action;

use crate::lang::word;

/// Runs a command. The only action there is, so that keys, menus and the palette all say
/// the same thing.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = annie, no_json)]
pub struct Run(pub Command);

pub struct Info {
    pub command: Command,
    /// What it is about.
    pub group: &'static str,
    /// Its name in the settings file.
    pub name: &'static str,
    pub title: &'static str,
    pub keys: &'static [&'static str],
}

impl Info {
    pub fn title(&self) -> &'static str {
        word(self.title)
    }
}

macro_rules! commands {
    ($($group:ident { $($command:ident $name:literal $title:literal [$($key:literal),*])* })*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
        pub enum Command { $($($command),*),* }
        pub const ALL: &[Info] = &[$($(Info {
            command: Command::$command,
            group: stringify!($group),
            name: $name,
            title: $title,
            keys: &[$($key),*],
        }),*),*];
    };
}

commands! {
    File {
        New "new" "New file" ["ctrl-n", "ctrl-t"]
        NewFrom "new-from-template" "New from a template…" ["ctrl-alt-n"]
        NewWindow "new-window" "New window" ["ctrl-shift-n"]
        Open "open" "Open…" ["ctrl-o"]
        OpenFolder "open-folder" "Open folder…" ["ctrl-shift-o"]
        Import "import" "Import…" ["ctrl-alt-i"]
        OpenNamed "open-named" "Open by name…" ["ctrl-p"]
        Recent "recent" "Open recent…" ["ctrl-r"]
        Save "save" "Save" ["ctrl-s"]
        SaveAs "save-as" "Save as…" ["ctrl-shift-s"]
        SaveAll "save-all" "Save all" ["ctrl-alt-s"]
        SaveTemplate "save-template" "Save as a template" []
        Templates "templates" "Open the templates" []
        Autosave "autosave" "Save by itself" []
        UseUtf8 "use-utf-8" "Save as UTF-8 from now on" []
        Close "close" "Close" ["ctrl-w"]
        CloseOthers "close-others" "Close others" []
        Reopen "reopen" "Reopen closed file" ["ctrl-shift-t"]
        Settings "settings" "Settings" ["ctrl-,"]
        SettingsFile "settings-file" "Settings as a file" []
        Register "open-markdown-files" "Open markdown files with annie" []
        Updates "look-for-updates" "Look for a new version" []
        ForgetSession "forget-session" "Forget the session" []
        CloseWindow "close-window" "Close window" []
        Quit "quit" "Quit" ["ctrl-q"]
    }
    Export {
        Export "export" "Export…" ["ctrl-alt-e"]
        Print "print" "Print…" ["ctrl-alt-p"]
        ExportPdf "export-pdf" "Export as PDF…" []
        ExportDocx "export-docx" "Export as Word…" []
        ExportOdt "export-odt" "Export as OpenDocument…" []
        ExportRtf "export-rtf" "Export as rich text…" []
        ExportEpub "export-epub" "Export as EPUB…" []
        ExportHtml "export-html" "Export as HTML…" []
        ExportPlain "export-plain-html" "Export as HTML without styles…" []
        ExportPng "export-picture" "Export as a picture…" []
        ExportText "export-text" "Export as plain text…" []
    }
    Edit {
        Undo "undo" "Undo" ["ctrl-z"]
        Redo "redo" "Redo" ["ctrl-shift-z", "ctrl-y"]
        Cut "cut" "Cut" ["ctrl-x", "shift-delete"]
        Copy "copy" "Copy" ["ctrl-c", "ctrl-insert"]
        CopyFormatted "copy-formatted" "Copy with formatting" ["ctrl-shift-c"]
        CopyText "copy-text" "Copy as plain text" []
        CopyMarkdown "copy-markdown" "Copy as markdown" []
        Paste "paste" "Paste" ["ctrl-v", "shift-insert"]
        PastePlain "paste-plain" "Paste as plain text" ["ctrl-shift-v"]
        Find "find" "Find" ["ctrl-f"]
        FindNext "find-next" "Find the next" ["f3"]
        FindPrevious "find-previous" "Find the one before" ["shift-f3"]
        Replace "replace" "Find and replace" ["ctrl-h"]
        SearchFolder "search-folder" "Search every file in the folder" ["ctrl-shift-f"]
        ReplaceOpen "replace-open" "Replace in the open files" ["ctrl-alt-h"]
        SelectAll "select-all" "Select all" ["ctrl-a"]
        SelectLine "select-line" "Select line" ["ctrl-l"]
        DeleteLine "delete-line" "Delete line" ["ctrl-shift-k"]
    }
    Format {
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
        BulletList "bullet-list" "Bullet list" ["ctrl-shift-8", "ctrl-*"]
        NumberedList "numbered-list" "Numbered list" ["ctrl-shift-7", "ctrl-&"]
        TaskList "task-list" "Checklist" ["ctrl-shift-9", "ctrl-("]
        Quote "quote" "Quote" ["ctrl-shift-q"]
        CodeBlock "code-block" "Code block" ["ctrl-alt-c"]
        Picture "picture" "Picture from a file…" []
        Rule "rule" "Insert a rule" []
        Contents "contents" "Table of contents" []
        Callout "callout" "Insert a callout" []
        Footnote "footnote" "Insert a footnote" []
        Diagram "diagram" "Insert a diagram" []
        Tick "tick" "Tick a checkbox" ["ctrl-enter"]
        Indent "indent" "Indent" ["tab"]
        Outdent "outdent" "Outdent" ["shift-tab"]
        FrontMatter "front-matter" "Front matter" ["ctrl-alt-m"]
        LineBreak "line-break" "New line in the same paragraph" ["shift-enter"]
    }
    Table {
        Table "table" "Insert a table" []
        RowAbove "row-above" "Add a row above" []
        RowBelow "row-below" "Add a row below" ["ctrl-shift-enter"]
        MoveRowUp "move-row-up" "Move the row up" ["alt-shift-up"]
        MoveRowDown "move-row-down" "Move the row down" ["alt-shift-down"]
        RemoveRow "remove-row" "Remove the row" []
        ColumnLeft "column-left" "Add a column to the left" []
        ColumnRight "column-right" "Add a column to the right" []
        MoveColumnLeft "move-column-left" "Move the column left" ["alt-shift-left"]
        MoveColumnRight "move-column-right" "Move the column right" ["alt-shift-right"]
        RemoveColumn "remove-column" "Remove the column" []
        AlignLeft "align-left" "Align the column left" []
        AlignCenter "align-center" "Center the column" []
        AlignRight "align-right" "Align the column right" []
        TidyTable "tidy-table" "Tidy the table's source" ["ctrl-alt-f"]
    }
    View {
        Live "live" "Live editing" ["alt-1"]
        Preview "preview" "Live preview" ["alt-2"]
        Source "source" "Source" ["alt-3"]
        Reading "reading" "Reading" ["alt-4"]
        NextMode "next-mode" "Next way of showing the document" ["ctrl-e"]
        Files "files" "Files panel" ["ctrl-shift-e"]
        ShowFile "show-file" "Show this file in the Files panel" ["alt-shift-f"]
        Headings "headings" "Headings panel" ["ctrl-shift-h"]
        Backlinks "backlinks" "Links to this file" ["alt-shift-l"]
        Tags "tags" "Tags in the folder" ["alt-shift-t"]
        Versions "versions" "Earlier versions of the file" ["alt-shift-v"]
        SwapPanels "swap-panels" "Swap the sides of the panels" []
        Map "map" "Map of the document" ["alt-m"]
        Wrap "wrap" "Wrap long lines" ["alt-z"]
        LineNumbers "line-numbers" "Line numbers in source" []
        Fold "fold" "Fold or unfold what is here" ["ctrl-shift-[", "ctrl-{"]
        FoldAll "fold-all" "Fold or unfold everything" ["ctrl-shift-]", "ctrl-}"]
        FocusMode "focus-mode" "Focus on the paragraph" ["f9"]
        Typewriter "typewriter" "Keep the cursor's line at one height" ["shift-f9"]
        FullScreen "full-screen" "Full screen, with only the page" ["f11"]
        Present "present" "Present as slides" ["f5"]
        WordCount "word-count" "Word count" []
        Statistics "statistics" "Statistics" ["ctrl-alt-w"]
        Checks "checks" "Underline broken links and other problems" []
        Toolbar "toolbar" "Toolbar" []
        StatusBar "status-bar" "Status bar" []
        ZoomIn "zoom-in" "Larger" ["ctrl-=", "ctrl-+", "ctrl-shift-="]
        ZoomOut "zoom-out" "Smaller" ["ctrl--"]
        ZoomReset "zoom-reset" "Usual size" ["ctrl-alt-0"]
        UiLarger "interface-larger" "Larger menus and panels" ["ctrl-alt-=", "ctrl-alt-+"]
        UiSmaller "interface-smaller" "Smaller menus and panels" ["ctrl-alt--"]
        UiReset "interface-usual" "Menus and panels at their usual size" []
        Themes "themes" "Choose a theme…" ["ctrl-alt-t"]
        LightTheme "light-theme" "Choose the theme for light…" []
        DarkTheme "dark-theme" "Choose the theme for dark…" []
        EditTheme "edit-theme" "Edit the theme's colors…" []
        NextTheme "next-theme" "Next theme" ["f8"]
        PreviousTheme "previous-theme" "Previous theme" ["shift-f8"]
    }
    Go {
        GoTo "go-to" "Go to a line or a heading…" ["ctrl-g"]
        NextHeading "next-heading" "Next heading" ["alt-down"]
        PreviousHeading "previous-heading" "Previous heading" ["alt-up"]
        NextProblem "next-problem" "Next problem in the document" ["f4"]
        PreviousProblem "previous-problem" "Problem before" ["shift-f4"]
        Links "links" "Links…" ["alt-l"]
        NextPicture "next-picture" "Next picture" ["alt-p"]
        Bookmark "bookmark" "Bookmark this line" ["ctrl-f2"]
        Bookmarks "bookmarks" "Bookmarks…" ["shift-f2"]
        Back "back" "Back" ["alt-left"]
        Forward "forward" "Forward" ["alt-right"]
        Top "top" "Go to the start" ["ctrl-home"]
        Bottom "bottom" "Go to the end" ["ctrl-end"]
        JumpNote "jump-note" "Go between a footnote and its text" ["alt-n"]
        ScrollUp "scroll-up" "Scroll up" ["ctrl-up"]
        ScrollDown "scroll-down" "Scroll down" ["ctrl-down"]
        NextTab "next-tab" "Next tab" ["ctrl-tab", "ctrl-pagedown"]
        PreviousTab "previous-tab" "Previous tab" ["ctrl-shift-tab", "ctrl-pageup"]
        NextPane "next-pane" "Next pane" ["f6"]
        PreviousPane "previous-pane" "Previous pane" ["shift-f6"]
    }
    Tabs {
        TabLeft "tab-left" "Move tab left" ["ctrl-shift-pageup"]
        TabRight "tab-right" "Move tab right" ["ctrl-shift-pagedown"]
        PinTab "pin-tab" "Pin tab" []
        SplitRight "split-right" "Split right" ["ctrl-\\"]
        SplitDown "split-down" "Split down" ["ctrl-shift-\\", "ctrl-|"]
        EvenPanes "even-panes" "Make panes even" []
        OnlyPane "only-pane" "Keep one pane" []
    }
    Cursor {
        Left "left" "Move left" ["left"]
        Right "right" "Move right" ["right"]
        Up "up" "Move up" ["up"]
        Down "down" "Move down" ["down"]
        WordLeft "word-left" "Move a word left" ["ctrl-left"]
        WordRight "word-right" "Move a word right" ["ctrl-right"]
        LineStart "line-start" "Go to the start of the line" ["home"]
        LineEnd "line-end" "Go to the end of the line" ["end"]
        HalfUp "half-page-up" "Move half a page up" []
        HalfDown "half-page-down" "Move half a page down" []
        PageUp "page-up" "Move a page up" ["pageup"]
        PageDown "page-down" "Move a page down" ["pagedown"]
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
    }
    Keys {
        Newline "newline" "New line" ["enter"]
        Backspace "backspace" "Delete back" ["backspace", "shift-backspace"]
        Delete "delete" "Delete" ["delete"]
        BackspaceWord "backspace-word" "Delete a word back" ["ctrl-backspace"]
        DeleteWord "delete-word" "Delete a word" ["ctrl-delete"]
        Rename "rename" "Rename" ["f2"]
    }
    Help {
        Palette "palette" "Run a command…" ["ctrl-shift-p"]
        Help "help" "Keys and commands" ["f1"]
        Menu "menu" "Menu" ["f10"]
    }
}

/// What commands are about, in order.
pub fn groups() -> Vec<&'static str> {
    let mut groups: Vec<&str> = ALL.iter().map(|info| info.group).collect();
    groups.dedup();
    groups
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
