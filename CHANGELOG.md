# Changelog

## 0.1.0

The first release: a markdown viewer and editor for Windows and Linux, in one file with nothing to install.

- **Three ways to write**: on the page itself, on the source with the page beside it, or on the source alone. The cursor and the page stay where they are when you change between them.
- **Your file stays yours**: annie keeps no other copy of the text, and what you don't touch stays the same to the byte.
- **Markdown**: CommonMark and GitHub's, with footnotes, callouts, front matter, Mermaid diagrams, wiki links and embedded notes.
- **Writing**: a toolbar, tables edited in place, a slash menu, suggestions for links and emoji, brackets and quotes that close, lists that keep their numbers in order, smart punctuation if you want it, colors shown beside their codes, folding, focus and typewriter modes, and slides.
- **Files**: a Files panel with back, forward and up, recent folders, a filter that finds what is in the folders below, and a choice of order; a Headings panel, tabs, splits, search and replace across a folder, what links to a file, `#tags`, links that follow a renamed file, sessions, and recovery after a crash.
- **Export** to PDF, HTML, Word, OpenDocument, RTF, EPUB, plain text and a picture (PNG), of the document or a selection, and **import** from most of them, and from Org, reStructuredText, AsciiDoc, MediaWiki and DokuWiki.
- **Yours to change**: the size of the text and, apart from it, of menus and panels; themes with an editor for their colors, Omarchy's themes built in, and every key. Vim's keys are there if you turn them on.
- **In nine languages**: English, German, Spanish, French, Dutch, Norwegian, Swedish, Ukrainian and Russian. annie speaks the system's, or the one you choose in Settings.
- **Earlier versions**: what a file had in it at each save is kept on your computer, to compare and to bring back. Settings can turn that off.
- **Private**: no accounts and no telemetry. annie goes online only to look for a new version, if you turn that on in Settings.

### Which file

- **Windows 10 and 11, 64-bit**: `annie.exe`. It isn't signed, so Windows may say that it protected your PC: choose **More info**, then **Run anyway**.
- **Linux, 64-bit, glibc 2.35 or later** (Ubuntu 22.04, Debian 12): `annie-x86_64.AppImage`. Make it executable with `chmod +x annie-x86_64.AppImage`, then run it.

`SHA256SUMS` has the checksums of both. F1 in annie lists its keys, and Ctrl+Shift+P finds any command.

### Good to know

- Typeset math, spell check and several cursors aren't in annie yet.
- Pictures at web addresses are never fetched; their names show in their place.
- Copying with formatting needs `wl-clipboard` or `xclip` on Linux.
