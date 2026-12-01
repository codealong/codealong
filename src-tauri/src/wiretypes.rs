//! Generates TypeScript wire definitions from the engine's Rust model via `ts-rs`
//! (`src/testing/generated/wire.ts`) and holds the windows' hand-written types (`src/types/`,
//! re-exported by `src/types.ts`) structurally to them (`src/testing/modelFields.ts`).
//!
//! Each struct of the model is paired here with the interface that mirrors it (`pairs`), and
//! `ts-rs` emits the exact JSON wire shape of every paired type and all its transitive
//! dependencies (nested structs, tagged/untagged enums, optional fields, flattened fields, and
//! renamed fields) into `src/testing/generated/wire.ts`. `src/testing/modelFields.ts` then asks
//! `tsc` (`npm run typecheck`) to prove both:
//! - exact field-name equality for every pair (less what `APART` lists with why), and
//! - structural type compatibility (value types, nullability, optionality, and enum variants)
//!   across every shared field and nested type.
//!
//! Every `pub struct` in the model's files (`FILES`) must be paired or listed in `UNMIRRORED` with
//! why, so new model structs cannot slip past the check.
//!
//! Regenerate both fixtures with:
//! `CODEALONG_WRITE_FIXTURES=1 cargo test --lib wiretypes`

use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet};

use ts_rs::{Config as TsConfig, TypeVisitor, TS};

use crate::model;

/// The files the board's model is in.
const FILES: [(&str, &str); 3] = [
    ("peer/src/model.rs", include_str!("../peer/src/model.rs")),
    ("crates/model/src/core.rs", include_str!("../crates/model/src/core.rs")),
    ("crates/engine/src/model.rs", include_str!("../crates/engine/src/model.rs")),
];

/// Generated TypeScript definitions for every Rust wire type and its transitive dependencies.
const WIRE_FILE: &str = "../src/testing/generated/wire.ts";

/// Generated TypeScript command and event manifest for server `calls!`, app `APP_COMMANDS`, and
/// Tauri `AppEvents`.
const COMMANDS_FILE: &str = "../src/testing/generated/commands.ts";

/// Structural type checks holding `src/types/` against `src/testing/generated/wire.ts`.
const FIXTURE: &str = "../src/testing/modelFields.ts";

/// Generated harness capability manifest from `harness::ADAPTERS`.
const HARNESS_FILE: &str = "../src/testing/generated/harness.ts";

/// A Rust wire type paired with the TypeScript interface in `src/types/` that mirrors it.
struct Pair {
    rust: &'static str,
    ts: &'static str,
    collect: fn(&mut Collector<'_>) -> String,
}

/// Collects `ts-rs` type declarations recursively into one sorted, collision-free map.
struct Collector<'a> {
    cfg: &'a TsConfig,
    seen: BTreeSet<TypeId>,
    decls: BTreeMap<String, (TypeId, String)>,
}

impl<'a> Collector<'a> {
    fn new(cfg: &'a TsConfig) -> Self {
        Self { cfg, seen: BTreeSet::new(), decls: BTreeMap::new() }
    }

    fn collect<T: TS + 'static + ?Sized>(&mut self) -> String {
        let ident = T::ident(self.cfg);
        if T::output_path().is_some() && self.seen.insert(TypeId::of::<T>()) {
            T::visit_generics(self);
            T::visit_dependencies(self);
            let decl = T::decl(self.cfg);
            if let Some((other_id, other_decl)) = self.decls.get(&ident) {
                assert!(*other_id == TypeId::of::<T>() || *other_decl == decl, "ts-rs name collision on `{ident}`: rename one with #[cfg_attr(feature = \"ts-bindings\", ts(rename = \"...\"))]");
            } else {
                self.decls.insert(ident.clone(), (TypeId::of::<T>(), decl));
            }
        }
        ident
    }
}

impl TypeVisitor for Collector<'_> {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        if T::output_path().is_some() {
            let _ = self.collect::<T>();
        }
    }
}

fn ts_config() -> TsConfig {
    // JavaScript JSON numbers are IEEE-754 `number`, matching `serde_json` and `src/types/`.
    TsConfig::new().with_large_int("number")
}

fn pair<T: TS + 'static>(ts: &'static str) -> Pair {
    let rust = std::any::type_name::<T>().rsplit("::").next().unwrap_or_default();
    Pair { rust, ts, collect: |c| c.collect::<T>() }
}

