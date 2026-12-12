#!/usr/bin/env bash
# Writes the skill's command reference from the engine binary's --help texts. Run after changing
# src-tauri/crates/engine/src/cli.rs (or cli/*.rs); a cargo test fails while the file is out of date.
set -euo pipefail
cd "$(dirname "$0")/.."
engine="$(scripts/engine.sh)"
mkdir -p skills/codealong/references
"$engine" reference > skills/codealong/references/reference.md
scripts/sync-plugin-skills.sh
echo "Wrote skills/codealong/references/reference.md"
