#!/bin/bash
# Pictures of a debug build on a Wayland desktop with no screen, in dist/:
#   packaging/shot.sh <name> [annie's arguments...]
# DESKTOP=sway shows it where the desktop draws the window's frame, as on Omarchy;
# otherwise annie draws its own. SETTLE is how long to wait, in seconds.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ "${1:-}" != inside ]; then
	mkdir -p dist
	podman build -q --target desktops -t annie-desktops packaging >/dev/null
	exec podman run --rm --init --security-opt label=disable -e DESKTOP -e SETTLE \
		-v "$PWD":/app -v "${ANNIE_CACHE:-$HOME/.cache/annie}/linux":/cache:ro \
		annie-desktops packaging/shot.sh inside "$@"
fi
name=${2:?a name for the picture}
shift 2
export HOME=/tmp XDG_RUNTIME_DIR=/tmp/run WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1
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
kill -0 "$app" || { cat /tmp/annie.log >&2; exit 1; }
grim "dist/$name.png"