/// The model's structs, each with the interface of `src/types/` that mirrors it: most by the same
/// name.
fn pairs() -> Vec<Pair> {
    macro_rules! same {
        ($($t:ident),* $(,)?) => { vec![$(pair::<model::$t>(stringify!($t))),*] };
    }
    let mut pairs = same![
        Session, Emblem, PeerTalk, Artifact, Helper, Orchestrator, SessionMode, ContextUse, QueuedMessage, SessionLimit, ConnectionLost, ApiError, SignedOut, Suggestions, SideAnswer, Raised, AgentSeen, BackgroundTask, RunningIn, SessionOrigin, ChromeTabs,
        SessionInsight, Finished, Checks, Label, PrLabel, Pr, StaleApproval, GitInfo, Target, Lane, Cleanup, Preview, PreviewServer, DeviceTag, Meter, Usage, Load, ProjectSummary, AccountInfo, Notice, Board,
        TodoHint, PrItem, LastReview, AutoReview, ReviewPart, PrSession,
    ];
    pairs.extend(others());
    pairs
}

/// What the windows are sent besides the board, where it's made: each with the interface that
/// mirrors it.
fn others() -> Vec<Pair> {
    macro_rules! of {
        ($module:path: $($t:ident),* $(,)?) => {{
            use $module as from;
            vec![$(pair::<from::$t>(stringify!($t))),*]
        }};
    }
    [
        of!(crate::todos: Todo),
        of!(codealong_engine::archived: ArchivedEntry, ArchivedQuery, ArchivedPage),
        of!(crate::schedules: Schedule),
        of!(crate::ledger: JevReport, JevUsed, SessionSpent, Spent),
        vec![pair::<codealong_engine::terminals::Frame>("TerminalFrame")],
        vec![
            pair::<crate::experiments::report::Report>("ExperimentReport"),
            pair::<crate::experiments::report::RunView>("ExperimentRunView"),
            pair::<crate::experiments::report::TrialView>("ExperimentTrialView"),
            pair::<crate::experiments::report::PairView>("ExperimentPairView"),
            pair::<crate::experiments::report::RankJudgeView>("ExperimentRankView"),
            pair::<crate::experiments::report::CostBreakdown>("ExperimentCost"),
            pair::<crate::experiments::report::LeaderboardRow>("ExperimentLeaderboardRow"),
        ],
        of!(crate::teamfile: TeamCfg, TeamFile),
        of!(crate::listen: Listening),
        of!(crate::starting: Starting, Choice),
        of!(crate::mcp: Mcp),
        of!(crate::improve_model: Improve),
        of!(crate::training: Training),
        of!(crate::resets: Resets, ResetCredit, ResetUsed),
        of!(crate::signin: SignIn),
        of!(crate::peers: DeviceView, ProjectThere),
        of!(
            crate::config: AccountCfg, AsideCfg, AsideProfile, Config, DecisionModelCfg, DecisionsCfg, DevicesCfg, EmblemsCfg, ExperimentalCfg, GroupMemberCfg, OwnReviewsCfg, Profile, ProjectCfg, PullRequestsCfg, RepoCfg, ReviewsCfg, ReviewsPatch,
            RoutingCfg, RoutingGroupCfg, SessionsCfg, SoundsCfg, VoiceCfg
        ),
        of!(
            codealong_peer::api: FormField, GroupMember, ModeSwitched, MoveAsk, Pending, Question, ResumeIn, Route, RoutingGroup, Sent, Side, SideKept, SideTurn, StartAccount, StartOptions, StartSpec, Started, Unqueued
        ),
        of!(codealong_peer::pr: CommitText, MergeBox, Turn),
        of!(codealong_peer::glance: Glance),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The model's structs no interface mirrors, each with why.
const UNMIRRORED: [(&str, &str); 2] = [
    ("RepoSummary", "typed in place, as `ProjectSummary.repos`"),
    ("AppNames", "typed in place, as `Board.apps`"),
];

/// What a struct and its interface name differently on purpose.
struct Apart {
    rust: &'static str,
    /// What the engine writes and no window's type names.
    engine: &'static [&'static str],
    /// What the windows' type names and the engine never writes.
    windows: &'static [&'static str],
    why: &'static str,
}

