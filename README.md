# annie

A fast, good-looking markdown viewer and editor for Linux and Windows, written in Rust on [GPUI](https://github.com/zed-industries/gpui).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/annie-dark.png">
  <img src="docs/annie-light.png" alt="annie with a folder of notes open: headings, a callout, a task list, a table and a diagram, edited on the page">
</picture>

Write on the page itself, on the source with the page beside it, or on the source alone, and change between them with the cursor and the page staying where they are. The file is the only copy of the text: what you don't touch stays the same to the byte.

- CommonMark and GitHub's markdown, with footnotes, callouts, front matter, Mermaid diagrams, wiki links and embedded notes
- A toolbar, tables edited in place, a slash menu, suggestions for links and emoji, brackets and quotes that close, lists that keep their numbers in order, folding, focus and typewriter modes, slides
- A Files panel to get around in, with a filter, back, forward and up, recent folders and a choice of order
- Headings panel, tabs, splits, search across a folder, sessions, and recovery after a crash
- Export to HTML, PDF, Word, OpenDocument, RTF, EPUB, plain text, or one tall picture of the page or a selection; import from most of them and from Org, reStructuredText, AsciiDoc and wiki text, and paste from Word and web pages as markdown
- What links to a file, the `#tags` of a folder, and earlier versions of a file to look at and bring back, in the right panel
- Menus and panels at the size you like, apart from the text's, and themes in plain text files that reload when saved, with an editor for their colors, and [Omarchy](https://github.com/basecamp/omarchy)'s themes built in
- In English, German, Spanish, French, Dutch, Norwegian, Swedish, Ukrainian and Russian, as the system is or as you choose
- A command palette, keys you can change, Vim's keys if you turn them on, and screen reader support

It is one program. It has no accounts and no telemetry, and goes online only to look for a new version, if you ask it to.

[FEATURES.md](FEATURES.md) lists all of it, and [ROADMAP.md](ROADMAP.md) the order it was built in.

## Installing

Get the newest version from the [releases](https://github.com/locodarwin/annie/releases). There is nothing to install: put the file where you keep programs, and run it.

- **Windows 10 and 11**: `annie.exe`. It isn't signed, so Windows may say that it protected your PC: choose **More info**, then **Run anyway**. To open markdown files with it, go to Settings, Window, Markdown files.
- **Linux**: `annie-x86_64.AppImage`, after `chmod +x annie-x86_64.AppImage`. It runs on Wayland and X11, with glibc 2.35 or later (Ubuntu 22.04, Debian 12).

annie can look for a new version once a day, if you turn that on in Settings, and puts it in place when you say so. [CHANGELOG.md](CHANGELOG.md) says what is new in each.

## Building

You need [Podman](https://podman.io); everything else is in the containers.

```sh
packaging/in-container.sh linux packaging/build-linux.sh        # dist/annie-x86_64.AppImage
packaging/in-container.sh windows packaging/build-windows.sh    # dist/annie.exe
```

The Linux build checks the code and tests it first. The Windows build is made on Linux with [cargo-xwin](https://github.com/rust-cross/cargo-xwin), which downloads Microsoft's C runtime and Windows SDK, under [Microsoft's license](https://visualstudio.microsoft.com/license-terms/mlt031519/).

To work on it on Linux, with Rust and [GPUI's system packages](https://gpui.rs/docs/platforms/linux/) installed, `cargo run` is enough.

## License

MIT; see [LICENSE](LICENSE). GPUI is under the Apache License 2.0, and the themes in `themes/omarchy` come from Omarchy, under MIT. Each release has the licenses of everything in it.
