//! The experiment presets config.toml keeps (`[experiments."<name>"]`) and how their judges
//! compare what the arms made: the engine's experiments module runs them, re-exporting these where
//! they were, and the command line's `--judge-mode` flag converts into `JudgeMode`.

use serde::{Deserialize, Serialize};

/// How judges evaluate surviving trials in a run.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ExperimentJudgeMode"))]
#[serde(rename_all = "kebab-case")]
pub enum JudgeMode {
    /// All-at-once ranking for 3+ survivors; pairwise (both orders) for 2 survivors.
    #[default]
    Auto,
    /// All surviving diffs evaluated together with cyclic label rotation across judges.
    Rank,
    /// Every unordered pair evaluated in both A/B and B/A order.
    Pairwise,
    #[serde(other)]
    Unknown,
}

/// One `[experiments.<name>]` preset in `config.toml`: a reusable set of arms and an optional
/// blind judge or multi-provider judge panel (and rubric) so `codealong exp run --preset <name>`
/// only needs a task prompt. No mechanical `eval` gate is required.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ExperimentPresetCfg"))]
#[serde(default)]
pub struct PresetCfg {
    /// Arm specs (`<worker>[+<reviewer>]`), at least two.
    pub arms: Vec<String>,
    /// Single blind judge seat (`<account>[:<model>][:<effort>][@<mode>]`). Use `judges` for a panel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub judge: Option<String>,
    /// Panel of blind judge seats (e.g. `["claude:opus:high", "codex:gpt-6.2-astra:high", "antigravity:gemini-4-neon-high"]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub judges: Vec<String>,
    /// Judging mode: `auto` (rank for 3+ survivors, pairwise for 2), `rank`, or `pairwise`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub judge_mode: Option<JudgeMode>,
    /// Optional extra evaluation criteria for the blind judge(s).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rubric: Option<String>,
    /// Optional mechanical gate command; omit when not needed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eval: Option<String>,
    /// Optional gate timeout in seconds (defaults to 600 when `eval` is set).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eval_timeout: Option<u64>,
    /// Skip running `eval` on a clean base worktree before launching arms.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub skip_base_check: bool,
    /// Optional max concurrent trials (defaults to 2).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_parallel: Option<usize>,
}

impl PresetCfg {
    /// Resolved judge seat strings from `judges` (when set) or `judge`.
    pub fn resolved_judges(&self) -> Vec<String> {
        if !self.judges.is_empty() {
            self.judges.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
        } else if let Some(j) = self.judge.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            vec![j.to_string()]
        } else {
            Vec::new()
        }
    }
}