const APART: [Apart; 2] = [
    Apart {
        rust: "Target",
        engine: &[],
        windows: &["image"],
        why: "An editor's own icon, which the windows put on its target from the icons they ask for apart (src/editors.ts).",
    },
    Apart { rust: "StartAccount", engine: &["preferred"], windows: &[], why: "Kept for devices of older builds that read it here; no window does." },
];

fn literal(name: &str) -> String {
    serde_json::to_string(name).unwrap_or_default()
}

/// Converts a snake_case Rust parameter name to camelCase, matching `#[serde(rename_all = "camelCase")]`.
fn camel(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut upper = false;
    for ch in s.chars() {
        if ch == '_' {
            upper = true;
        } else if upper {
            out.extend(ch.to_uppercase());
            upper = false;
        } else {
            out.push(ch);
        }
    }
    out
}

/// Identifiers appearing in a TypeScript type expression.
fn used_idents(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            cur.push(ch);
        } else if !cur.is_empty() {
            out.insert(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.insert(cur);
    }
    out
}

/// Every Tauri event emitted by the app, engine, or windows, with its TypeScript wire payload
/// shape. Dynamic JSON / window-to-window events use `unknown` until a shared Rust struct owns
/// them; Rust-typed events collect their exact `ts-rs` shape into `wire.ts`.
fn app_events(collector: &mut Collector<'_>) -> Vec<(&'static str, String)> {
    let _ = collector.collect::<crate::barfeed::BarItem>();
    let mut events = vec![
        ("agent-done", "{ key: string; keys?: Array<string>; title: string; message: string }".to_string()),
        ("ahead", "unknown".to_string()),
        ("bar-feed", collector.collect::<crate::barfeed::BarFeed>()),
        ("bar-mode", collector.collect::<crate::bar::ModeView>()),
        ("bar-note", "unknown".to_string()),
        ("board", "unknown".to_string()),
        ("board-ask", "{ id: number; board: string; project: string; ask: unknown }".to_string()),
        ("boards-changed", "{ project: string; id: string; from: string | null }".to_string()),
        ("canvas-saved", "{ board: string; from: string }".to_string()),
        ("check-updates", "null".to_string()),
        ("close-idle", "null".to_string()),
        ("close-stale", "null".to_string()),
        ("desktop-drag-away", "boolean".to_string()),
        ("desktop-drag-end", collector.collect::<crate::desktop::DragEnd>()),
        ("desktop-feed", collector.collect::<crate::desktop::Feed>()),
        ("desktop-pins", format!("Array<{}>", collector.collect::<crate::desktop::Pinned>())),
        ("devices", collector.collect::<crate::peers::DevicesView>()),
        ("hearing", collector.collect::<crate::listen::Hearing>()),
        // Collected into `wire.ts` via `calls!::session_stream` (`acp::Stream`).
        ("hosted-stream", "Stream".to_string()),
        ("kept-keys", "boolean".to_string()),
        ("kept-session", "string".to_string()),
        ("lineage-feed", collector.collect::<crate::lineage::Feed>()),
        ("listen-ask", "unknown".to_string()),
        ("listening-notes", "{ session: string }".to_string()),
        ("new-window", "null".to_string()),
        ("notch-drag-end", "null".to_string()),
        ("notch-keys", "boolean".to_string()),
        ("notch-pointer", "boolean".to_string()),
        ("peek", collector.collect::<crate::peek::Shown>()),
        ("peek-hidden", "null".to_string()),
        ("peek-open", collector.collect::<crate::peek::Opening>()),
        ("quick-chat", "null".to_string()),
        ("quick-hidden", "null".to_string()),
        ("quick-shortcut", collector.collect::<crate::quick::ShortcutStatus>()),
        ("quick-start", "unknown".to_string()),
        ("reload", "null".to_string()),
        ("reveal", "unknown".to_string()),
        ("session-windows", "Array<string>".to_string()),
        ("settings", "null".to_string()),
        ("setup", "null".to_string()),
        ("side", collector.collect::<codealong_peer::api::Side>()),
        ("side-windows", "Array<string>".to_string()),
        ("talk", collector.collect::<crate::dictation::Talk>()),
        ("talked", collector.collect::<crate::dictation::Talked>()),
        ("terminal-frame", collector.collect::<codealong_engine::terminals::Frame>()),
        ("terminal-windows", "Array<string>".to_string()),
        ("toast", "string".to_string()),
        ("update-status", collector.collect::<crate::updates::View>()),
        ("usage", "null".to_string()),
        ("waiting-hidden", "null".to_string()),
        ("waiting-open", "unknown".to_string()),
        ("waiting-shortcut", "null".to_string()),
        ("website", "null".to_string()),
        ("window-notice", "unknown".to_string()),
        ("zoom", "string".to_string()),
    ];
    events.sort_by_key(|(name, _)| *name);
    events
}

