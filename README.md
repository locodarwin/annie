# annie

A fast, good-looking markdown viewer and editor for Linux and Windows, written in Rust on [GPUI](https://github.com/zed-industries/gpui).

It is at an early stage: it edits markdown in place, or as source, and shows it for reading. [FEATURES.md](FEATURES.md) lists what is planned, and [ROADMAP.md](ROADMAP.md) the order.

## Building

You need [Podman](https://podman.io); everything else is in the containers.

```sh
packaging/in-container.sh linux packaging/build-linux.sh        # dist/annie-x86_64.AppImage
packaging/in-container.sh windows packaging/build-windows.sh    # dist/annie.exe
```

The Linux build checks the code and tests it first. It runs on Wayland and X11, with glibc 2.35 or later (Ubuntu 22.04, Debian 12). The Windows build is one program with nothing to install, for 64-bit Windows 10 and 11. It is built on Linux with [cargo-xwin](https://github.com/rust-cross/cargo-xwin), which downloads Microsoft's C runtime and Windows SDK, under [Microsoft's license](https://visualstudio.microsoft.com/license-terms/mlt031519/).

To work on it on Linux, with Rust and [GPUI's system packages](https://gpui.rs/docs/platforms/linux/) installed, `cargo run` is enough.

## License

MIT; see [LICENSE](LICENSE). GPUI is under the Apache License 2.0, and the themes in `themes/omarchy` come from [Omarchy](https://github.com/basecamp/omarchy), under MIT. Each release has the licenses of everything in it.
