#!/bin/bash
# What in-container.sh does, for the CI runner, where a job is in a container already and
# can't start another: the runner's image holds the same Ubuntu 22.04 as a folder, and
# bubblewrap makes it the root, with no more rights than the job has.
#   packaging/in-jammy.sh <folder for cargo's downloads and the build> <command...>
set -euo pipefail
cache=${1:?a folder}
shift
mkdir -p "$cache"
cache=$(cd "$cache" && pwd)
app=$(cd "$(dirname "$0")/.." && pwd)
# A copy: the container's own is a mount bubblewrap may not make again.
cp /etc/resolv.conf "$cache/resolv.conf"
exec bwrap --ro-bind "${JAMMY:-/opt/annie-jammy}" / --dev-bind /dev /dev --ro-bind /proc /proc \
	--tmpfs /tmp --tmpfs /run --ro-bind "$cache/resolv.conf" /etc/resolv.conf \
	--bind "$app" /app --bind "$cache" /cache --clearenv \
	--setenv HOME /tmp --setenv LANG C.UTF-8 --setenv XDG_RUNTIME_DIR /tmp \
	--setenv PATH /opt/cargo/bin:/usr/local/bin:/usr/bin:/bin --setenv RUSTUP_HOME /opt/rustup \
	--setenv CARGO_HOME /cache/cargo --setenv CARGO_TARGET_DIR /cache/target \
	--chdir /app "$@"