/// Generates `src/testing/generated/wire.ts`, `src/testing/generated/commands.ts`, and `src/testing/modelFields.ts`.
fn generate() -> (String, String, String) {
    let cfg = ts_config();
    let mut collector = Collector::new(&cfg);
    let pairs = pairs();
    let collected: Vec<(&Pair, String)> = pairs.iter().map(|p| (p, (p.collect)(&mut collector))).collect();
    let mut server_calls = crate::calls::manifest(&cfg, &mut collector);
    server_calls.sort_by_key(|c| c.name);
    let mut app_cmds = crate::app_commands::manifest(&cfg, &mut collector);
    app_cmds.sort_by_key(|c| c.name);
    let events = app_events(&mut collector);

    let mut wire = String::from(
        "// Generated by src-tauri/src/wiretypes.rs via ts-rs; do not edit by hand.\n\
         // Regenerate with `CODEALONG_WRITE_FIXTURES=1 cargo test --lib wiretypes`.\n",
    );
    for (_, decl) in collector.decls.values() {
        wire.push('\n');
        wire.push_str("export ");
        wire.push_str(decl);
        wire.push('\n');
    }

    let mut cmd_body = String::from("export interface ServerCommands {\n");
    for call in &server_calls {
        let args = if call.args.is_empty() {
            "Record<string, never>".to_string()
        } else {
            let fields: Vec<String> = call
                .args
                .iter()
                .map(|(arg, ty, optional)| {
                    let q = if *optional { "?" } else { "" };
                    format!("{}{q}: {ty}", camel(arg))
                })
                .collect();
            format!("{{ {} }}", fields.join("; "))
        };
        cmd_body.push_str(&format!("  {}: {{ args: {args}; result: {} }};\n", call.name, call.result));
    }
    cmd_body.push_str("}\n\nexport type ServerCommandName = keyof ServerCommands;\n\nexport interface AppCommands {\n");
    for cmd in &app_cmds {
        let args = if cmd.raw_bytes {
            "Uint8Array".to_string()
        } else if cmd.args.is_empty() {
            "Record<string, never>".to_string()
        } else {
            let fields: Vec<String> = cmd
                .args
                .iter()
                .map(|(arg, ty, optional)| {
                    let q = if *optional { "?" } else { "" };
                    format!("{}{q}: {ty}", camel(arg))
                })
                .collect();
            format!("{{ {} }}", fields.join("; "))
        };
        cmd_body.push_str(&format!("  {}: {{ args: {args}; result: {} }};\n", cmd.name, cmd.result));
    }
    cmd_body.push_str("}\n\nexport type AppCommandName = keyof AppCommands;\n\nexport type CommandName = ServerCommandName | AppCommandName;\n\nexport interface AppEvents {\n");
    for (name, ty) in &events {
        cmd_body.push_str(&format!("  {}: {ty};\n", literal(name)));
    }
    cmd_body.push_str("}\n\nexport type AppEventName = keyof AppEvents;\n");

    let body_idents = used_idents(&cmd_body);
    let imports: Vec<&str> = collector.decls.keys().filter(|name| body_idents.contains(name.as_str())).map(String::as_str).collect();
    let mut commands = String::from(
        "// Generated by src-tauri/src/wiretypes.rs from `calls!`, `APP_COMMANDS`, and `app_events`; do not edit by hand.\n\
         // Regenerate with `CODEALONG_WRITE_FIXTURES=1 cargo test --lib wiretypes`.\n",
    );
    if !imports.is_empty() {
        commands.push_str(&format!("import type {{ {} }} from './wire';\n\n", imports.join(", ")));
    }
    commands.push_str(&cmd_body);

    let mut checks = String::from(
        "// Generated by src-tauri/src/wiretypes.rs via ts-rs, whose test keeps it current\n\
         // (`CODEALONG_WRITE_FIXTURES=1 cargo test --lib wiretypes` writes it again): holds\n\
         // every mirrored interface in `src/types/` against the Rust wire shape generated in\n\
         // `./generated/wire.ts` — both exact field names (modulo `APART`) and structural field\n\
         // types (primitives, nullability, optionality, nested structs, and closed enum unions).\n\
         import type * as Types from '../types';\n\
         import type * as Wire from './generated/wire';\n\
         import type { FieldOk, Holds, Names, SameNames, SameShape } from './wireCompat';\n\
         \n\
         // Self-checks for the helper types in ./wireCompat.\n\
         export type Helpers = [\n\
         \x20 Holds<SameNames<\"id\" | \"more\", Names<{ id: string } | { id: string; more: string }>>>,\n\
         \x20 Holds<SameNames<\"0\", Names<{ 0: string }>>>,\n\
         \x20 // @ts-expect-error: `more` is only the windows'.\n\
         \x20 Holds<SameNames<\"id\", Names<{ id: string; more?: string }>>>,\n\
         \x20 Holds<SameShape<{ a: number; b: string | null; c?: string | null; d: string }, { a: number; b: string | null; c?: string; d: 'x' | 'y' }>>,\n\
         \x20 // @ts-expect-error: engine's `a` is number, windows' is string.\n\
         \x20 Holds<SameShape<{ a: number }, { a: string }>>,\n\
         \x20 // @ts-expect-error: engine's `a` is nullable, windows' isn't.\n\
         \x20 Holds<SameShape<{ a: string | null }, { a: string }>>,\n\
         \x20 // @ts-expect-error: engine's `a` is optional, windows' is required.\n\
         \x20 Holds<SameShape<{ a?: string }, { a: string }>>,\n\
         \x20 // @ts-expect-error: engine's closed enum has 'b' which windows' union lacks.\n\
         \x20 Holds<SameShape<{ a: 'a' | 'b' }, { a: 'a' }>>,\n\
         \x20 // @ts-expect-error: windows' required `b` is missing from engine.\n\
         \x20 Holds<FieldOk<{ a: number }, { a: number; b: string }>>,\n\
         ];\n",
    );
    if APART.iter().any(|a| !a.windows.is_empty()) {
        checks.push_str("type Has<Theirs, Name> = Name extends Theirs ? true : { noLongerNamed: Name };\n");
    }
    if APART.iter().any(|a| !a.engine.is_empty()) {
        checks.push_str("type Lacks<Theirs, Name> = Name extends Theirs ? { nowNamed: Name } : true;\n");
    }

    for (p, wire_name) in &collected {
        let apart = APART.iter().find(|a| a.rust == p.rust);
        let wire_ty = format!("Wire.{wire_name}");
        let ts_ty = format!("Types.{}", p.ts);
        let engine_names = match apart.map(|a| a.engine).filter(|e| !e.is_empty()) {
            Some(only) => format!("Exclude<Names<{wire_ty}>, {}>", only.iter().map(|n| literal(n)).collect::<Vec<_>>().join(" | ")),
            None => format!("Names<{wire_ty}>"),
        };
        let windows_names = match apart.map(|a| a.windows).filter(|w| !w.is_empty()) {
            Some(only) => format!("Exclude<Names<{ts_ty}>, {}>", only.iter().map(|n| literal(n)).collect::<Vec<_>>().join(" | ")),
            None => format!("Names<{ts_ty}>"),
        };
        let wire_shape = match apart.map(|a| a.engine).filter(|e| !e.is_empty()) {
            Some(only) => format!("Omit<{wire_ty}, {}>", only.iter().map(|n| literal(n)).collect::<Vec<_>>().join(" | ")),
            None => wire_ty.clone(),
        };
        let ts_shape = match apart.map(|a| a.windows).filter(|w| !w.is_empty()) {
            Some(only) => format!("Omit<{ts_ty}, {}>", only.iter().map(|n| literal(n)).collect::<Vec<_>>().join(" | ")),
            None => ts_ty.clone(),
        };
        checks.push_str(&format!(
            "\nexport type {} = [\n  Holds<SameNames<{engine_names}, {windows_names}>>,\n  Holds<SameShape<{wire_shape}, {ts_shape}>>,\n];\n",
            p.rust
        ));
        if let Some(a) = apart {
            let held = a
                .windows
                .iter()
                .flat_map(|n| [format!("Holds<Has<Names<{ts_ty}>, {}>>", literal(n)), format!("Holds<Lacks<Names<{wire_ty}>, {}>>", literal(n))])
                .chain(a.engine.iter().flat_map(|n| [format!("Holds<Has<Names<{wire_ty}>, {}>>", literal(n)), format!("Holds<Lacks<Names<{ts_ty}>, {}>>", literal(n))]));
            checks.push_str(&format!("/** {} */\nexport type {}Apart = [{}];\n", a.why, p.rust, held.collect::<Vec<_>>().join(", ")));
        }
    }

    (wire, commands, checks)
}

