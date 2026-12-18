#!/usr/bin/env bash
# Optional native Mac debug build and test path. Plain cargo keeps using the live checkout.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
if [ "$(uname -s)" != Darwin ] || [ -n "${CI:-}" ]; then
  cd src-tauri
  exec cargo "$@"
fi
exec python3 -I scripts/cargo-folder.py "$@"
