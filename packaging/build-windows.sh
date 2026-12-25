#!/bin/bash
# Builds annie.exe on Linux, in the Windows build container (or the CI runner, which has
# the same tools), into dist/. cargo-xwin fetches Microsoft's C runtime and Windows SDK,
# under Microsoft's license for them, and links with them.
set -euo pipefail
cd "$(dirname "$0")/.."
export XWIN_ACCEPT_LICENSE=1 XWIN_ARCH=x86_64 GPUI_SHADERS_DIR=$PWD/packaging/shaders
target=x86_64-pc-windows-msvc
# The program's icon and version.
version=$(sed -nE 's/^version = "(.*)"$/\1/p' Cargo.toml | head -1)
mkdir -p "${CARGO_TARGET_DIR:-target}"
resource=$(cd "${CARGO_TARGET_DIR:-target}" && pwd)/annie.res
sed "s/@VERSION@/$version/; s/@NUMBERS@/${version//./,},0/" packaging/annie.rc > "${resource%.res}.rc"
# From its folder: llvm-rc takes a whole path, with its slash, for an option.
root=$PWD
(cd "$(dirname "$resource")" && llvm-rc /I "$root" /fo "$resource" annie.rc)
# The C runtime goes in the program, so that it needs nothing installed beside it.
export RUSTFLAGS="-C target-feature=+crt-static -C link-arg=$resource"
cargo xwin build --release --locked --target "$target"
exe=${CARGO_TARGET_DIR:-target}/$target/release/annie.exe
case $(file -b "$exe") in
"PE32+ executable"*"(GUI)"*x86-64*) ;;
*) echo "build-windows.sh: $exe is not a 64-bit Windows app" >&2; exit 1 ;;
esac
mkdir -p dist
cp "$exe" dist/annie.exe
python3 packaging/notices.py "$target" > dist/THIRD-PARTY-windows.txt
ls -l dist