/// Every `pub struct` a Rust file declares.
fn structs(rust: &str) -> Vec<&str> {
    rust.lines().filter_map(|l| l.strip_prefix("pub struct ")).map(|l| l.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or_default()).collect()
}

/// Generates `src/testing/generated/harness.ts` from `harness::ADAPTERS`.
fn generate_harness() -> String {
    let caps = crate::harness::caps();
    let mut out = String::from(
        "// Generated by src-tauri/src/wiretypes.rs from `harness::ADAPTERS`; do not edit by hand.\n\
         // Regenerate with `CODEALONG_WRITE_FIXTURES=1 cargo test --lib wiretypes`.\n\
         import type { Harness } from '../../types';\n\n\
         export type RenameSupport = 'none' | 'live-only' | 'all';\n\
         export type DrawsOn = 'none' | 'mac-only' | 'all';\n\n\
         export interface HarnessCaps {\n\
         \x20 readonly id: Harness;\n\
         \x20 readonly word: string;\n\
         \x20 readonly app: string;\n\
         \x20 readonly account: boolean;\n\
         \x20 readonly rename: RenameSupport;\n\
         \x20 readonly nameKept: string;\n\
         \x20 readonly movesAccounts: boolean;\n\
         \x20 readonly movesFolders: boolean;\n\
         \x20 readonly freshSide: boolean;\n\
         \x20 readonly draws: DrawsOn;\n\
         \x20 readonly edits: boolean;\n\
         \x20 readonly takesBetweenSteps: boolean;\n\
         }\n\n",
    );
    out.push_str(&format!("export const HARNESS_NAME_MAX = {};\n\n", crate::harness::NAME_MAX));
    let ids: Vec<String> = caps.iter().map(|c| format!("'{}'", c.id)).collect();
    out.push_str(&format!("export const HARNESS_IDS: readonly Harness[] = [{}];\n\n", ids.join(", ")));
    out.push_str("export const HARNESS_CAPS: Record<Harness, HarnessCaps> = {\n");
    for c in &caps {
        let rename = match c.rename {
            crate::harness::RenameSupport::None => "none",
            crate::harness::RenameSupport::LiveOnly => "live-only",
            crate::harness::RenameSupport::All => "all",
        };
        let draws = match c.draws {
            crate::harness::DrawsOn::None => "none",
            crate::harness::DrawsOn::MacOnly => "mac-only",
            crate::harness::DrawsOn::All => "all",
        };
        out.push_str(&format!(
            "  {}: {{ id: {}, word: {}, app: {}, account: {}, rename: '{}', nameKept: {}, movesAccounts: {}, movesFolders: {}, freshSide: {}, draws: '{}', edits: {}, takesBetweenSteps: {} }},\n",
            c.id,
            literal(c.id),
            literal(c.word),
            literal(c.app),
            c.account,
            rename,
            literal(c.name_kept),
            c.moves_accounts,
            c.moves_folders,
            c.fresh_side,
            draws,
            c.edits,
            c.takes_between_steps,
        ));
    }
    out.push_str("};\n");
    out
}

