#!/bin/bash
# Both programs, for wintermute's staging area: .stage.json runs this in a copy of each
# commit on main. The builds are kept apart from the ones made while working, since cargo
# goes by the files' dates.
set -euo pipefail
cd "$(dirname "$0")/.."
export ANNIE_CACHE=${ANNIE_CACHE:-$HOME/.cache/annie/stage}
packaging/in-container.sh linux packaging/build-linux.sh &
linux=$!
packaging/in-container.sh windows packaging/build-windows.sh
wait "$linux"
