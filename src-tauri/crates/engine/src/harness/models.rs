//! The models and effort levels a start or a switch can ask for. Asked by start.rs, route.rs,
//! exhausted.rs, agentmove.rs, send.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use codealong_peer::api::ModelOption;

use super::Base;
use crate::config::AccountCfg;
use crate::model::{Blocked, BlockedReplies, Harness, Session};

/// The models and effort levels a start or a switch can ask for.
pub trait Models: Base {
    /// The models a start can ask for, as the harness's command line takes them, when it takes
    /// one. An app's new-session page picks its own, unless `app_takes_model`.
    fn models(&self, _account: &AccountCfg) -> Vec<ModelOption> {
        Vec::new()
    }

    /// Names each of `models` that's an alias for the newest of its family by the version it
    /// stands for (Claude Code's `opus` is Opus 5.6), where the account's files or the models its
    /// sessions `ran` on say which, so it's told apart and found by it.
    fn name_versions(&self, _account: &AccountCfg, _models: &mut [ModelOption], _ran: &[&str]) {}

    /// Whether a start on its command line takes a model at all, asked without the list, which
    /// can be slow to get.
    fn takes_model(&self) -> bool {
        false
    }

    /// Whether an account's command line would take this model: one it lists.
    fn offers_model(&self, account: &AccountCfg, model: &str) -> bool {
        self.models(account).iter().any(|m| m.id == model)
    }

    /// The effort levels a start can ask for, lowest first, each with what its picker calls it.
    fn efforts(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }

    /// The level a session on `model` (the account's own when None) is asked for when `effort`,
    /// one of `efforts`, is picked: the nearest that model takes, where the harness says which
    /// it takes. An ACP agent offers only the model's own, and leaves another unset.
    fn effort_for<'a>(&self, _account: &AccountCfg, _model: Option<&str>, effort: &'a str) -> &'a str {
        effort
    }

    /// The model an account starts on when none is asked for, when its files say.
    fn default_model(&self, _account: &AccountCfg) -> Option<String> {
        None
    }

    /// The effort level an account's own harness config file sets when Codealong passes none
    /// (Claude Code's `settings.json` `effortLevel`, Codex's `config.toml` `model_reasoning_effort`).
    fn default_effort(&self, _account: &AccountCfg) -> Option<String> {
        None
    }

    /// The company that makes the models it runs, for a harness that runs its own maker's. None
    /// for one that runs other companies' too, where only the model's name says (`maker_of`).
    fn maker(&self) -> Option<&'static str> {
        None
    }
}

/// The companies whose models harnesses run, each with how its models' names begin.
const MAKERS: [(&str, &[&str]); 9] = [
    ("Anthropic", &["claude", "fable", "opus", "sonnet", "haiku"]),
    ("OpenAI", &["gpt", "chatgpt", "codex", "o1", "o3", "o4"]),
    ("Google", &["gemini", "gemma"]),
    ("xAI", &["grok"]),
    ("Cursor", &["composer"]),
    ("DeepSeek", &["deepseek"]),
    ("Moonshot AI", &["kimi"]),
    ("Alibaba", &["qwen"]),
    ("Z.ai", &["glm"]),
];

/// The company that makes `model`, by a word of its name (`gemini-4-neon-xhigh`,
/// `openrouter/anthropic/claude-opus-5-5`, `opus[1m]`). None when no word says, or two disagree.
pub fn maker_of(model: &str) -> Option<&'static str> {
    let model = model.to_lowercase();
    let is = |word: &str, name: &str| word.strip_prefix(name).is_some_and(|rest| rest.chars().next().is_none_or(|c| c.is_ascii_digit()));
    let mut makers = MAKERS.iter().filter(|(_, names)| model.split(|c: char| !c.is_alphanumeric()).any(|w| names.iter().any(|n| is(w, n)))).map(|(maker, _)| *maker);
    makers.next().filter(|_| makers.next().is_none())
}

/// The provider a session of `harness` on `model` runs on, whose rules its conversation goes by:
/// the company that makes the model, whichever harness runs it, else the one whose models are all
/// the harness runs (`Models::maker`). So Antigravity on a Claude model is Anthropic's, as Claude
/// Code is. None when neither says: a Cursor or OpenCode session whose model isn't known.
pub fn provider_of(harness: Harness, model: Option<&str>) -> Option<&'static str> {
    model.and_then(maker_of).or_else(|| super::adapter(harness).maker())
}

/// A session with whose safety filter blocked what its reader found blocked (`Session::blocked`,
/// `blocked_replies`), by the model it's on. A turn that ended on a block flags the session
/// (`Session::flagged`), which then says that rather than the replies it went on after.
pub fn settle_blocks(mut s: Session) -> Session {
    let by = || provider_of(s.harness, s.model.as_deref()).map(String::from);
    if let Some(b) = s.blocked.take() {
        s.blocked = Some(Blocked { by: by(), ..b });
        s.blocked_replies = None;
        s.flagged = true;
    } else if let Some(r) = s.blocked_replies.take().filter(|r| r.times > 0) {
        s.blocked_replies = Some(BlockedReplies { by: by(), ..r });
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_models_name_says_who_makes_it() {
        for (model, maker) in [
            ("claude-opus-5-5-high", Some("Anthropic")),
            ("opus[1m]", Some("Anthropic")),
            ("openrouter/anthropic/claude-sonnet-5.6", Some("Anthropic")),
            ("gpt-5.5-codex", Some("OpenAI")),
            ("GPT5", Some("OpenAI")),
            ("o3-mini", Some("OpenAI")),
            ("gemini-4-neon-xhigh", Some("Google")),
            ("composer-2", Some("Cursor")),
            ("deepseek-r1-distill-qwen-32b", None),
            ("octopus", None),
            ("auto", None),
            ("", None),
        ] {
            assert_eq!(maker_of(model), maker, "{model}");
        }
    }

    #[test]
    fn a_sessions_provider_is_its_models_maker_whichever_harness_runs_it() {
        assert_eq!(provider_of(Harness::Claude, None), Some("Anthropic"));
        assert_eq!(provider_of(Harness::Codex, None), Some("OpenAI"));
        assert_eq!(provider_of(Harness::Antigravity, Some("claude-opus-5-5-high")), Some("Anthropic"));
        assert_eq!(provider_of(Harness::Antigravity, Some("gemini-4-neon-xhigh")), Some("Google"));
        assert_eq!(provider_of(Harness::Cursor, Some("gpt-5.5")), Some("OpenAI"));
        for h in [Harness::Antigravity, Harness::Cursor, Harness::Opencode] {
            assert_eq!(provider_of(h, None), None, "{h:?} runs more than one company's");
        }
    }
}