/// Keeps `src/testing/generated/harness.ts` current with `harness::ADAPTERS`.
#[test]
fn the_harness_caps_are_current() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = manifest.join(HARNESS_FILE);
    let made = generate_harness();
    if std::env::var_os("CODEALONG_WRITE_FIXTURES").is_some() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, &made).unwrap();
    }
    let kept = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        kept == made,
        "src/testing/generated/harness.ts is stale: harness capabilities changed. Regenerate with `CODEALONG_WRITE_FIXTURES=1 cargo test --lib wiretypes`."
    );
}

/// Keeps `src/testing/generated/wire.ts`, `src/testing/generated/commands.ts` and
/// `src/testing/modelFields.ts` current.
#[test]
fn the_wire_types_and_model_fields_are_current() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let wire_path = manifest.join(WIRE_FILE);
    let commands_path = manifest.join(COMMANDS_FILE);
    let checks_path = manifest.join(FIXTURE);
    let (wire_made, commands_made, checks_made) = generate();
    if std::env::var_os("CODEALONG_WRITE_FIXTURES").is_some() {
        if let Some(parent) = wire_path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&wire_path, &wire_made).unwrap();
        std::fs::write(&commands_path, &commands_made).unwrap();
        std::fs::write(&checks_path, &checks_made).unwrap();
    }
    let wire_kept = std::fs::read_to_string(&wire_path).unwrap_or_default();
    assert!(
        wire_kept == wire_made,
        "src/testing/generated/wire.ts is stale: the wire types changed. Regenerate with `CODEALONG_WRITE_FIXTURES=1 cargo test --lib wiretypes`, then update src/types/ so `npm run typecheck` passes."
    );
    let commands_kept = std::fs::read_to_string(&commands_path).unwrap_or_default();
    assert!(
        commands_kept == commands_made,
        "src/testing/generated/commands.ts is stale: the commands changed. Regenerate with `CODEALONG_WRITE_FIXTURES=1 cargo test --lib wiretypes`, then run `npm run typecheck`."
    );
    let checks_kept = std::fs::read_to_string(&checks_path).unwrap_or_default();
    assert!(
        checks_kept == checks_made,
        "src/testing/modelFields.ts is stale: the paired wire types changed. Regenerate with `CODEALONG_WRITE_FIXTURES=1 cargo test --lib wiretypes`, then run `npm run typecheck`."
    );
}

