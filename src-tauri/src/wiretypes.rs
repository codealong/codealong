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
const FILES: [(&str, &str); 2] = [("peer/src/model.rs", include_str!("../peer/src/model.rs")), ("crates/engine/src/model.rs", include_str!("../crates/engine/src/model.rs"))];

/// Generated TypeScript definitions for every Rust wire type and its transitive dependencies.
const WIRE_FILE: &str = "../src/testing/generated/wire.ts";

/// Structural type checks holding `src/types/` against `src/testing/generated/wire.ts`.
const FIXTURE: &str = "../src/testing/modelFields.ts";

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
            T::visit_dependencies(self);
            let decl = T::decl(self.cfg);
            if let Some((other_id, _)) = self.decls.get(&ident) {
                assert_eq!(*other_id, TypeId::of::<T>(), "ts-rs name collision on `{ident}`: rename one with #[cfg_attr(feature = \"ts-bindings\", ts(rename = \"...\"))]");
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
        of!(crate::schedules: Schedule),
        of!(crate::ledger: JevReport, JevUsed, SessionSpent, Spent),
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
            crate::config: AccountCfg, Config, DecisionModelCfg, DecisionsCfg, DevicesCfg, EmblemsCfg, ExperimentalCfg, GroupMemberCfg, OwnReviewsCfg, Profile, ProjectCfg, PullRequestsCfg, RepoCfg, ReviewsCfg, ReviewsPatch,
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

/// Generates both `src/testing/generated/wire.ts` and `src/testing/modelFields.ts`.
fn generate() -> (String, String) {
    let cfg = ts_config();
    let mut collector = Collector::new(&cfg);
    let pairs = pairs();
    let collected: Vec<(&Pair, String)> = pairs.iter().map(|p| (p, (p.collect)(&mut collector))).collect();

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

    let mut checks = String::from(
        "// Generated by src-tauri/src/wiretypes.rs via ts-rs, whose test keeps it current\n\
         // (`CODEALONG_WRITE_FIXTURES=1 cargo test --lib wiretypes` writes it again): holds\n\
         // every mirrored interface in `src/types/` against the Rust wire shape generated in\n\
         // `./generated/wire.ts` — both exact field names (modulo `APART`) and structural field\n\
         // types (primitives, nullability, optionality, nested structs, and closed enum unions).\n\
         import type * as Types from '../types';\n\
         import type * as Wire from './generated/wire';\n\
         \n\
         type Holds<T extends true> = T;\n\
         /** A type's keys as JSON has them: numbers as text, distributed across unions. */\n\
         type Names<T> = T extends unknown ? Text<keyof T> : never;\n\
         type Text<Key> = Key extends string | number ? `${Key}` : Key;\n\
         type SameNames<Engine, Windows> = [Exclude<Engine, Windows>, Exclude<Windows, Engine>] extends [never, never]\n\
         \x20 ? true\n\
         \x20 : { onlyTheEngineNames: Exclude<Engine, Windows>; onlyTheWindowsName: Exclude<Windows, Engine> };\n\
         \n\
         /** Structural compatibility between a Rust wire value `W` and its hand-written TS type `T`:\n\
         \x20*  - An optional engine field (`skip_serializing_if`) must be optional in TS.\n\
         \x20*  - A required nullable engine field (`Option<T>` without `skip_serializing_if`) must accept `null` in TS.\n\
         \x20*  - Unconstrained Rust `string` may be narrowed to a TS string-literal union, while Rust enums\n\
         \x20*    must match TS unions in both directions.\n\
         \x20*  - Nested arrays, records and objects are checked recursively. */\n\
         type ValueOk<W, T> = 0 extends 1 & T\n\
         \x20 ? { wire: W; windows: T }\n\
         \x20 : [unknown] extends [T]\n\
         \x20   ? true\n\
         \x20   : [W] extends [T]\n\
         \x20     ? [T] extends [W]\n\
         \x20       ? true\n\
         \x20       : CheckComplex<W, T>\n\
         \x20     : [string] extends [W]\n\
         \x20       ? [T] extends [string]\n\
         \x20         ? true\n\
         \x20         : { wire: W; windows: T }\n\
         \x20       : CheckComplex<W, T>;\n\
         \n\
         type CheckComplex<W, T> =\n\
         \x20 [W] extends [ReadonlyArray<infer WE>]\n\
         \x20   ? [T] extends [ReadonlyArray<infer TE>]\n\
         \x20     ? number extends W['length']\n\
         \x20       ? number extends T['length']\n\
         \x20         ? ValueOk<WE, TE>\n\
         \x20         : { wire: W; windows: T }\n\
         \x20       : TupleOk<W, T>\n\
         \x20     : { wire: W; windows: T }\n\
         \x20   : [W] extends [object]\n\
         \x20     ? [T] extends [object]\n\
         \x20       ? string extends keyof W\n\
         \x20         ? string extends keyof T\n\
         \x20           ? FieldOk<W[keyof W & string], T[keyof T & string]>\n\
         \x20           : { wire: W; windows: T }\n\
         \x20         : NestedStructOk<W, T>\n\
         \x20       : { wire: W; windows: T }\n\
         \x20     : { wire: W; windows: T };\n\
         \n\
         type TupleOk<W extends ReadonlyArray<unknown>, T extends ReadonlyArray<unknown>> =\n\
         \x20 W['length'] extends T['length']\n\
         \x20   ? T['length'] extends W['length']\n\
         \x20     ? { [I in keyof W]: I extends keyof T ? ValueOk<W[I], T[I]> : { wire: W; windows: T } }[number] extends true\n\
         \x20       ? true\n\
         \x20       : { wire: W; windows: T }\n\
         \x20     : { wire: W; windows: T }\n\
         \x20   : { wire: W; windows: T };\n\
         \n\
         type FieldOk<W, T> =\n\
         \x20 undefined extends W\n\
         \x20   ? undefined extends T\n\
         \x20     // `skip_serializing_if = \"Option::is_none\"` omits the key rather than writing `null`,\n\
         \x20     // while ts-rs emits `?: T | null` for serde round-tripping; check the non-nullish core.\n\
         \x20     ? ValueOk<Exclude<W, undefined | null>, Exclude<T, undefined | null>>\n\
         \x20     : { optionalInEngine: W; requiredInWindows: T }\n\
         \x20   : null extends W\n\
         \x20     ? null extends T\n\
         \x20       ? ValueOk<Exclude<W, null>, Exclude<T, undefined | null>>\n\
         \x20       : { nullableInEngine: W; nonNullInWindows: T }\n\
         \x20     : ValueOk<W, Exclude<T, undefined | null>>;\n\
         \n\
         type BadFields<M> = { [K in keyof M as M[K] extends true ? never : K]: M[K] };\n\
         type AllTrue<M> = keyof BadFields<M> extends never ? true : BadFields<M>;\n\
         type NestedStructOk<W, T> = AllTrue<{\n\
         \x20 [K in keyof W & keyof T]: FieldOk<W[K], T[K]>;\n\
         }>;\n\
         type SameShape<W, T> = AllTrue<{\n\
         \x20 [K in keyof W & keyof T]: FieldOk<W[K], T[K]>;\n\
         }>;\n\
         \n\
         // Self-checks for the helper types above.\n\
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

    (wire, checks)
}

/// Every `pub struct` a Rust file declares.
fn structs(rust: &str) -> Vec<&str> {
    rust.lines().filter_map(|l| l.strip_prefix("pub struct ")).map(|l| l.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or_default()).collect()
}

/// Keeps both `src/testing/generated/wire.ts` and `src/testing/modelFields.ts` current.
#[test]
fn the_wire_types_and_model_fields_are_current() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let wire_path = manifest.join(WIRE_FILE);
    let checks_path = manifest.join(FIXTURE);
    let (wire_made, checks_made) = generate();
    if std::env::var_os("CODEALONG_WRITE_FIXTURES").is_some() {
        if let Some(parent) = wire_path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&wire_path, &wire_made).unwrap();
        std::fs::write(&checks_path, &checks_made).unwrap();
    }
    let wire_kept = std::fs::read_to_string(&wire_path).unwrap_or_default();
    assert!(
        wire_kept == wire_made,
        "src/testing/generated/wire.ts is stale: the wire types changed. Regenerate with `CODEALONG_WRITE_FIXTURES=1 cargo test --lib wiretypes`, then update src/types/ so `npm run typecheck` passes."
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
