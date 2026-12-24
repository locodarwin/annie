#!/bin/bash
# Opens annie on an X server with no screen, and fails unless its page is painted.
#   packaging/try-x11.sh <program>
set -euo pipefail
program=${1:?annie}
export DISPLAY=:7 XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/tmp}
Xvfb :7 -screen 0 1240x860x24 -nolisten tcp >/dev/null 2>&1 &
server=$!
trap 'kill $server ${app:-} 2>/dev/null || true' EXIT
for _ in $(seq 50); do xdpyinfo >/dev/null 2>&1 && break; sleep 0.1; done
# With OpenGL: Ubuntu 22.04's software Vulkan (Mesa 23.2) takes GPUI's frames and shows
# none of them. Newer ones do, as do Wayland desktops.
VK_DRIVER_FILES=/none VK_ICD_FILENAMES=/none "$program" --theme annie-light 2>/dev/null &
app=$!
for _ in $(seq 60); do
	sleep 0.5
	kill -0 "$app" || { echo "try-x11.sh: annie stopped" >&2; exit 1; }
	color=$(import -window root -depth 8 rgb:- | tail -c +$(((430 * 1240 + 620) * 3 + 1)) | head -c 3 | od -An -tx1 | tr -d ' \n') || true
	if [ "$color" = fdfcfa ]; then
		echo "annie opens on X11 and paints its page"
		exit 0
	fi
done
echo "try-x11.sh: the page was not painted (the middle of the screen is $color)" >&2
exit 1
