Check every pull request against Codealong's architecture and hygiene standards:

## 1. No limit-dodging sidecars or copy-paste bloat
- Reject tiny files (~30–100 lines) peeled off solely to stay under `src/conventions.test.ts`'s line cap instead of extracting a cohesive, self-standing subsystem or module.
- Flag reimplemented helpers or mechanisms the codebase already has: retry/backoff/wake/copy-handover loops (`automate.rs`), `server::ask` response matching, atomic writes (`codealong_sys::store`), `codealong_sys::http` (`call`, `quoted`, `escape_quoted`), `os::secrets`, `codealong_sys::throttle::background`, `codealong_sys::util`, terminal screen-dialog scraping, or new `server::Request` variants duplicating `calls.rs`.

## 2. Persistence, config, hashing, and concurrency safety
- JSON files next to config must go through `codealong_sys::store`. Flag `store::read_or_default` followed by `store::save` on user/state files (it silently clobbers unparseable files), unlocked read-modify-write, and raw `std::fs::write` on shared files.
- Settings must be read via `config::current()`, never re-parsed with `config::load()`.
- Flag `std::collections::hash_map::DefaultHasher` persisted to disk or used as a stable fingerprint across runs (use SHA-256).
- Flag synchronous disk I/O or contended lock waits on the macOS UI main thread (`lib.rs` sync commands or `keep_up` callbacks), and `#[tauri::command(async)]` wrapping blocking sync work instead of `lib.rs::blocking`.
- Flag `cfg!(test)` safety/isolation guards in library code (they turn `false` when compiled as a dependency crate — use `os::in_tests()`), and new unbounded thread-per-call or polling loops that bypass `throttle::background`.

## 3. Architectural boundaries and contracts
- Flag `cfg(target_os)`, `cfg(unix)`, `cfg(windows)`, or hardcoded OS binary paths (`/usr/bin/pbcopy`, `/usr/bin/security`, `/bin/launchctl`, etc.) outside `os/`.
- Flag Tauri/AppKit/GTK/Win32 imports leaking into `codealong-sys`, `codealong-engine`, `codealong-peer`, or `codealong-vt`.
- Flag new `Harness::*` branches or `Status::*` assignments outside their homes, and adding single-harness defaulted methods to `harness::Adapter` instead of a narrower capability seam.
- Flag new `calls!` endpoints returning raw `serde_json::Value` instead of typed Rust structs/enums (`#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]`), raw `invoke(...)` outside `src/api/core.ts` (use typed `serverCall`/`appCall` in `src/api/*.ts`), or new duplicated Rust/TS domain rules without parity tests (`src/rules.test.ts`).

## 4. Frontend, CSS, and preview checks
- Flag any unexplained increase to `src/conventions.test.ts` allowlists.
- Flag render-time `setState`, unbounded module-level `Map`/cache growth, or duplicate `followBoard` subscriptions.
- Flag `.is-glass` overrides leaking outside `src/styles/glass.css`, raw `<button className="ca-btn ca-btn--*">` outside `primitives.tsx`, or raw numeric `z-index` / hex colors outside `tokens.css`.
- Flag fixed `wait(ms)` sleeps in `scripts/preview/*-check.js` where a condition wait works, or new `*-check.js` files omitted from `scripts/preview/fixture-passes.txt`.

## 5. Multi-agent PR scope
- Many agents land PRs concurrently. Flag unrelated drive-by rewrites mixed into a feature or bugfix PR — refactors belong in dedicated, behavior-preserving PRs.
