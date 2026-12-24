#!/bin/bash
# Compiles GPUI's Direct3D shaders into packaging/shaders, where the Windows build takes
# them from. A release build of GPUI needs them compiled by Microsoft's fxc.exe, which
# runs only on Windows, so this runs it in Wine. They change only when GPUI does: run
# this after moving GPUI to another version, and commit what it makes. GPUI's build
# stops if they don't match its source.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ "${1:-}" != inside ]; then
	version=$(sed -nE 's/^gpui = "=(.*)"$/\1/p' Cargo.toml)
	exec packaging/in-container.sh shaders bash packaging/shaders.sh inside "$version"
fi
version=${2:?GPUI version}
work=$(mktemp -d)
python3 packaging/shaders.py "$version" "$work"
out=$PWD/packaging/shaders
rm -rf "$out" && mkdir -p "$out"
cd "$work"
msiextract -C sdk ./*.msi >/dev/null
mkdir fxc
find sdk -path '*/bin/*/x64/*' \( -name fxc.exe -o -name d3dcompiler_47.dll \) -exec cp {} fxc/ \;
export WINEDEBUG=-all WINEPREFIX=$work/wine WINEDLLOVERRIDES='d3dcompiler_47=n;mscoree=;mshtml='
wineboot -i >/dev/null 2>&1
for module in quad opaque_quad shadow path_tile underline monochrome_sprite subpixel_sprite polychrome_sprite; do
	for stage in vertex:vs fragment:ps; do
		file=${module}_${stage#*:}.cso
		wine fxc/fxc.exe /nologo /T "${stage#*:}_4_1" /E "${module}_${stage%:*}" /Fo "$file" /O3 shaders.hlsl
		[ -s "$file" ] || { echo "shaders.sh: $file was not made" >&2; exit 1; }
		cp "$file" "$out/"
	done
done
tr -d '\r' < shaders.hlsl | sha256sum | cut -d' ' -f1 > "$out/shaders.sha256"
ls -l "$out"
