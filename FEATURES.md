# Features

What is checked is in annie. What isn't may come later.

The tag is the size of the work, given that annie writes everything itself:

- `S`: small, inside something that exists by then
- `M`: a piece of its own
- `L`: a large piece, on the scale of the parser or the PDF writer

`(emi)` marks what [emi](https://github.com/locodarwin/emi) does today, put in window terms where it was a terminal feature.

---

# Decided

## Modes

- [x] `L` Live editing: formatting renders in place, and the markdown shows only where the cursor is
- [x] `M` Live preview: source beside a rendered view that updates as you type, scrolling together
- [x] `M` Source: plain markdown with syntax highlighting
- [x] `S` A quick toggle between the three that keeps the cursor and the scroll position
- [x] `S` Reading: the rendered page with no cursor, so a stray key changes nothing (emi)

## Editing

- [x] `L` The text editor itself: typing, selecting, input methods, and long files without lag
- [x] `S` Undo and redo for each file, with its views sharing one history (emi)
- [x] `S` Lists that go on by themselves: Enter starts the next bullet, number or checkbox, and ends the list on an empty one (emi)
- [x] `S` Copy or cut the whole line when nothing is selected, and delete a line with one key (emi)
- [x] `S` Select by word and by line: double-click, triple-click, drag, Shift-click, and Ctrl-Shift with an arrow (emi)
- [x] `S` Tick a checkbox with a click or a key, which also saves the file (emi)
- [x] `S` Soft wrap on or off for each view, and a tab width setting (emi)

## Viewing

- [x] `L` CommonMark
- [x] `M` GitHub's additions: tables, task lists, strikethrough, autolinks
- [x] `S` Callouts: `> [!NOTE]`, tip, important, warning and caution, with titles of your own (emi)
- [x] `M` Footnotes, numbered and gathered at the end (emi)
- [x] `S` Front matter, shown dimmed and collapsible (emi)
- [x] `M` Code highlighting for AutoIt, C, C++, C#, Markdown, Python, Rust, shell, JSON, TOML and YAML (emi)
- [x] `S` Math shown as styled source, `$x$` and `$$x$$`; typesetting it is further down (emi)
- [x] `M` Pictures drawn in the page from files on this computer; one at a web address is never fetched (emi)
- [x] `M` Embeds: `![[note]]` shows another file in place and `![[note#Heading]]` one section, four levels deep, with loops caught (emi)
- [x] `S` Raw HTML shown as code (emi)
- [x] `S` Wide code and tables scroll sideways on their own while the text beside them stays put (emi)
- [x] `S` Statistics: words, characters, lines and reading time (emi)

## Files

- [x] `S` Open and save without changing a byte you didn't: line endings are kept, and a file that isn't UTF-8 is refused by name (emi)
- [x] `S` Saves that can't destroy a file: written beside it, then renamed over it
- [x] `S` New, open, save, save all, and save as, which asks before replacing a file (emi)
- [x] `S` Start a file by naming one that isn't there yet; several names open as tabs (emi)
- [x] `S` A mark on unsaved files, and a question on quitting that names each one (emi)
- [x] `M` Files panel: a folder's tree, folders first, that notices changes on disk (emi)
- [x] `M` Work on files from the panel: new file or folder, rename, move, copy, and delete to the trash, never writing over anything (emi)
- [x] `M` Tabs (emi)
- [x] `M` Splits, side by side or stacked, two views of one file included; drag the line between, even them out, or keep one (emi)
- [x] `S` Sessions: save the open files, layout and cursors, have them back at the next start, or clear them (emi)

## Navigation

- [x] `S` Headings panel that follows you and jumps, plus keys for the next and previous heading (emi)
- [x] `S` Swap the sides of the Files and Headings panels, remembered between runs (emi)
- [x] `M` Find in a file as you type, with regular expressions and every match lit (emi)
- [x] `M` Find and replace across the open files, with a list to tick what changes (emi)
- [x] `S` Search every file in the folder (emi)
- [x] `S` Open a file by typing part of its name (emi)
- [x] `S` Follow links: a file opens here or is offered for creation, `[[wikilinks]]` find their note, and a web address opens in the browser (emi copies it) (emi)
- [x] `S` A list of the document's links, to follow, open in a split or copy (emi)
- [x] `S` Jump between a footnote and its text (emi)
- [x] `S` Go to the next picture and show its path (emi)

## Commands and settings

- [x] `M` One short menu for what is picked with a mouse, and every command in the palette, with its key beside it
- [x] `S` Run any command by typing its name, emi's `:` line, as a command palette (emi)
- [x] `S` Help: every key and command, in a window (emi)
- [x] `S` Custom keybindings, for reading and editing apart (emi)
- [x] `S` One settings file, where a mistake is reported with its line rather than ignored (emi)

## Theming

- [x] `S` Light and dark themes of annie's own, following the system
- [x] `S` Omarchy's 24 themes built in, and the desktop's current theme followed as it changes
- [x] `M` Your own themes in a simple text file, applied as it is saved, for the window, the document's type and code colors
- [x] `S` A minimal theme that uses weight and style, with no color (emi)
- [x] `S` Switch themes with a key, or name one on the command line (emi)

## Export, import and copying

- [x] `M` Export HTML: one file, styles and pictures included, in the current theme (emi)
- [x] `L` Export PDF, written by annie itself, where emi needs a converter installed (emi)
- [x] `L` Export DOCX
- [x] `S` Export plain text
- [x] `M` Import HTML
- [x] `L` Import DOCX
- [x] `S` Import plain text
- [x] `S` Copy the page as plain text, with its formatting (emi's copy with color), or as markdown source (emi)

---

# Your pick

## Editing

- [x] `S` Formatting keys: bold, italic, code, strikethrough, link and heading levels
- [x] `S` Wrap a selection by typing `*`, `` ` ``, `[`, `(` or a quote, and close pairs
- [x] `S` Indent and outdent list items with Tab, and renumber ordered lists as they change
- [ ] `S` Move or duplicate the current line or block with a key
- [x] `M` Move a section by dragging its heading in the Headings panel
- [x] `L` Table editing in place: Tab between cells, add, remove and move rows and columns, set alignment
- [x] `S` Tidy a table's source so that its columns line up
- [ ] `M` Several cursors
- [x] `S` Paste an address over selected text to make a link
- [x] `M` Paste from a web page or Word as markdown (builds on the HTML importer)
- [x] `S` Paste as plain text
- [x] `M` Paste or drop a picture: saved beside the document and linked
- [x] `S` Set a picture's size by dragging its corner
- [x] `M` Slash menu: `/` at the start of a line offers headings, tables, callouts and so on
- [x] `S` Floating toolbar over a selection
- [x] `M` One bar over the page: the kind of text, marks, things to insert, the file's name and how it is shown; its tools can be hidden
- [x] `S` Insert a table of contents that stays up to date
- [x] `S` Emoji by name, `:smile:`, with suggestions
- [x] `S` Suggestions for wikilinks, headings and file paths while typing a link
- [x] `S` Smart punctuation: curly quotes, dashes and ellipses, in the view or as typed
- [ ] `S` Snippets: short words that expand to text of your own, dates included
- [ ] `L` Spell check: expensive, since the dictionary engine is ours to write, and each language's word list has to ship as data
- [ ] `L` Grammar and style hints: very expensive to do well without a library or a service
- [x] `L` Vim keys, off until you turn them on in settings
- [x] `M` Markdown checks: broken links, skipped heading levels and unused footnotes, underlined

## Viewing

- [x] `S` Focus mode: everything but the current paragraph dims
- [x] `S` Typewriter mode: the line you type on stays at one height
- [x] `S` Distraction-free full screen
- [x] `S` Word count always in view, for a selection too
- [ ] `S` A writing goal, with progress
- [x] `S` Zoom the text with Ctrl and the wheel
- [x] `M` A size for menus, panels, tabs and windows that ask, apart from the text's
- [x] `S` Choose the fonts, the text size and the line length in settings
- [x] `S` Good fonts included, so that pages look the same on every computer
- [x] `S` Line numbers in source mode
- [x] `S` Fold sections and lists
- [x] `S` Copy button and language name on code blocks
- [x] `M` More languages for code highlighting: JavaScript, TypeScript, HTML, CSS, Go, Java, SQL, Lua, PHP, Ruby, Zig, diff and others (a library is allowed for this one)
- [ ] `L` Typeset math: very expensive without a library, being a layout engine and a math font's rules, close to a small TeX
- [x] `L` Mermaid diagrams: the most expensive line here, with a language and an automatic layout for each kind of diagram; flowcharts alone would be one `L`
- [x] `M` Safe HTML rendered: `<kbd>`, `<sub>`, `<sup>`, `<br>`, `<details>` and `<img>`, but no scripts
- [ ] `S` Highlight `==text==`, `~subscript~` and `^superscript^`
- [ ] `S` Definition lists and abbreviations
- [x] `S` Colors shown beside their codes, as in `#c4602f`
- [x] `S` Click a picture to see it full size
- [x] `M` Present a document as slides, split at its rules
- [ ] `M` Right-to-left text, with the direction found for each paragraph

## Files

- [x] `S` Autosave, on a pause or when the window loses focus
- [x] `S` Recovery: unsaved work comes back after a crash or a power cut
- [x] `S` Sessions that save themselves, instead of when you ask
- [x] `S` Notice when another program changes an open file, and reload or ask
- [x] `M` Show what changed when both you and another program did
- [x] `M` Version history: earlier saves of a file kept on this computer, to look at and restore
- [x] `S` Recent files
- [x] `S` Drop a file or folder on the window to open it
- [x] `S` Pin tabs, reorder them by dragging, and reopen a closed one
- [x] `S` More than one window, and one running annie that opens files sent to it
- [x] `S` Rewrite links to a file when it is renamed or moved in the Files panel
- [x] `S` Templates for new files
- [x] `S` Read files in other encodings: UTF-16, Windows-1252, Latin-1
- [x] `M` Edit front matter as a form
- [ ] `M` Git marks beside changed lines and in the Files panel, read from the repository directly
- [x] `S` Register as the program for `.md` files, for the user, on Linux and Windows

## Navigation

- [x] `S` Back and forward through where you have been
- [x] `S` Bookmarks
- [x] `S` Go to a line, or to a heading by typing part of it
- [x] `S` Replace in files that aren't open
- [x] `M` Backlinks: which files link to this one
- [x] `S` Tags: `#tag` found across the folder and listed
- [ ] `L` A graph of how notes link
- [x] `S` Preview a link by resting the pointer on it
- [x] `M` A small map of the document along the scroll bar

## Export

- [x] `M` Print, through the system's print window
- [x] `S` PDF settings: paper size, margins, page numbers, headers, contents and bookmarks
- [x] `M` EPUB
- [x] `M` ODT, for LibreOffice
- [x] `M` RTF
- [ ] `M` LaTeX
- [ ] `S` HTML slides, one file that presents itself
- [x] `S` HTML without styles, for pasting into a site
- [x] `S` A PNG picture of the page or a selection
- [ ] `S` Export from the command line, with no window
- [x] `S` Export a whole folder at once

## Import

- [x] `M` ODT
- [x] `M` RTF
- [x] `M` EPUB
- [x] `S` CSV and TSV, as a table; paste from a spreadsheet too
- [ ] `S` Jupyter notebooks
- [ ] `M` LaTeX, the common parts
- [x] `M` Org, reStructuredText and AsciiDoc
- [x] `S` Wiki text: MediaWiki and DokuWiki
- [ ] `L` PDF: expensive, and never clean, since a PDF doesn't say what is a heading or a paragraph

## Theming and the window

- [x] `S` Theme picker that shows each theme as you move over it
- [x] `S` A light and a dark theme of your choice, switched with the system
- [x] `M` A theme editor with color pickers
- [x] `S` Styles for exports of their own: exports in a paper theme whatever the screen has
- [x] `S` Status bar you can turn on, with mode, position and count
- [x] `S` Settings in a window, as well as the file
- [x] `M` Screen reader support across the editor and panels
- [x] `L` annie in other languages
- [x] `M` Say when there is a new version, and update annie to it (this is annie's only network call, so off unless you turn it on)
