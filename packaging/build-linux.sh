#!/bin/bash
# Checks annie, builds it for Linux, makes the AppImage and opens it with no screen, in
# the Linux build container (or the same Ubuntu 22.04 on the CI runner), into dist/.
set -euo pipefail
cd "$(dirname "$0")/.."
target=${CARGO_TARGET_DIR:-target}
runtime=20251108
runtime_sha256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d

cargo fmt --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked
cargo build --release --locked

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app=$work/annie.AppDir
install -D "$target/release/annie" "$app/usr/bin/annie"
cp assets/annie.desktop assets/annie.svg "$app/"
ln -s annie.svg "$app/.DirIcon"
# The libraries a desktop may not have. Every other one it needs is either on every
# desktop or, as libxcb is, shared with the graphics driver, and so has to be its own.
mkdir -p "$app/usr/lib" "$app/usr/share/doc"
for lib in libxkbcommon.so.0:libxkbcommon0 libxkbcommon-x11.so.0:libxkbcommon-x11-0 libxcb-xkb.so.1:libxcb-xkb1; do
	cp -L "/usr/lib/x86_64-linux-gnu/${lib%:*}" "$app/usr/lib/"
	cp "/usr/share/doc/${lib#*:}/copyright" "$app/usr/share/doc/${lib#*:}"
done
cat > "$app/AppRun" <<'RUN'
#!/bin/sh
here=$(dirname "$(readlink -f "$0")")
export LD_LIBRARY_PATH="$here/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
exec "$here/usr/bin/annie" "$@"
RUN
chmod 0755 "$app/AppRun"
mkdir -p dist
python3 packaging/notices.py x86_64-unknown-linux-gnu > dist/THIRD-PARTY-linux.txt
cat "$app"/usr/share/doc/* >> dist/THIRD-PARTY-linux.txt
cp dist/THIRD-PARTY-linux.txt "$app/usr/share/doc/THIRD-PARTY.txt"

# An AppImage is AppImage's own small program with the files packed after it.
curl -fsSL -o "$work/runtime" "https://github.com/AppImage/type2-runtime/releases/download/$runtime/runtime-x86_64"
echo "$runtime_sha256  $work/runtime" | sha256sum -c - >/dev/null
mksquashfs "$app" "$work/files" -root-owned -noappend -comp zstd -quiet -no-progress >/dev/null
cat "$work/runtime" "$work/files" > dist/annie-x86_64.AppImage
chmod 0755 dist/annie-x86_64.AppImage

# The newest glibc it asks for: Ubuntu 22.04 and Debian 12 have 2.35 or later.
glibc=$(objdump -T "$app/usr/bin/annie" | grep -oE 'GLIBC_[0-9.]+' | sort -Vu | tail -1)
[ "$(printf '%s\n' GLIBC_2.35 "$glibc" | sort -V | tail -1)" = GLIBC_2.35 ] || {
	echo "build-linux.sh: it needs $glibc" >&2; exit 1; }

# It opens a window and paints the page.
export APPIMAGE_EXTRACT_AND_RUN=1
packaging/try-x11.sh dist/annie-x86_64.AppImage
ls -l dist
