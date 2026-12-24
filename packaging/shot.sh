#!/bin/bash
# Pictures of a debug build on a Wayland desktop with no screen, in dist/:
#   packaging/shot.sh <name> [annie's arguments...]
# DESKTOP=sway shows it where the desktop draws the window's frame, as on Omarchy;
# otherwise annie draws its own. SETTLE is how long to wait, in seconds. DO is what to do
# first, as shell commands: type <text>, key [ctrl|shift|alt...] <key>, at <x> <y>, click,
# drag <x> <y> <x> <y>..., scroll <lines>, shot <name>, and annie's window is at 112,0.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ "${1:-}" != inside ]; then
	mkdir -p dist
	if [ ! dist/image -nt packaging/Containerfile ] || ! podman image exists annie-desktops; then
		podman build -q --target desktops -t annie-desktops packaging >/dev/null
		touch dist/image
	fi
	exec podman run --rm --init --security-opt label=disable -e DESKTOP -e SETTLE -e DO -e ANNIE_TIME \
		-v "$PWD":/app -v "${ANNIE_CACHE:-$HOME/.cache/annie}/linux":/cache:ro \
		annie-desktops packaging/shot.sh inside "$@"
fi
name=${2:?a name for the picture}
shift 2
export LANG=C.UTF-8 HOME=/tmp XDG_RUNTIME_DIR=/tmp/run WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1
mkdir -m 700 "$XDG_RUNTIME_DIR"
echo 'output * bg #7d8590 solid_color' > /tmp/sway
case ${DESKTOP:-labwc} in
sway) sway -c /tmp/sway >/tmp/desktop.log 2>&1 & ;;
*) labwc >/tmp/desktop.log 2>&1 & ;;
esac
for _ in $(seq 50); do
	WAYLAND_DISPLAY=$(cd "$XDG_RUNTIME_DIR" && compgen -G 'wayland-[0-9]' | head -1) && break
	sleep 0.1
done
export WAYLAND_DISPLAY
/cache/target/debug/annie "$@" 2>/tmp/annie.log &
app=$!
sleep "${SETTLE:-2.5}"
type() { printf '%s' "$1" | wtype -s 30 - -s 30; sleep 0.1; }
key() {
	local held=() mods=("${@:1:$#-1}")
	for m in "${mods[@]}"; do held+=(-M "$m"); done
	wtype -s 30 "${held[@]}" -s 30 -k "${!#}" -s 30
	sleep 0.05
}
at() { wlrctl pointer move -9000 -9000; wlrctl pointer move "$1" "$2"; sleep 0.05; }
click() { wlrctl pointer click "${1:-left}"; sleep 0.08; }
drag() { python3 packaging/drag.py "$@"; }
scroll() { wlrctl pointer scroll "$(($1 * 15))" 0; sleep 0.1; }
shot() { sleep 0.25; grim "dist/$1.png"; }
eval "${DO:-}"
sleep 0.3
cat /tmp/annie.log | grep -vE 'MESA|EGL' >&2 || true
kill -0 "$app" || exit 1
grim "dist/$name.png"
