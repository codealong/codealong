#!/usr/bin/env bash
# Optional native Mac debug build and test path. Plain cargo keeps using the live checkout.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
if [ "$(uname -s)" != Darwin ] || [ -n "${CI:-}" ]; then
  cd src-tauri
  exec cargo "$@"
fi
# A failing test can have built just as much as a passing one. engine.sh starts
# its own check once it has copied the preview out of the shared target.
if [ -z "${CODEALONG_PREVIEW_STATE:-}" ]; then
  trap 'nohup scripts/prune-target.sh --if-over </dev/null >/dev/null 2>&1 &' EXIT
fi
python3 -I scripts/cargo-folder.py "$@"
