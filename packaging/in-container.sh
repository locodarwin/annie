#!/bin/bash
# Runs a command in one of the build containers, with this folder at /app and a cache
# kept between runs in ~/.cache/annie.
#   packaging/in-container.sh linux|windows <command...>
set -euo pipefail
kind=${1:?linux or windows}
shift
cd "$(dirname "$0")/.."
cache=${ANNIE_CACHE:-$HOME/.cache/annie}/$kind
mkdir -p "$cache"
# Asking podman whether its image is current takes a while on a busy machine.
if [ ! "$cache/image" -nt packaging/Containerfile ] || ! podman image exists "annie-$kind"; then
	podman build -q --target "$kind" -t "annie-$kind" packaging >/dev/null
	touch "$cache/image"
fi
# No relabelling: two containers may have the folder open at once.
exec nice podman run --rm --init --security-opt label=disable --cpus="${ANNIE_CPUS:-12}" \
	-v "$PWD":/app -v "$cache":/cache "annie-$kind" "$@"
