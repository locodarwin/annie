# annie

A fast, good-looking markdown viewer and editor for Linux and Windows, written in Rust on [GPUI](https://github.com/zed-industries/gpui).

Write on the page itself, on the source with the page beside it, or on the source alone, and change between them with the cursor and the page staying where they are. The file is the only copy of the text: what you don't touch stays the same to the byte.

- CommonMark and GitHub's markdown, with footnotes, callouts, front matter, Mermaid diagrams, wiki links and embedded notes
- Tables edited in place, a slash menu, suggestions for links and emoji, folding, focus and typewriter modes, slides
- Files and Headings panels, tabs, splits, search across a folder, sessions, and recovery after a crash
- Export to HTML, PDF, Word, OpenDocument, RTF, EPUB and plain text; import from most of them, and paste from Word and web pages as markdown
- Themes in plain text files that reload when saved, with an editor for their colors, and [Omarchy](https://github.com/basecamp/omarchy)'s themes built in
- A command palette, keys you can change, Vim's keys if you turn them on, and screen reader support

It is one program. It has no accounts and no telemetry, and goes online only to look for a new version, if you ask it to.

[FEATURES.md](FEATURES.md) lists all of it, and [ROADMAP.md](ROADMAP.md) the order it was built in.

## Building

You need [Podman](https://podman.io); everything else is in the containers.

```sh
packaging/in-container.sh linux packaging/build-linux.sh        # dist/annie-x86_64.AppImage
packaging/in-container.sh windows packaging/build-windows.sh    # dist/annie.exe
```

The Linux build checks the code and tests it first. It runs on Wayland and X11, with glibc 2.35 or later (Ubuntu 22.04, Debian 12). The Windows build is one program with nothing to install, for 64-bit Windows 10 and 11. It is built on Linux with [cargo-xwin](https://github.com/rust-cross/cargo-xwin), which downloads Microsoft's C runtime and Windows SDK, under [Microsoft's license](https://visualstudio.microsoft.com/license-terms/mlt031519/).

To work on it on Linux, with Rust and [GPUI's system packages](https://gpui.rs/docs/platforms/linux/) installed, `cargo run` is enough.

## License

MIT; see [LICENSE](LICENSE). GPUI is under the Apache License 2.0, and the themes in `themes/omarchy` come from Omarchy, under MIT. Each release has the licenses of everything in it.
