Check every pull request against Codealong's architecture and hygiene standards, keeping feedback high-signal and proportional:

## 0. Severity bar & proportionality (read first)
- **Blocking findings (`Verdict: request changes`)** are ONLY for concrete, high-impact defects: real bugs, security/data-loss risks, broken user-facing behavior or contracts, missing tests for changed behavior, or clear violations of written architectural rules below. **Cap blocking findings at the 5 highest-impact issues.**
- **Proportionality:** do NOT request extra locks, generation counters, phase flags, or synthetic hook-only tests to chase theoretical multi-thread micro-interleavings (e.g., two simultaneous shutdowns/handovers/stops in a narrow window) when the fix adds more state-machine complexity than the risk justifies. Put advisory or structural concerns under `Verdict: comment` instead.
- **Review-chain circuit breaker:** when a module has accumulated 3+ consecutive review-hardening PRs (or the PR itself addresses an earlier review's races/edge cases), do NOT emit `Verdict: request changes` for incremental micro-races or prescribe another local guard. Emit `Verdict: comment` naming the structural root cause so a human can decide whether to simplify the underlying invariant.

## 1. No limit-dodging sidecars, complexity sprawl, or copy-paste bloat
- Reject tiny files (~30–100 lines) peeled off solely to stay under `src/conventions.test.ts`'s line cap instead of extracting a cohesive, self-standing subsystem or module.
- `src/conventions.test.ts` ratchets per-function cognitive complexity. Flag deeply nested control flow and reject mechanical helper-splitting that lowers a function's score by threading mutable state through sequential `step_1`/`step_2` helpers without reducing branches or states.
- Flag state-machine/overlay accretion: adding another side map, boolean latch, or fallback path onto a multi-phase concurrency or persistence subsystem instead of modeling mutually exclusive phases as an explicit enum.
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
- Require every backwards-compatibility shim (older peer, server, or wire fallback) to include a concise retirement comment naming the version or capability gate that removes it (e.g., `// Retire after v0.40: ...`), and flag compatibility matrices bridging unreleased dev builds.

## 4. Frontend, CSS, and preview checks
- Flag any unexplained increase to `src/conventions.test.ts` allowlists.
- Flag render-time `setState`, unbounded module-level `Map`/cache growth, or duplicate `followBoard` subscriptions.
- Flag `.is-glass` overrides leaking outside `src/styles/glass.css`, raw `<button className="ca-btn ca-btn--*">` outside `primitives.tsx`, or raw numeric `z-index` / hex colors outside `tokens.css`.
- Flag fixed `wait(ms)` sleeps in `scripts/preview/*-check.js` where a condition wait works, or new `*-check.js` files missing `// @fixture-run:` header lines.

## 5. Multi-agent PR scope
- Many agents land PRs concurrently. Flag unrelated drive-by rewrites mixed into a feature or bugfix PR — refactors belong in dedicated, behavior-preserving PRs.
