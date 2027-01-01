//! Every harness Codealong knows, by its adapter: what the harnesses' interface (harness.rs) finds
//! them by, which can't name them itself (harness/slot.rs). The one place that lists them.

use crate::harness::Adapter;

static ADAPTERS: [&dyn Adapter; 6] = [&crate::claude::ClaudeCode, &crate::codex::Codex, &crate::opencode::OpenCode, &crate::antigravity::Antigravity, &crate::cursor::Cursor, &crate::aside::Aside];

crate::fill_adapters_slot!(ADAPTERS);