#[test]
fn every_struct_of_the_model_is_paired_or_said_to_have_no_interface() {
    let pairs = pairs();
    let paired: BTreeSet<&str> = pairs.iter().map(|p| p.rust).collect();
    let declared: Vec<&str> = FILES.iter().flat_map(|(_, text)| structs(text)).collect();
    for (file, text) in FILES {
        for name in structs(text) {
            let unmirrored = UNMIRRORED.iter().any(|u| u.0 == name);
            assert!(paired.contains(name) != unmirrored, "{file} `{name}`: pair it with its interface in wiretypes.rs `pairs`, or list it in `UNMIRRORED` with why (and not both)");
        }
    }
    for (name, why) in UNMIRRORED {
        assert!(declared.contains(&name) && !why.is_empty(), "UNMIRRORED lists {name}, which the model's files don't declare");
    }
    for a in &APART {
        assert!(pairs.iter().any(|p| p.rust == a.rust), "APART lists {}, which isn't paired", a.rust);
        assert!(!a.why.is_empty() && !(a.engine.is_empty() && a.windows.is_empty()), "APART says what of {} is apart, and why", a.rust);
    }
}

/// Verifies `ts-rs` code generation respects serde rename, skip, optionality, flatten, tagged
/// enums, and JSON `number` for 64-bit integers.
#[test]
fn ts_rs_collector_respects_serde_attributes_and_large_ints() {
    use serde::{Deserialize, Serialize};

    #[derive(Serialize, Deserialize, TS)]
    #[serde(rename_all = "camelCase")]
    #[allow(dead_code)]
    struct Inner {
        deep_field: u64,
    }
    #[derive(Serialize, Deserialize, TS)]
    #[serde(tag = "kind", rename_all = "kebab-case")]
    #[allow(dead_code)]
    enum Choice {
        FirstStep { at: i64 },
        Plain,
    }
    #[derive(Serialize, Deserialize, TS)]
    #[serde(rename_all = "camelCase")]
    #[allow(dead_code)]
    struct Sample {
        two_words: String,
        #[serde(skip)]
        skipped: u8,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opt: Option<Inner>,
        #[serde(flatten)]
        extra: Inner,
        choice: Choice,
    }

    let cfg = ts_config();
    let mut c = Collector::new(&cfg);
    assert_eq!(c.collect::<Sample>(), "Sample");
    assert!(c.decls.contains_key("Inner"));
    assert!(c.decls.contains_key("Choice"));
    let sample_decl = &c.decls["Sample"].1;
    assert!(sample_decl.contains("twoWords: string"), "{sample_decl}");
    assert!(!sample_decl.contains("skipped"), "{sample_decl}");
    assert!(sample_decl.contains("opt?: Inner | null"), "{sample_decl}");
    assert!(sample_decl.contains("deepField: number"), "{sample_decl}");
    let choice_decl = &c.decls["Choice"].1;
    assert!(choice_decl.contains("\"first-step\""), "{choice_decl}");
    assert!(choice_decl.contains("at: number"), "{choice_decl}");
    assert_eq!(structs("pub struct One {\n    pub a: u8,\n}\npub struct Two;\nstruct Private;\n"), ["One", "Two"]);
}

fn collect_files(dir: &std::path::Path, ext: &str, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, ext, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some(ext) {
            out.push(path);
        }
    }
}

fn quoted_after(mut s: &str, quote: char) -> Option<&str> {
    s = s.trim_start();
    let rest = s.strip_prefix(quote)?;
    let end = rest.find(quote)?;
    Some(&rest[..end])
}

/// Scans Rust sources and `src/api/*.ts` for every Tauri event literal emitted or listened to,
/// holding `app_events` complete and free of dead entries.
#[test]
fn every_emitted_event_is_registered() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let cfg = ts_config();
    let mut collector = Collector::new(&cfg);
    let registered_vec = app_events(&mut collector);
    let mut registered = BTreeSet::new();
    for (name, _) in &registered_vec {
        assert!(registered.insert(*name), "duplicate event in app_events: {name}");
    }

    let mut found = BTreeSet::<String>::new();

    // Rust sources: `.emit("x",`, `.emit_to(target, "x",`, `views::emit("x",`.
    let mut rs_files = Vec::new();
    collect_files(&manifest.join("src"), "rs", &mut rs_files);
    collect_files(&manifest.join("crates/engine/src"), "rs", &mut rs_files);
    for path in rs_files {
        if path.file_name().and_then(|n| n.to_str()) == Some("wiretypes.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            for pat in [".emit(", "views::emit("] {
                if let Some(idx) = trimmed.find(pat) {
                    if let Some(ev) = quoted_after(&trimmed[idx + pat.len()..], '"') {
                        found.insert(ev.to_string());
                    }
                }
            }
            if let Some(idx) = trimmed.find(".emit_to(") {
                let after = &trimmed[idx + ".emit_to(".len()..];
                if let Some(comma) = after.find(',') {
                    if let Some(ev) = quoted_after(&after[comma + 1..], '"') {
                        found.insert(ev.to_string());
                    }
                }
            }
        }
    }

    // Frontend `src/api/*.ts`: `onWindowEvent(`, `onServerEvent(`, `emit(`, `emitTo(`, `listen(`.
    let mut ts_files = Vec::new();
    collect_files(&manifest.join("../src/api"), "ts", &mut ts_files);
    for path in ts_files {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") || trimmed.starts_with('*') || trimmed.starts_with("import ") || trimmed.starts_with("export function onWindowEvent") || trimmed.starts_with("export function onServerEvent") {
                continue;
            }
            for pat in ["onWindowEvent(", "onWindowEvent<", "onServerEvent(", "onServerEvent<", "emit(", "listen<", "listen("] {
                if let Some(idx) = trimmed.find(pat) {
                    let after = &trimmed[idx + pat.len()..];
                    let args = if pat.ends_with('<') {
                        after.find('(').map(|p| &after[p + 1..]).unwrap_or("")
                    } else {
                        after
                    };
                    if let Some(ev) = quoted_after(args, '\'') {
                        found.insert(ev.to_string());
                    }
                }
            }
            if let Some(idx) = trimmed.find("emitTo(") {
                let after = &trimmed[idx + "emitTo(".len()..];
                if let Some(comma) = after.find(',') {
                    if let Some(ev) = quoted_after(&after[comma + 1..], '\'') {
                        found.insert(ev.to_string());
                    }
                }
            }
        }
    }

    let missing: Vec<&str> = found.iter().map(String::as_str).filter(|e| !registered.contains(e)).collect();
    assert!(missing.is_empty(), "Events emitted or listened to without an entry in wiretypes.rs `app_events`: {missing:?}");
    let stale: Vec<&str> = registered.iter().copied().filter(|e| !found.contains(*e)).collect();
    assert!(stale.is_empty(), "Events registered in wiretypes.rs `app_events` but neither emitted nor listened to: {stale:?}");
}
